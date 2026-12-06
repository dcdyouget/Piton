// SPDX-License-Identifier: MIT
import test from 'node:test';
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { createHmac } from 'node:crypto';
import { mkdtemp, mkdir, writeFile, readFile, rm, symlink } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { once } from 'node:events';
import { OssClient, signingString, authorization, queryString, sha256, wireRequest } from './oss-client.mjs';
import { platforms, makeMetadata, loadArtifacts, publish, preflight, compareVersions, configFromEnv, main } from './publish-oss.mjs';

const credentials = { accessKeyId: 'fixture-id', accessKeySecret: 'fixture-secret' };
const commit = 'a'.repeat(40);
const androidArtifact = { url: 'https://github.com/dcdyouget/Piton/actions/runs/123/artifacts/456', expiresAt: '2999-01-01T00:00:00Z' };
async function artifacts(t, version = '1.2.3') {
  const root = await mkdtemp(path.join(tmpdir(), 'piton-publish-test-'));
  t.after(() => rm(root, { recursive: true, force: true }));
  for (const platform of platforms) {
    const suffixes = platform === 'macos-arm64' ? ['.dmg', '-app.tar.gz'] : ['.apk'];
    const directory = path.join(root, platform); await mkdir(directory);
    const files = [];
    for (let i = 0; i < suffixes.length; i++) {
      const file = `piton-${version}-${platform}${suffixes[i]}`, kind = i === 0 ? 'installer' : 'archive';
      await writeFile(path.join(directory, file), Buffer.from(`${platform}/${kind}/fixture payload`));
      files.push({ kind, file });
    }
    await makeMetadata({ root, platform, version, commit, files });
  }
  return root;
}

