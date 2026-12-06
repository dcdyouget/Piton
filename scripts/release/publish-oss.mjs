#!/usr/bin/env node
// SPDX-License-Identifier: MIT
// Publish the stable catalog consumed by Piton's clients.
import { createReadStream } from 'node:fs';
import { lstat, readFile, readdir, writeFile, appendFile } from 'node:fs/promises';
import { createHash, randomUUID } from 'node:crypto';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { OssClient, objectKey } from './oss-client.mjs';

const releaseFiles = {
  'macos-arm64': { installer: '.dmg', archive: '-app.tar.gz' },
  'android-arm64': { installer: '.apk' },
};
export const platforms = Object.keys(releaseFiles);
const validVersion = version => typeof version === 'string' && version.length <= 80 && /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-(?:0|[1-9]\d*|\d*[A-Za-z-][A-Za-z0-9-]*)(?:\.(?:0|[1-9]\d*|\d*[A-Za-z-][A-Za-z0-9-]*))*)?$/.test(version);
const check = (condition, message) => { if (!condition) throw new Error(message); };
const jsonBytes = value => Buffer.from(`${JSON.stringify(value, null, 2)}\n`);

export function compareVersions(a, b) {
  check(validVersion(a) && validVersion(b), 'Invalid release version');
  const split = v => { const at = v.indexOf('-'); return [at < 0 ? v : v.slice(0, at), at < 0 ? null : v.slice(at + 1).split('.')]; };
  const [ac, ap] = split(a), [bc, bp] = split(b);
  for (let i = 0; i < 3; i++) {
    const x = BigInt(ac.split('.')[i]), y = BigInt(bc.split('.')[i]);
    if (x !== y) return x > y ? 1 : -1;
  }
  if (ap === null || bp === null) return ap === bp ? 0 : ap === null ? 1 : -1;
  for (let i = 0; i < Math.max(ap.length, bp.length); i++) {
    if (ap[i] === undefined || bp[i] === undefined) return ap[i] === undefined ? -1 : 1;
    if (ap[i] === bp[i]) continue;
    const an = /^\d+$/.test(ap[i]), bn = /^\d+$/.test(bp[i]);
    if (an && bn) return BigInt(ap[i]) > BigInt(bp[i]) ? 1 : -1;
    if (an !== bn) return an ? -1 : 1;
    return ap[i] > bp[i] ? 1 : -1;
  }
  return 0;
}

async function regularFile(filename) {
  const stat = await lstat(filename);
  check(stat.isFile() && !stat.isSymbolicLink(), 'Artifact and manifest inputs must be regular files');
  return stat;
}
export async function fileDigest(filename) {
  const stat = await regularFile(filename);
  check(stat.size > 0 && Number.isSafeInteger(stat.size), 'Artifact is empty or too large');
  const digest = createHash('sha256'); let size = 0;
  for await (const chunk of createReadStream(filename)) { digest.update(chunk); size += chunk.length; }
  check(size === stat.size, 'Artifact changed while hashing');
  return { size, sha256: digest.digest('hex') };
}
function validateNames(platform, version, files) {
  check(platforms.includes(platform), 'Unsupported artifact platform');
  const expected = releaseFiles[platform];
  check(Array.isArray(files) && files.length === Object.keys(expected).length, `Incomplete files for ${platform}`);
  const kinds = new Set();
  for (const { kind, file } of files) {
    check(Object.hasOwn(expected, kind) && !kinds.has(kind), `Duplicate or unexpected artifact kind for ${platform}`);
    check(file === `piton-${version}-${platform}${expected[kind]}`, `Unexpected artifact filename for ${platform}/${kind}`);
    kinds.add(kind);
  }
}

export async function makeMetadata({ root, platform, version, commit, files }) {
  check(validVersion(version), 'Version must be SemVer without build metadata');
  check(/^[a-f0-9]{40}$/.test(commit ?? ''), 'Commit must be a full lowercase Git SHA');
  validateNames(platform, version, files);
  const directory = path.resolve(root, platform);
  const entries = [];
  for (const file of files) entries.push({ kind: file.kind, file: file.file, ...await fileDigest(path.join(directory, file.file)) });
  const metadata = { schema: 1, product: 'piton', version, commit, platform, files: entries };
  await writeFile(path.join(directory, 'manifest.json'), jsonBytes(metadata));
  return metadata;
}

