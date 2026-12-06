// SPDX-License-Identifier: MIT
// Independent implementation of the public OSS V1 and multipart wire protocols.
// https://www.alibabacloud.com/help/en/oss/developer-reference/include-signatures-in-the-authorization-header
import http from 'node:http';
import https from 'node:https';
import { createHash, createHmac } from 'node:crypto';
import { open } from 'node:fs/promises';

const encode = value => encodeURIComponent(value).replace(/[!'()*]/g, c => `%${c.charCodeAt(0).toString(16).toUpperCase()}`);
export const sha256 = data => createHash('sha256').update(data).digest('hex');

export function objectKey(key) {
  if (typeof key !== 'string' || key.length > 1024 || key.split('/').some(p => !/^[A-Za-z0-9][A-Za-z0-9._-]*$/.test(p) || p === '..')) {
    throw new Error('Invalid OSS object key');
  }
  return key;
}

export function queryString(query = []) {
  return [...query].sort(([a], [b]) => a < b ? -1 : a > b ? 1 : 0)
    .map(([key, value]) => value === null ? encode(key) : `${encode(key)}=${encode(String(value))}`).join('&');
}

export function signingString({ method, bucket, key, query = [], headers }) {
  objectKey(key);
  const normalized = Object.fromEntries(Object.entries(headers).map(([k, v]) => [k.toLowerCase(), String(v).trim()]));
  const oss = Object.keys(normalized).filter(k => k.startsWith('x-oss-')).sort().map(k => `${k}:${normalized[k]}\n`).join('');
  // V1 signs decoded subresource values; the HTTP URL separately percent-encodes them.
  const queryText = [...query].sort(([a], [b]) => a < b ? -1 : a > b ? 1 : 0)
    .map(([name, value]) => value === null ? name : `${name}=${value}`).join('&');
  return `${method}\n${normalized['content-md5'] ?? ''}\n${normalized['content-type'] ?? ''}\n${normalized['x-oss-date'] ?? normalized.date ?? ''}\n${oss}/${bucket}/${key}${queryText ? `?${queryText}` : ''}`;
}

export function authorization(credentials, request) {
  if (!credentials.accessKeyId || !credentials.accessKeySecret) throw new Error('OSS credentials are required');
  return `OSS ${credentials.accessKeyId}:${createHmac('sha1', credentials.accessKeySecret).update(signingString(request)).digest('base64')}`;
}

// No redirects or proxy environment handling: credentials stay on the configured OSS endpoint.
export function wireRequest(url, { method = 'GET', headers = {}, body = Buffer.alloc(0), timeoutMs = 120000, hashOnly = false, maxBytes = 1024 * 1024 } = {}) {
  return new Promise((resolve, reject) => {
    const transport = url.protocol === 'https:' ? https : url.protocol === 'http:' ? http : null;
    if (!transport) return reject(new Error('Unsupported transport'));
    let timer, settled = false;
    const finish = (error, value) => {
      if (settled) return;
      settled = true; clearTimeout(timer);
      error ? reject(error) : resolve(value);
    };
    const req = transport.request(url, { method, headers: { ...headers, 'Content-Length': String(body.length) } }, res => {
      // Keep bounded error XML even for streamed hash verification; successful
      // artifact downloads never need to be buffered.
      const retainBody = !hashOnly || res.statusCode !== 200;
      const chunks = [], hash = createHash('sha256'); let size = 0;
      res.on('data', chunk => {
        size += chunk.length;
        if (retainBody && size > maxBytes) { req.destroy(); return finish(new Error('HTTP response exceeded its limit')); }
        hash.update(chunk); if (retainBody) chunks.push(chunk);
      });
      res.on('error', () => finish(new Error('HTTP response interrupted')));
      res.on('end', () => finish(null, { status: res.statusCode, headers: res.headers,
        body: retainBody ? Buffer.concat(chunks) : undefined, size, sha256: hash.digest('hex') }));
    });
    timer = setTimeout(() => { req.destroy(); finish(new Error('HTTP request timed out')); }, timeoutMs);
    req.on('error', error => {
      const code = /^[A-Z0-9_]{1,80}$/.test(error.code ?? '') ? ` (${error.code})` : '';
      finish(new Error(`HTTP transport failed${code}`));
    });
    req.end(body);
  });
}

function xmlValue(body, tag) {
  const value = new RegExp(`<${tag}>([^<]*)</${tag}>`).exec(body.toString())?.[1];
  return value?.replace(/&(amp|lt|gt|quot|apos);/g, (_, entity) => ({ amp: '&', lt: '<', gt: '>', quot: '"', apos: "'" }[entity]));
}
const xml = value => String(value).replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&apos;' }[c]));

export class OssError extends Error {
  constructor(stage, response, sensitive = []) {
    const field = (tag, pattern) => {
      const value = xmlValue(response.body ?? Buffer.alloc(0), tag);
      return pattern.test(value ?? '') && !sensitive.some(secret => secret && value.includes(secret)) ? value : undefined;
    };
    const code = field('Code', /^[A-Za-z0-9_-]{1,80}$/) ?? 'Unknown';
    const ec = field('EC', /^[0-9]{1,20}(?:-[0-9]{1,20}){0,3}$/);
    super(`${stage}: HTTP ${response.status}, OSS ${code}${ec ? `, EC ${ec}` : ''}`);
    this.status = response.status;
  }
}

export class OssClient {
  constructor(config, { allowHttp = false, timeoutMs = 120000, partSize = 4 * 1024 * 1024, multipartThreshold = 8 * 1024 * 1024, concurrency = 4 } = {}) {
    if (!/^[a-z0-9][a-z0-9-]{1,61}[a-z0-9]$/.test(config.bucket)) throw new Error('Invalid OSS bucket');
    this.config = config;
    for (const address of [config.endpoint, config.publicBase]) {
      const url = new URL(address);
      if ((url.protocol !== 'https:' && !(allowHttp && url.protocol === 'http:' && url.hostname === '127.0.0.1')) || url.username || url.password || url.search || url.hash || url.pathname !== '/') {
        throw new Error('OSS endpoints must be HTTPS origins without credentials or paths');
      }
    }
    this.timeoutMs = timeoutMs; this.partSize = partSize;
    this.multipartThreshold = multipartThreshold; this.concurrency = concurrency;
  }
  url(key, publicRead = false, query = []) {
    objectKey(key);
    const base = publicRead ? this.config.publicBase : this.config.endpoint;
    const q = queryString(query);
    return new URL(`${key}${q ? `?${q}` : ''}`, `${base.replace(/\/$/, '')}/`);
  }
  async signed(method, key, { query = [], headers = {}, body = Buffer.alloc(0) } = {}) {
    const sent = { Date: new Date().toUTCString(), 'Content-Type': 'application/octet-stream', ...headers };
    if (this.config.securityToken) sent['x-oss-security-token'] = this.config.securityToken;
    sent.Authorization = authorization(this.config, { method, bucket: this.config.bucket, key, query, headers: sent });
    const response = await wireRequest(this.url(key, false, query), { method, headers: sent, body, timeoutMs: this.timeoutMs });
    if (response.status < 200 || response.status >= 300 || /<Error[\s>]/.test(response.body.toString())) throw new OssError(method, response);
    return response;
  }
  async publicRead(key, { method = 'GET', hashOnly = false } = {}) {
    const response = await wireRequest(this.url(key, true), { method, hashOnly, timeoutMs: this.timeoutMs,
      headers: { 'Accept-Encoding': 'identity', 'Cache-Control': 'no-cache' } });
    if (response.status === 404) return null;
    if (response.status !== 200) throw new OssError(`Public OSS ${method} ${key}`, response,
      [this.config.accessKeyId, this.config.accessKeySecret, this.config.securityToken]);
    return response;
  }
  async verify(key, expected) {
    const head = await this.publicRead(key, { method: 'HEAD' });
    if (!head || String(expected.size) !== head.headers['content-length']) throw new Error(`Public size mismatch: ${key}`);
    const claimed = head.headers['x-oss-meta-sha256'];
    if (claimed && claimed !== expected.sha256) throw new Error(`Public SHA-256 metadata mismatch: ${key}`);
    const downloaded = await this.publicRead(key, { hashOnly: true });
    if (!downloaded || downloaded.size !== expected.size || downloaded.sha256 !== expected.sha256) throw new Error(`Public SHA-256 mismatch: ${key}`);
  }
  async putBuffer(key, data, { immutable = true, contentType = 'application/octet-stream' } = {}) {
    const expected = { size: data.length, sha256: sha256(data) };
    if (immutable && await this.publicRead(key, { method: 'HEAD' })) { await this.verify(key, expected); return; }
    try {
      await this.signed('PUT', key, { body: data, headers: { 'Content-Type': contentType,
        'Cache-Control': immutable ? 'public, max-age=31536000, immutable' : 'no-cache',
        'x-oss-meta-sha256': expected.sha256, ...(immutable ? { 'x-oss-forbid-overwrite': 'true' } : {}) } });
    } catch (error) {
      if (!(immutable && error instanceof OssError && error.status === 409)) throw error;
    }
    await this.verify(key, expected);
  }
  async putFile(key, file) {
    if (await this.publicRead(key, { method: 'HEAD' })) { await this.verify(key, file); return; }
    const handle = await open(file.path, 'r');
    try {
      if (file.size <= this.multipartThreshold) {
        const data = await handle.readFile();
        if (data.length !== file.size || sha256(data) !== file.sha256) throw new Error('Artifact changed after validation');
        await this.putBuffer(key, data); return;
      }
      const count = Math.ceil(file.size / this.partSize);
      if (count > 10000) throw new Error('Artifact exceeds multipart part limit');
      const metadata = { 'x-oss-meta-sha256': file.sha256, 'x-oss-forbid-overwrite': 'true', 'Cache-Control': 'public, max-age=31536000, immutable' };
      const created = await this.signed('POST', key, { query: [['uploads', null]], headers: metadata });
      const uploadId = xmlValue(created.body, 'UploadId');
      if (!uploadId) throw new Error('OSS omitted multipart upload ID');
      let committed = false;
      try {
        const completed = new Array(count), active = new Set(), uploadedHash = createHash('sha256');
        let failure;
        try {
          for (let index = 0; index < count && !failure; index++) {
            const offset = index * this.partSize, data = Buffer.alloc(Math.min(this.partSize, file.size - offset));
            const { bytesRead } = await handle.read(data, 0, data.length, offset);
            if (bytesRead !== data.length) throw new Error('Artifact truncated during upload');
            uploadedHash.update(data);
            const task = (async () => {
              try {
                const response = await this.signed('PUT', key, { query: [['partNumber', index + 1], ['uploadId', uploadId]], body: data });
                if (!response.headers.etag) throw new Error('OSS omitted part ETag');
                completed[index] = response.headers.etag;
              } catch (error) { failure ??= error; }
            })();
            active.add(task); task.finally(() => active.delete(task));
            if (active.size >= this.concurrency) await Promise.race(active);
          }
        } catch (error) { failure ??= error; }
        // Drain all in-flight requests before aborting, so none race a cancelled upload.
        await Promise.all(active);
        if (failure) throw failure;
        if (uploadedHash.digest('hex') !== file.sha256) throw new Error('Artifact changed during multipart upload');
        const body = Buffer.from(`<CompleteMultipartUpload>${completed.map((etag, i) => `<Part><PartNumber>${i + 1}</PartNumber><ETag>${xml(etag)}</ETag></Part>`).join('')}</CompleteMultipartUpload>`);
        await this.signed('POST', key, { query: [['uploadId', uploadId]], headers: { 'Content-Type': 'application/xml', 'x-oss-forbid-overwrite': 'true' }, body });
        committed = true;
      } finally {
        if (!committed) {
          try { await this.signed('DELETE', key, { query: [['uploadId', uploadId]] }); }
          catch { throw new Error('Multipart failed and abort failed; inspect unfinished uploads before retrying'); }
        }
      }
    } catch (error) {
      if (!(error instanceof OssError && error.status === 409)) throw error;
    } finally { await handle.close(); }
    await this.verify(key, file);
  }
}