async function service(t, faults = {}) {
  const objects = new Map(), uploads = new Map(), events = []; let next = 1;
  const server = createServer(async (req, res) => {
    try {
      const url = new URL(req.url, 'http://fixture'), key = url.pathname.slice(1);
      const query = url.searchParams, method = req.method;
      const chunks = []; for await (const chunk of req) chunks.push(chunk);
      const body = Buffer.concat(chunks), signed = !!req.headers.authorization;
      events.push({ method, key, query: query.toString(), signed });
      if (signed) {
        // Server verifies the OSS protocol independently from the client helpers.
        const h = req.headers;
        const canonical = Object.keys(h).filter(name => name.startsWith('x-oss-')).sort().map(name => `${name}:${h[name].trim()}\n`).join('');
        const subresources = [...query.keys()].sort().map(name => query.get(name) === '' ? name : `${name}=${query.get(name)}`).join('&');
        const text = `${method}\n${h['content-md5'] ?? ''}\n${h['content-type'] ?? ''}\n${h.date}\n${canonical}/test-bucket/${key}${subresources ? `?${subresources}` : ''}`;
        const expected = `OSS fixture-id:${createHmac('sha1', credentials.accessKeySecret).update(text).digest('base64')}`;
        if (h.authorization !== expected) { res.writeHead(403); res.end('<Error><Code>SignatureDoesNotMatch</Code></Error>'); return; }
      } else if (!['HEAD', 'GET'].includes(method)) { res.writeHead(401); res.end(); return; }
      const error = (status, code) => { res.writeHead(status); res.end(`<Error><Code>${code}</Code><Secret>do-not-log-fixture-secret</Secret></Error>`); };
      const exists = () => req.headers['x-oss-forbid-overwrite'] === 'true' && objects.has(key);
      if (method === 'HEAD' || method === 'GET') {
        if (faults.redirect) { res.writeHead(302, { Location: '/redirect-must-not-be-followed' }); res.end(); return; }
        const object = objects.get(key);
        if (!object) { res.writeHead(404); res.end(); return; }
        if (faults.publicForbidden === method) {
          const code = faults.unsafeErrorFields ? credentials.accessKeySecret : 'ApkDownloadForbidden';
          const ec = faults.unsafeErrorFields ? '0048-00000200\nunsafe-field' : '0048-00000200';
          res.writeHead(400, { 'x-fixture-secret': 'do-not-log-header-token' });
          res.end(`<Error><Code>${code}</Code><EC>${ec}</EC><Message>do-not-log-fixture-secret</Message><Token>fixture-token</Token></Error>`);
          return;
        }
        const data = faults.corruptGet && method === 'GET' && key.endsWith('.dmg') ? Buffer.alloc(object.body.length, 90) : object.body;
        res.writeHead(200, { 'Content-Length': data.length, ...(object.sha256 ? { 'x-oss-meta-sha256': object.sha256 } : {}) });
        res.end(method === 'GET' ? data : undefined); return;
      }
      if (method === 'POST' && query.has('uploads')) {
        if (exists()) return error(409, 'FileAlreadyExists');
        const id = `fixture/+==${next++}`;
        uploads.set(id, { key, sha256: req.headers['x-oss-meta-sha256'], parts: new Map() });
        res.end(`<InitiateMultipartUploadResult><UploadId>${id}</UploadId></InitiateMultipartUploadResult>`); return;
      }
      if (method === 'PUT' && query.has('uploadId')) {
        if (faults.partError && query.get('partNumber') === '2') return error(503, 'FixturePartFailure');
        const upload = uploads.get(query.get('uploadId'));
        if (!upload) return error(404, 'NoSuchUpload');
        upload.parts.set(Number(query.get('partNumber')), body);
        res.setHeader('ETag', `"${sha256(body)}"`); res.end(); return;
      }
      if (method === 'POST' && query.has('uploadId')) {
        if (faults.completeError) return error(200, 'FixtureCompletionFailure');
        if (exists()) return error(409, 'FileAlreadyExists');
        const upload = uploads.get(query.get('uploadId'));
        const numbers = [...body.toString().matchAll(/<PartNumber>(\d+)<\/PartNumber>/g)].map(match => Number(match[1]));
        if (!upload || numbers.some((number, index) => number !== index + 1)) return error(400, 'InvalidPartOrder');
        objects.set(key, { body: Buffer.concat(numbers.map(number => upload.parts.get(number))), sha256: upload.sha256 });
        uploads.delete(query.get('uploadId')); res.end('<CompleteMultipartUploadResult/>'); return;
      }
      if (method === 'DELETE') {
        if (query.has('uploadId')) uploads.delete(query.get('uploadId')); else objects.delete(key);
        res.writeHead(204); res.end(); return;
      }
      if (method === 'PUT') {
        if (exists()) return error(409, 'FileAlreadyExists');
        objects.set(key, { body, sha256: req.headers['x-oss-meta-sha256'] }); res.end(); return;
      }
      error(400, 'UnexpectedFixtureRequest');
    } catch { res.writeHead(500); res.end('<Error><Code>FixtureFailure</Code></Error>'); }
  });
  server.listen(0, '127.0.0.1'); await once(server, 'listening');
  t.after(() => new Promise(resolve => { server.close(resolve); server.closeAllConnections(); }));
  const endpoint = `http://127.0.0.1:${server.address().port}`;
  const client = new OssClient({ ...credentials, bucket: 'test-bucket', endpoint, publicBase: endpoint },
    { allowHttp: true, partSize: 9, multipartThreshold: 16, timeoutMs: 2000 });
  return { client, objects, uploads, events };
}

test('V1 signature has a fixed independent HMAC vector and decoded multipart subresources', () => {
  const request = { method: 'PUT', bucket: 'test-bucket', key: 'piton/releases/1.2.3/file.apk',
    query: [['uploadId', 'fixture/+='], ['partNumber', 2]],
    headers: { Date: 'Mon, 01 Jan 2024 00:00:00 GMT', 'Content-Type': 'application/octet-stream',
      'X-OSS-Meta-Sha256': 'abc', 'x-oss-forbid-overwrite': 'true' } };
  assert.equal(authorization(credentials, request), 'OSS fixture-id:/HS0aRpKyK99qBllXz0GUJBEBqA=');
  assert.match(signingString(request), /partNumber=2&uploadId=fixture\/\+=$/);
  assert.equal(queryString(request.query), 'partNumber=2&uploadId=fixture%2F%2B%3D');
});