export async function loadArtifacts(root, { version, commit } = {}) {
  const directories = await readdir(root, { withFileTypes: true });
  check(directories.every(entry => !entry.isDirectory() || platforms.includes(entry.name)), 'Unexpected release platform directory');
  const artifacts = []; let common;
  for (const platform of platforms) {
    const directory = path.resolve(root, platform);
    const stat = await lstat(directory);
    check(stat.isDirectory() && !stat.isSymbolicLink(), 'Platform directory must not be a symlink');
    const manifestPath = path.join(directory, 'manifest.json');
    check((await regularFile(manifestPath)).size < 65536, 'Artifact manifest is too large');
    const metadata = JSON.parse(await readFile(manifestPath, 'utf8'));
    check(metadata.schema === 1 && metadata.product === 'piton' && metadata.platform === platform, `Invalid platform manifest: ${platform}`);
    check(validVersion(metadata.version) && /^[a-f0-9]{40}$/.test(metadata.commit ?? ''), 'Invalid version or source commit');
    common ??= { version: metadata.version, commit: metadata.commit };
    check(metadata.version === common.version && metadata.commit === common.commit, 'Platform version/source commits differ');
    check(!version || version === common.version, 'RELEASE_VERSION does not match artifacts');
    check(!commit || commit === common.commit, 'RELEASE_COMMIT does not match artifacts');
    validateNames(platform, metadata.version, metadata.files);
    const expectedNames = new Set(['manifest.json', ...metadata.files.map(file => file.file)]);
    check((await readdir(directory)).every(name => expectedNames.has(name)), `Unexpected files in ${platform} artifact`);
    for (const kind of Object.keys(releaseFiles[platform])) {
      const file = metadata.files.find(f => f.kind === kind);
      check(Number.isSafeInteger(file.size) && file.size > 0 && /^[a-f0-9]{64}$/.test(file.sha256 ?? ''), 'Invalid artifact size or SHA-256');
      const filename = path.join(directory, file.file), actual = await fileDigest(filename);
      check(actual.size === file.size && actual.sha256 === file.sha256, `Local artifact integrity mismatch: ${platform}/${file.file}`);
      artifacts.push({ platform, kind, file: file.file, ...actual, path: filename });
    }
  }
  return { ...common, artifacts };
}

export function configFromEnv(env = process.env) {
  const bucket = env.OSS_BUCKET || 'buddy-release';
  const endpoint = env.OSS_ENDPOINT || `https://${bucket}.oss-cn-beijing.aliyuncs.com`;
  const publicBase = env.OSS_PUBLIC_BASE || endpoint;
  const prefix = env.OSS_PREFIX || 'piton';
  objectKey(prefix);
  check(prefix.split('/')[0] === 'piton', 'OSS_PREFIX must stay inside the piton namespace');
  check(env.OSS_ACCESS_KEY_ID && env.OSS_ACCESS_KEY_SECRET, 'OSS_ACCESS_KEY_ID and OSS_ACCESS_KEY_SECRET are required');
  return { bucket, endpoint, publicBase, prefix, accessKeyId: env.OSS_ACCESS_KEY_ID.trim(), accessKeySecret: env.OSS_ACCESS_KEY_SECRET.trim(),
    ...(env.OSS_SECURITY_TOKEN ? { securityToken: env.OSS_SECURITY_TOKEN } : {}) };
}

export function validateAndroidArtifact({ url, expiresAt } = {}) {
  check(typeof url === 'string' && !/\s/.test(url) && /^https:\/\/github\.com\/dcdyouget\/Piton\/actions\/runs\/[1-9]\d*\/artifacts\/[1-9]\d*$/.test(url),
    'PITON_ANDROID_ARTIFACT_URL must identify a GitHub Actions artifact in dcdyouget/Piton');
  check(typeof expiresAt === 'string' && /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d{3})?Z$/.test(expiresAt),
    'PITON_ANDROID_ARTIFACT_EXPIRES_AT must be a UTC ISO timestamp');
  const expiry = new Date(expiresAt);
  check(Number.isFinite(expiry.getTime()) && expiry.toISOString().replace('.000Z', 'Z') === expiresAt.replace('.000Z', 'Z'),
    'PITON_ANDROID_ARTIFACT_EXPIRES_AT is not a valid calendar date');
  check(expiry.getTime() > Date.now(), 'Android GitHub Actions artifact has expired');
  return { url, expiresAt: expiry.toISOString() };
}

export function catalogFor(release, client, prefix, androidArtifact) {
  return { schema: 1, product: 'piton', purpose: 'downloads', version: release.version, commit: release.commit,
    artifacts: release.artifacts.map(({ platform, kind, file, size, sha256 }) => ({ platform, kind, file, size, sha256,
      ...(platform === 'android-arm64'
        ? { delivery: 'github-actions-artifact', downloadFormat: 'zip', ...androidArtifact }
        : { delivery: 'oss', url: client.url(`${prefix}/releases/${release.version}/${platform}/${file}`, true).href }) })) };
}

async function allowStable(client, key, catalog) {
  const previous = await client.publicRead(key);
  if (!previous) return;
  let value; try { value = JSON.parse(previous.body); } catch { throw new Error('Existing stable catalog is invalid'); }
  check(value.schema === 1 && value.product === 'piton' && value.purpose === 'downloads' && validVersion(value.version), 'Existing stable catalog is not a Piton download catalog');
  const order = compareVersions(catalog.version, value.version);
  check(order >= 0, 'Refusing to downgrade the stable download catalog');
  if (order === 0) check(jsonBytes(value).equals(jsonBytes(catalog)), 'Same version has different release contents');
}

