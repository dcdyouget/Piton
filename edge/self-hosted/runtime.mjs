import { randomBytes, randomUUID, createHash } from 'node:crypto';
import { mkdir, readFile, writeFile, stat, copyFile } from 'node:fs/promises';
import { resolve, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
export const edgeRoot = resolve(dirname(fileURLToPath(import.meta.url)), '..');
export const workerd = resolve(edgeRoot, 'node_modules/.bin/workerd');
const classes = { REGISTRY_ROOMS: 'RegistryRoom', DEVICE_ROOMS: 'DeviceRoom', CHAT_ROOMS: 'ChatRoom', BLOB_ROOMS: 'BlobRoom', PREVIEW_ROOMS: 'PeerRoom' };
export async function buildWorker() {
  const { build } = await import("esbuild");
  await build({ absWorkingDir: edgeRoot, entryPoints: ['src/piton/index.ts'], outfile: 'dist/piton/index.js', bundle: true, format: 'esm', platform: 'browser', target: 'es2022', external: ['cloudflare:workers'], logLevel: 'warning' });
}
export async function initialize(stateDir) {
  await mkdir(stateDir, { recursive: true, mode: 0o700 });
  const key = randomBytes(32).toString('base64url');
  const adminKey = randomBytes(32).toString('base64url');
  const spaceId = randomUUID();
  const config = { protocolVersion: 1, serverId: randomUUID(), spaceId, identity: { userId: randomUUID(), orgId: spaceId }, keyHashes: [createHash('sha256').update(key).digest('hex')], adminKeyHashes: [createHash('sha256').update(adminKey).digest('hex')] };
  // Exclusive creation deliberately refuses to reset any existing identity/data directory.
  await writeFile(resolve(stateDir, 'identity.json'), JSON.stringify(config, null, 2) + '\n', { flag: 'wx', mode: 0o600 });
  await writeFile(resolve(stateDir, 'link-key'), key + '\n', { flag: 'wx', mode: 0o600 });
  await writeFile(resolve(stateDir, 'admin-key'), adminKey + '\n', { flag: 'wx', mode: 0o600 });
}
export async function configure(stateDir, port) {
  const configFile = resolve(stateDir, 'identity.json');
  const config = JSON.parse(await readFile(configFile, 'utf8'));
  if (config.protocolVersion !== 1 || !/^[A-Za-z0-9_-]{1,128}$/.test(config.serverId)) throw new Error('Invalid Piton identity configuration');
  if ((await stat(configFile)).mode & 0o077) throw new Error('identity.json must be readable only by its owner (chmod 600)');
  if (!Number.isInteger(port) || port < 1024 || port > 65535) throw new Error('Port must be 1024..65535');
  await mkdir(resolve(stateDir, 'sqlite'), { recursive: true, mode: 0o700 });
  await copyFile(resolve(edgeRoot, "dist/piton/index.js"), resolve(stateDir, "worker.js"));
  const q = JSON.stringify;
  const namespaceId = createHash('sha256').update(JSON.stringify([config.serverId, config.spaceId, config.identity.userId])).digest('hex');
  const namespaces = Object.values(classes).map(name => `(className = ${q(name)}, uniqueKey = ${q(`piton-${namespaceId}-${name}-v1`)}, enableSql = true)`);
  const bindings = Object.entries(classes).map(([name, className]) => `(name = ${q(name)}, durableObjectNamespace = (className = ${q(className)}))`);
  bindings.push(`(name = "PITON_CONFIG", json = ${q(JSON.stringify(config))})`);
  // Persist sequence heads on each accepted write; process death must not regress cursors.
  for (const name of ['CHAT_RELAY_LAYER', 'CHAT_ROOM_WRITE_THROUGH', 'REGISTRY_ROOM_WRITE_THROUGH']) bindings.push(`(name = ${q(name)}, text = "1")`);
  const text = `using Workerd = import "/workerd/workerd.capnp";
const config :Workerd.Config = (
 services = [
  (name = "piton", worker = (
   modules = [(name = "index.js", esModule = embed "worker.js")],
   compatibilityDate = "2026-07-01",
   durableObjectNamespaces = [${namespaces.join(',\n')}],
   durableObjectStorage = (localDisk = "piton-data"),
   bindings = [${bindings.join(',\n')}]
  )),
  (name = "piton-data", disk = (path = ${q(resolve(stateDir, 'sqlite'))}, writable = true))
 ],
 sockets = [(name = "http", address = ${q(`127.0.0.1:${port}`)}, http = (), service = "piton")]
);
`;
  const path = resolve(stateDir, 'workerd.capnp');
  await writeFile(path, text, { mode: 0o600 });
  return path;
}