test('only the two macOS files reach OSS before switching stable to the three verified artifacts', async t => {
  const root = await artifacts(t), { client, objects, events, uploads } = await service(t);
  const summaryFile = path.join(root, 'summary.md');
  const catalog = await publish({ androidArtifact, root, client, summaryFile });
  assert.deepEqual(catalog.artifacts.map(entry => entry.file), [
    'piton-1.2.3-macos-arm64.dmg', 'piton-1.2.3-macos-arm64-app.tar.gz', 'piton-1.2.3-android-arm64.apk',
  ]);
  assert.equal(uploads.size, 0);
  assert.equal(objects.size, 4);
  assert(!events.some(event => event.key.endsWith('.apk')));
  const stablePut = events.findIndex(e => e.method === 'PUT' && e.key === 'piton/channels/stable.json');
  for (const artifact of catalog.artifacts) {
    if (artifact.platform === 'android-arm64') {
      assert.equal(artifact.delivery, 'github-actions-artifact');
      assert.equal(artifact.downloadFormat, 'zip');
      assert.equal(artifact.url, androidArtifact.url);
      assert.equal(artifact.expiresAt, '2999-01-01T00:00:00.000Z');
      assert.equal(sha256(await readFile(path.join(root, artifact.platform, artifact.file))), artifact.sha256);
      continue;
    }
    assert.equal(artifact.delivery, 'oss');
    const key = `piton/releases/1.2.3/${artifact.platform}/${artifact.file}`;
    assert.equal(artifact.url, client.url(key, true).href);
    assert.equal(sha256(objects.get(key).body), artifact.sha256);
    assert(events.some((event, index) => index < stablePut && event.method === 'GET' && event.key === key && !event.signed));
  }
  assert(events.filter(e => !e.signed).every(e => ['GET', 'HEAD'].includes(e.method)));
  assert.match(await readFile(summaryFile, 'utf8'), /android-arm64/);
  assert.match(await readFile(summaryFile, 'utf8'), /stable catalog/);
});

test('a 1.0.1 release advances the original three-platform stable without changing any 1.0.0 object', async t => {
  const { client, objects, events } = await service(t);
  const oldRoot = await artifacts(t, '1.0.0');
  const stableKey = 'piton/channels/stable.json';
  const oldManifest = 'piton/releases/1.0.0/manifest.json';
  const previous = await publish({ androidArtifact, root: oldRoot, client });
  for (const [kind, suffix] of [['installer', '-setup.exe'], ['archive', '.zip']]) {
    const file = `piton-1.0.0-windows-x64${suffix}`;
    const key = `piton/releases/1.0.0/windows-x64/${file}`;
    const body = Buffer.from(file);
    objects.set(key, { body, sha256: sha256(body) });
    previous.artifacts.splice(previous.artifacts.length - 1, 0, {
      platform: 'windows-x64', kind, file, size: body.length, sha256: sha256(body), delivery: 'oss', url: client.url(key, true).href,
    });
  }
  const bytes = Buffer.from(JSON.stringify(previous, null, 2) + '\n');
  for (const key of [stableKey, oldManifest]) objects.set(key, { body: bytes, sha256: sha256(bytes) });
  const oldObjects = [...objects.entries()].filter(([key]) => key.startsWith('piton/releases/1.0.0/'));
  events.length = 0;
  await assert.rejects(publish({ androidArtifact, root: oldRoot, client }), /Same version has different/);
  assert(!events.some(event => event.signed));
  const root = await artifacts(t, '1.0.1');
  const next = await publish({ androidArtifact, root, client });
  assert.deepEqual(JSON.parse(objects.get(stableKey).body), next);
  assert.deepEqual(objects.get(stableKey).body, objects.get('piton/releases/1.0.1/manifest.json').body);
  assert.deepEqual(next.artifacts.map(entry => entry.platform), ['macos-arm64', 'macos-arm64', 'android-arm64']);
  for (const [key, object] of oldObjects) assert.deepEqual(objects.get(key), object);
  assert(!events.some(event => event.key.startsWith('piton/releases/1.0.0/')));
});