export async function publish({ root, client, prefix = 'piton', version, commit, summaryFile, androidArtifact }) {
  // Complete local validation before the first network request or upload.
  const android = validateAndroidArtifact(androidArtifact);
  const release = await loadArtifacts(root, { version, commit });
  const catalog = catalogFor(release, client, prefix, android), bytes = jsonBytes(catalog);
  const versionKey = `${prefix}/releases/${release.version}/manifest.json`, stableKey = `${prefix}/channels/stable.json`;
  await allowStable(client, stableKey, catalog);
  const priorVersion = await client.publicRead(versionKey);
  if (priorVersion) check(priorVersion.body.equals(bytes), 'Immutable version manifest has different contents');
  for (const file of release.artifacts.filter(file => file.platform === 'macos-arm64')) {
    await client.putFile(`${prefix}/releases/${release.version}/${file.platform}/${file.file}`, file);
  }
  await client.putBuffer(versionKey, bytes, { immutable: true, contentType: 'application/json; charset=utf-8' });
  // The workflow must serialize publications; recheck after potentially lengthy uploads.
  await allowStable(client, stableKey, catalog);
  await client.putBuffer(stableKey, bytes, { immutable: false, contentType: 'application/json; charset=utf-8' });
  if (summaryFile) {
    const lines = [`## Piton ${release.version}`, '', `Source: \`${release.commit}\``, '',
      'Installed Piton clients check the stable catalog for newer releases.', '',
      `Android is a GitHub Actions artifact ZIP (GitHub sign-in may be required), expires ${android.expiresAt}. Android size and SHA-256 below describe the extracted signed APK, not the ZIP.`, '', '| Platform | Download | Bytes | SHA-256 |', '| --- | --- | ---: | --- |',
      ...catalog.artifacts.map(file => `| ${file.platform} | [${file.file}](${file.url}) | ${file.size} | \`${file.sha256}\` |`), '',
      `[Version manifest](${client.url(versionKey, true)}) · [Stable downloads](${client.url(stableKey, true)})`, ''];
    await appendFile(summaryFile, lines.join('\n'));
  }
  return catalog;
}

export async function preflight(client, prefix = 'piton') {
  const key = `${prefix}/ci-check/${randomUUID()}/probe.txt`;
  try { await client.putBuffer(key, Buffer.from('Piton OSS write/read verification\n')); }
  finally { await client.signed('DELETE', key); }
}

function options(args) {
  const result = { files: [] };
  for (let i = 0; i < args.length; i += 2) {
    const option = args[i], value = args[i + 1];
    check(value && ['--root', '--platform', '--version', '--commit', '--file'].includes(option), 'Invalid command arguments');
    if (option === '--file') {
      const match = /^(installer|archive)=([^=]+)$/.exec(value);
      check(match, '--file must be kind=basename'); result.files.push({ kind: match[1], file: match[2] });
    } else { check(result[option.slice(2)] === undefined, 'Duplicate command option'); result[option.slice(2)] = value; }
  }
  return result;
}

export async function main(argv = process.argv.slice(2), env = process.env) {
  const [command, ...args] = argv;
  if (command === 'metadata') {
    const input = options(args); check(input.root, '--root is required');
    const result = await makeMetadata(input); console.log(`Prepared ${result.platform} metadata (${result.files.length} files)`); return;
  }
  check(command === 'preflight' || command === 'publish', 'Usage: publish-oss.mjs metadata|preflight|publish');
  const config = configFromEnv(env), client = new OssClient(config);
  if (command === 'preflight') { check(args.length === 0, 'preflight accepts no arguments'); await preflight(client, config.prefix); console.log('OSS preflight passed'); return; }
  const input = options(args); check(input.root && args.length === 2, 'publish requires only --root');
  const catalog = await publish({ root: input.root, client, prefix: config.prefix, version: env.RELEASE_VERSION,
    commit: env.RELEASE_COMMIT, summaryFile: env.GITHUB_STEP_SUMMARY,
    androidArtifact: { url: env.PITON_ANDROID_ARTIFACT_URL, expiresAt: env.PITON_ANDROID_ARTIFACT_EXPIRES_AT } });
  console.log(`Published Piton ${catalog.version}: ${client.url(`${config.prefix}/channels/stable.json`, true)}`);
}

if (process.argv[1] && fileURLToPath(import.meta.url) === path.resolve(process.argv[1])) {
  main().catch(error => {
    let message = error.message;
    for (const name of ['OSS_ACCESS_KEY_ID', 'OSS_ACCESS_KEY_SECRET', 'OSS_SECURITY_TOKEN']) {
      if (process.env[name]) message = message.split(process.env[name]).join('[redacted]');
    }
    console.error(message); process.exitCode = 1;
  });
}
