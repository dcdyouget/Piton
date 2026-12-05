import { randomBytes, createHash } from 'node:crypto';
import { readFile, writeFile, rename } from 'node:fs/promises';
import { resolve } from 'node:path';
import { edgeRoot } from './runtime.mjs';
const at = process.argv.indexOf('--state-dir');
const dir = resolve(at < 0 ? resolve(edgeRoot, '.piton-server') : process.argv[at + 1]);
try {
  const path = resolve(dir, 'identity.json');
  const config = JSON.parse(await readFile(path, 'utf8'));
  const key = randomBytes(32).toString('base64url');
  const admin = process.argv.includes('--admin');
  const filename = admin ? 'admin-key' : 'link-key';
  config[admin ? 'adminKeyHashes' : 'keyHashes'] = [createHash('sha256').update(key).digest('hex')];
  await writeFile(resolve(dir, filename + '.next'), key + '\n', { mode: 0o600, flag: 'wx' });
  await writeFile(path + '.next', JSON.stringify(config, null, 2) + '\n', { mode: 0o600, flag: 'wx' });
  await rename(resolve(dir, filename + '.next'), resolve(dir, filename));
  await rename(path + '.next', path);
  console.log(`New key saved to the private ${filename} file. Restart Piton to revoke the previous key and disconnect existing sockets. Space identity is unchanged.`);
} catch { console.error('Key rotation failed; inspect file permissions and any .next files locally. No identity was reset.'); process.exitCode = 1; }