test('unexpected platform, extra file or incorrect canonical filename fails before OSS access', async t => {
  const root = await artifacts(t), { client, events } = await service(t);
  const windows = path.join(root, 'windows-x64');
  await mkdir(windows);
  await assert.rejects(makeMetadata({ root, platform: 'windows-x64', version: '1.2.3', commit, files: [] }), /Unsupported artifact platform/);
  await assert.rejects(publish({ androidArtifact, root, client }), /Unexpected release platform/);
  await rm(windows, { recursive: true });
  const extra = path.join(root, 'android-arm64', 'unused.apk');
  await writeFile(extra, 'extra bytes');
  await assert.rejects(publish({ androidArtifact, root, client }), /Unexpected files/);
  await rm(extra);
  const manifest = path.join(root, 'macos-arm64', 'manifest.json');
  const metadata = JSON.parse(await readFile(manifest));
  metadata.files.find(entry => entry.kind === 'archive').file = 'piton-1.2.2-macos-arm64-app.tar.gz';
  await writeFile(manifest, JSON.stringify(metadata));
  await assert.rejects(publish({ androidArtifact, root, client }), /Unexpected artifact filename/);
  assert.equal(events.length, 0);
});

test('same release is idempotent without re-uploading immutable objects; different content is refused', async t => {
  const root = await artifacts(t), { client, events, objects } = await service(t);
  await publish({ androidArtifact, root, client });
  const initialUploads = events.filter(e => e.query.includes('uploads') || e.method === 'PUT' && e.key.includes('/releases/')).length;
  await publish({ androidArtifact, root, client });
  assert.equal(events.filter(e => e.query.includes('uploads') || e.method === 'PUT' && e.key.includes('/releases/')).length, initialUploads);
  await assert.rejects(publish({ root, client, androidArtifact: { ...androidArtifact, url: androidArtifact.url.replace('/456', '/789') } }), /Same version has different/);
  const platform = 'android-arm64', file = 'piton-1.2.3-android-arm64.apk';
  const stable = objects.get('piton/channels/stable.json').body;
  await writeFile(path.join(root, platform, file), 'different valid build');
  await makeMetadata({ root, platform, version: '1.2.3', commit, files: [{ kind: 'installer', file }] });
  await assert.rejects(publish({ androidArtifact, root, client }), /Same version has different/);
  assert.deepEqual(objects.get('piton/channels/stable.json').body, stable);
});

test('missing, malformed, foreign or expired Android references cause zero OSS requests', async t => {
  const root = await artifacts(t), { client, events } = await service(t);
  const invalid = [undefined, {}, { url: androidArtifact.url }, { expiresAt: androidArtifact.expiresAt },
    ...['http://github.com/dcdyouget/Piton/actions/runs/123/artifacts/456',
      'https://github.com/other/Piton/actions/runs/123/artifacts/456',
      `${androidArtifact.url}?token=secret`, `${androidArtifact.url}#fragment`, `${androidArtifact.url}\n`,
      'https://github.com@evil.example/dcdyouget/Piton/actions/runs/123/artifacts/456',
      'https://github.com/dcdyouget/Piton/actions/runs/123/artifacts/../456',
      'https://github.com/dcdyouget/Piton/actions/runs/no/artifacts/456'].map(url => ({ ...androidArtifact, url })),
    ...['not-a-date', '2020-01-01T00:00:00Z', '2999-02-30T00:00:00Z', '2999-01-01T24:00:00Z',
      '2999-01-01T00:00:00', '2999-13-01T00:00:00Z'].map(expiresAt => ({ ...androidArtifact, expiresAt }))];
  for (const reference of invalid) {
    await assert.rejects(publish({ root, client, androidArtifact: reference }), /PITON_ANDROID_ARTIFACT_|artifact has expired/);
  }
  assert.equal(events.length, 0);
  await assert.rejects(main(['publish', '--root', root], { OSS_ACCESS_KEY_ID: 'fixture', OSS_ACCESS_KEY_SECRET: 'fixture' }), /PITON_ANDROID_ARTIFACT_URL/);
  await assert.rejects(main(['publish', '--root', root], { OSS_ACCESS_KEY_ID: 'fixture', OSS_ACCESS_KEY_SECRET: 'fixture',
    PITON_ANDROID_ARTIFACT_URL: androidArtifact.url, PITON_ANDROID_ARTIFACT_EXPIRES_AT: 'invalid' }), /PITON_ANDROID_ARTIFACT_EXPIRES_AT/);
});

test('missing platform, corrupt local bytes, or symlink input cause zero network requests', async t => {
  const root = await artifacts(t), { client, events } = await service(t);
  const manifest = path.join(root, 'android-arm64/manifest.json'), original = await readFile(manifest);
  await rm(manifest);
  await assert.rejects(publish({ androidArtifact, root, client })); assert.equal(events.length, 0);
  await writeFile(manifest, original);
  const file = path.join(root, 'android-arm64/piton-1.2.3-android-arm64.apk'), bytes = await readFile(file);
  await writeFile(file, 'tampered');
  await assert.rejects(publish({ androidArtifact, root, client }), /integrity mismatch/); assert.equal(events.length, 0);
  await rm(file); const actual = path.join(root, 'outside.apk'); await writeFile(actual, bytes); await symlink(actual, file);
  await assert.rejects(publish({ androidArtifact, root, client }), /regular files/); assert.equal(events.length, 0);
});

test('multipart part and HTTP-200 completion errors abort uploads and never publish stable', async t => {
  for (const failure of ['partError', 'completeError']) {
    await t.test(failure, async t => {
      const root = await artifacts(t), fixture = await service(t, { [failure]: true });
      await assert.rejects(publish({ androidArtifact, root, client: fixture.client }), error => !error.message.includes('do-not-log-fixture-secret'));
      assert.equal(fixture.uploads.size, 0);
      assert(fixture.events.some(e => e.method === 'DELETE' && e.query.includes('uploadId')));
      assert(!fixture.objects.has('piton/channels/stable.json'));
    });
  }
});

test('mixed source commits are rejected before uploading any platform', async t => {
  const root = await artifacts(t), { client, events } = await service(t);
  const filename = path.join(root, 'android-arm64/manifest.json');
  const metadata = JSON.parse(await readFile(filename, 'utf8'));
  metadata.commit = 'b'.repeat(40);
  await writeFile(filename, JSON.stringify(metadata));
  await assert.rejects(publish({ androidArtifact, root, client }), /source commits differ/);
  assert.equal(events.length, 0);
});

test('multipart hashes the transmitted bytes before committing a changed local file', async t => {
  const root = await artifacts(t), { client, uploads, objects, events } = await service(t);
  const release = await loadArtifacts(root), file = release.artifacts[0];
  await writeFile(file.path, Buffer.alloc(file.size, 42));
  await assert.rejects(client.putFile('piton/mutated.dmg', file), /changed during multipart/);
  assert.equal(uploads.size, 0); assert.equal(objects.size, 0);
  assert(events.some(e => e.method === 'DELETE' && e.query.includes('uploadId')));
  assert(!events.some(e => e.method === 'POST' && e.query.includes('uploadId')));
});

test('public GET hash failure blocks stable even when HEAD size and metadata match', async t => {
  const root = await artifacts(t), { client, objects } = await service(t, { corruptGet: true });
  await assert.rejects(publish({ androidArtifact, root, client }), /Public SHA-256 mismatch/);
  assert(!objects.has('piton/channels/stable.json'));
});

test('existing immutable object with different bytes is never overwritten', async t => {
  const root = await artifacts(t), { client, objects, events } = await service(t);
  const key = 'piton/releases/1.2.3/macos-arm64/piton-1.2.3-macos-arm64.dmg';
  objects.set(key, { body: Buffer.from('old release'), sha256: sha256('old release') });
  await assert.rejects(publish({ androidArtifact, root, client }), /Public size mismatch/);
  assert.equal(objects.get(key).body.toString(), 'old release');
  assert(!events.some(e => e.signed));
});

test('preflight exercises signed PUT, unauthenticated public SHA verification, and cleanup', async t => {
  const { client, objects, events } = await service(t);
  await preflight(client);
  assert.equal(objects.size, 0);
  assert(events.some(e => e.method === 'PUT' && e.signed));
  assert(events.some(e => e.method === 'GET' && !e.signed));
  assert(events.every(e => /^piton\/ci-check\/[a-f0-9-]+\/probe\.txt$/.test(e.key)));
  assert.equal(events.at(-1).method, 'DELETE');
});

test('public read failures delete the preflight probe without exposing response secrets', async t => {
  for (const method of ['HEAD', 'GET']) {
    await t.test(method, async t => {
      const { client, objects, events } = await service(t, { publicForbidden: method });
      await assert.rejects(preflight(client), error => {
        assert.match(error.message, new RegExp(`Public OSS ${method} piton/ci-check/[a-f0-9-]+/probe\\.txt: HTTP 400`));
        if (method === 'GET') assert.match(error.message, /OSS ApkDownloadForbidden, EC 0048-00000200$/);
        else assert.match(error.message, /OSS Unknown$/); // HTTP HEAD has no response body.
        for (const secret of [credentials.accessKeyId, credentials.accessKeySecret, 'fixture-token', 'do-not-log-fixture-secret', 'do-not-log-header-token']) {
          assert(!error.message.includes(secret));
        }
        assert(!error.message.includes('<Error>'));
        return true;
      });
      assert.equal(objects.size, 0);
      assert(events.some(e => e.method === 'PUT' && e.signed));
      assert.equal(events.at(-1).method, 'DELETE');
      assert(events.at(-1).signed);
      assert(events.every(e => e.key.startsWith('piton/ci-check/') && e.key.endsWith('/probe.txt')));
    });
  }
});

test('public error fields reject reflected credentials and unsafe XML values', async t => {
  const { client, objects, events } = await service(t, { publicForbidden: 'GET', unsafeErrorFields: true });
  await assert.rejects(preflight(client), error => {
    assert.match(error.message, /probe\.txt: HTTP 400, OSS Unknown$/);
    assert(!error.message.includes(credentials.accessKeySecret));
    assert(!error.message.includes('unsafe-field'));
    assert(!error.message.includes('fixture-token'));
    return true;
  });
  assert.equal(objects.size, 0);
  assert.equal(events.at(-1).method, 'DELETE');
});

test('redirects are not followed and cannot receive OSS credentials', async t => {
  const { client, events } = await service(t, { redirect: true });
  await assert.rejects(client.publicRead('piton/probe'), /HTTP 302/);
  assert.equal(events.length, 1);
});

test('configuration stays in piton namespace, rejects insecure endpoints, and SemVer prevents downgrade', async t => {
  const env = { OSS_ACCESS_KEY_ID: 'id', OSS_ACCESS_KEY_SECRET: 'secret' };
  assert.equal(configFromEnv(env).prefix, 'piton');
  assert.equal(configFromEnv(env).bucket, 'buddy-release');
  assert.throws(() => configFromEnv({ ...env, OSS_PREFIX: 'buddy' }), /piton namespace/);
  assert.throws(() => new OssClient({ ...configFromEnv(env), endpoint: 'http://example.com' }), /HTTPS/);
  assert(compareVersions('1.0.0-beta.10', '1.0.0-beta.2') > 0);
  assert(compareVersions('1.0.0', '1.0.0-beta.10') > 0);
  const root = await artifacts(t), { client, objects } = await service(t);
  objects.set('piton/channels/stable.json', { body: Buffer.from(JSON.stringify({ schema: 1, product: 'piton', purpose: 'downloads', version: '9.0.0' })) });
  await assert.rejects(publish({ androidArtifact, root, client }), /downgrade/);
  assert.equal(objects.size, 1);
});

test('transport has a bounded timeout', async t => {
  const server = createServer(() => {}); server.listen(0, '127.0.0.1'); await once(server, 'listening');
  t.after(() => { server.closeAllConnections(); server.close(); });
  await assert.rejects(wireRequest(new URL(`http://127.0.0.1:${server.address().port}/`), { timeoutMs: 30 }), /timed out/);
});
