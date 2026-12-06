#!/usr/bin/env node
// Isolated fixture: private local credential files, two engines, standalone workerd.
// Build separately: cargo build -p zeron --bin piton-engine
//                  cargo build -p piton-link --example probe
// Run: node scripts/test-piton-e2e.mjs
import assert from 'node:assert/strict';
import { spawn, execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { createServer } from 'node:net';
import { once } from 'node:events';
import { mkdir, mkdtemp, readFile, writeFile, rm, readdir, access, lstat } from 'node:fs/promises';
import { createWriteStream } from 'node:fs';
import { resolve, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { randomBytes, randomUUID, createHash } from 'node:crypto';
import WebSocket from '../edge/node_modules/ws/wrapper.mjs';
import { buildWorker, initialize, configure, workerd } from '../edge/self-hosted/runtime.mjs';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const engine = resolve(root, 'target/debug/piton-engine');
const probeBinary = resolve(root, 'target/debug/examples/probe');
const sleep = ms => new Promise(r => setTimeout(r, ms));
const children = new Set();
const clients = new Set();
const report = { date: new Date().toISOString(), scope: 'single macOS host, two isolated engine instances', checks: [] };
let runDir, edgeProcess, edgeDir, endpoint, key, oldKey;
const instances = [];
function pass(check, detail) { report.checks.push({ check, detail }); console.log(`PASS: ${check}`); }
async function until(label, fn, timeout = 60000) {
  const deadline = Date.now() + timeout;
  let last;
  while (Date.now() < deadline) {
    try { const result = await fn(); if (result) return result; } catch (e) { last = e; }
    await sleep(150);
  }
  throw new Error(`${label} timed out${last ? `: ${last.message}` : ''}`);
}
async function port() {
  const server = createServer(); server.listen(0, '127.0.0.1');
  await once(server, 'listening'); const value = server.address().port;
  await new Promise(r => server.close(r)); return value;
}
function cleanEnv() {
  const env = { ...process.env };
  for (const name of Object.keys(env)) if (/^(ZERON_|PITON_)/.test(name)) delete env[name];
  return env;
}
async function probe(operation, instance, secret, expectFailure = false) {
  assert(!instance.child || instance.child.exitCode !== null || instance.child.signalCode !== null, 'profile changes require stopped engine');
  const child = spawn(probeBinary, [], { env: { ...cleanEnv(), PITON_LINK_ALLOW_LOOPBACK_HTTP: '1' }, stdio: ['pipe', 'pipe', 'pipe'] });
  let stdout = '', stderr = '';
  child.stdout.on('data', b => stdout += b); child.stderr.on('data', b => stderr += b);
  child.stdin.end(JSON.stringify({ operation, dataDir: instance.dir, ...(secret ? { endpoint, key: secret } : {}) }));
  const timeout = setTimeout(() => child.kill('SIGKILL'), 30000);
  const [code] = await once(child, 'exit');
  clearTimeout(timeout);
  assert(!secret || (!stdout.includes(secret) && !stderr.includes(secret)), 'probe must not echo secret');
  if (expectFailure) { assert.notEqual(code, null, 'probe timed out instead of rejecting key'); assert.notEqual(code, 0); return; }
  assert.equal(code, 0, `link probe ${operation}: ${stderr.trim()}`);
  return JSON.parse(stdout);
}
function launch(binary, args, env, log) {
  const stream = createWriteStream(log, { flags: 'a', mode: 0o600 });
  const child = spawn(binary, args, { cwd: root, env, stdio: ['ignore', 'pipe', 'pipe'] });
  child.logDone = once(stream, 'finish');
  children.add(child); child.stdout.pipe(stream, { end: false }); child.stderr.pipe(stream, { end: false });
  child.once('exit', () => children.delete(child));
  child.once('close', () => stream.end());
  return child;
}
async function terminate(child) {
  if (!child) return;
  if (child.exitCode !== null || child.signalCode !== null) { await child.logDone; return; }
  const exit = once(child, 'exit'); child.kill('SIGTERM');
  const timeout = setTimeout(() => child.kill('SIGKILL'), 5000);
  await exit; clearTimeout(timeout); await child.logDone;
}
async function startEdge() {
  const config = await configure(edgeDir, report.edgePort);
  edgeProcess = launch(workerd, ['serve', config], cleanEnv(), resolve(runDir, 'edge.log'));
  await until('workerd health', async () => (await fetch(endpoint + '/health', { signal: AbortSignal.timeout(1000) })).ok);
}
class Rpc {
  constructor(ws) {
    this.ws = ws; this.seq = 0; this.pending = new Map(); clients.add(this);
    ws.on('message', b => {
      for (const line of b.toString().trim().split('\n')) {
        const frame = JSON.parse(line); this.pending.get(frame.id)?.(frame);
      }
    });
    ws.on('error', () => {});
  }
  static async open(instance) {
    const token = (await readFile(resolve(instance.dir, 'ipc-token'), 'utf8')).trim();
    const ws = new WebSocket(`ws://127.0.0.1:${instance.port}`, { headers: { Authorization: `Bearer ${token}` }, handshakeTimeout: 2000 });
    await once(ws, 'open'); return new Rpc(ws);
  }
  async request(method, params = {}, predicate = null, timeout = 30000) {
    const id = ++this.seq;
    return new Promise((resolveValue, reject) => {
      const finish = (error, value) => {
        clearTimeout(timer); this.pending.delete(id);
        if (predicate && this.ws.readyState === WebSocket.OPEN) this.ws.send(JSON.stringify({ id, cancel: true }));
        if (error) reject(error); else resolveValue(value);
      };
      const timer = setTimeout(() => finish(new Error(`${method} timed out`)), timeout);
      this.pending.set(id, frame => {
        if (frame.err) return finish(new Error(`${method}: ${frame.err}`));
        if (predicate) {
          if (Object.hasOwn(frame, 'item') && predicate(frame.item)) finish(null, frame.item);
        } else if (Object.hasOwn(frame, 'ok')) finish(null, frame.ok);
      });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }
  call(method, params) { return this.request(method, params); }
  watch(method, predicate, params = {}) { return this.request(method, params, predicate, 60000); }
  close() { clients.delete(this); this.ws.terminate(); }
}
async function startEngine(instance) {
  const providerDir = resolve(instance.dir, 'provider-fixtures');
  await mkdir(providerDir, { recursive: true });
  const env = { ...cleanEnv(), PITON_DATA_DIR: instance.dir, PITON_IPC_PORT: String(instance.port),
    PITON_DEVICE_NAME: `Piton E2E ${instance.name}`, PITON_HARNESS: 'mock',
    PITON_LINK_ALLOW_LOOPBACK_HTTP: '1', PITON_EDGE_URL: endpoint,
    CLAUDE_CONFIG_DIR: resolve(providerDir, 'claude'), CODEX_HOME: resolve(providerDir, 'codex'),
    XDG_CONFIG_HOME: resolve(providerDir, 'config'), XDG_DATA_HOME: resolve(providerDir, 'data'),
    GROK_HOME: resolve(providerDir, 'grok'), PI_CODING_AGENT_DIR: resolve(providerDir, 'pi'),
    HERMES_HOME: resolve(providerDir, 'hermes'), AGY_ACP_FORCE_FILE_STORAGE: '1',
    SHELL: resolve(runDir, 'fixture-shell'), HISTFILE: resolve(instance.dir, 'terminal-history'),
    RUST_LOG: 'info', NO_PROXY: '127.0.0.1,localhost', no_proxy: '127.0.0.1,localhost' };
  instance.child = launch(engine, [], env, resolve(runDir, `engine-${instance.name}.log`));
  await writeFile(resolve(runDir, `engine-${instance.name}.pid`), `${instance.child.pid}\n`, { mode: 0o600 });
  (report.launches ??= []).push({ instance: instance.name, pid: instance.child.pid, at: new Date().toISOString() });
  instance.rpc = await until(`${instance.name} IPC`, async () => {
    assert.equal(instance.child.exitCode, null, `engine ${instance.name} exited`);
    return Rpc.open(instance);
  });
  await until(`${instance.name} engine ready`, async () => (await instance.rpc.call('EngineReady')).ready);
  return instance.rpc;
}
async function stopEngine(instance) {
  if (!instance.child || instance.child.exitCode !== null) return;
  // A just-cancelled watch or remote sync request can still be draining. Respect
  // the production idle gate instead of treating that short-lived refusal as a failure.
  const deadline = Date.now() + 15000;
  for (;;) {
    try {
      assert.deepEqual(await instance.rpc.call('StopEngine', { onlyIfIdle: true }), { ok: true });
      break;
    } catch (error) {
      if (!error.message.includes('StopEngine: link_busy:') || Date.now() >= deadline) throw error;
      await sleep(150);
    }
  }
  await until(`${instance.name} safe idle stop`, () => instance.child.exitCode !== null, 15000);
  await instance.child.logDone;
  instance.rpc.close(); instance.rpc = undefined;
}
async function createChat(instance, deviceId, existingSpaceId) {
  const spaceId = existingSpaceId ?? randomUUID(), chatId = randomUUID();
  if (!existingSpaceId) await instance.rpc.call('Mutate', { op: 'createSpace', spaceId, deviceId, path: resolve(runDir, 'workspace') });
  await instance.rpc.call('Mutate', { op: 'createChat', chatId, spaceId,
    config: { harness: 'mock', model: null, reasoning: null, sandbox: 'workspace-write' } });
  return { spaceId, chatId };
}
const has = id => rows => rows.some(row => row.id === id);
async function latestChats(instance) { return instance.rpc.watch('WatchChats', () => true); }
async function queueMock(instance, chatId) {
  await instance.rpc.call('QueueCommand', { chatId, command: { kind: 'run', messageId: randomUUID(),
    request: { prompt: 'Piton E2E fixture: report in', model: null, reasoning: null,
      cwd: resolve(runDir, 'workspace'), sandbox: 'workspace-write', autoApprove: true, resume: null } } });
}
async function completedMock(instance, chatId, hostDevice, checkIdle = true) {
  // Resubscribe for materialized reset snapshots; avoids reimplementing transcript deltas.
  await until('completed mock transcript', async () => {
    const frame = await instance.rpc.watch('WatchDocMessages', () => true, { chatId });
    return frame.reset?.some(entry => entry.role === 'assistant' && entry.status === 'complete'
      && entry.deviceId === hostDevice && JSON.stringify(entry).includes('Mock harness reporting in.'));
  });
  if (checkIdle) await instance.rpc.watch('WatchSessions', rows => rows.some(row => row.chatId === chatId && row.deviceId === hostDevice && row.status === 'idle'));
}
async function remoteTerminal(a, b, chatId, aDevice) {
  const terminal = await b.rpc.call('OpenTerminal', { targetDeviceId: aDevice, chatId,
    cwd: resolve(runDir, 'workspace'), cols: 80, rows: 24 });
  assert.equal(terminal.cwd, resolve(runDir, 'workspace'));
  assert(terminal.id);
  try {
    await assert.rejects(a.rpc.call('StopEngine', { onlyIfIdle: true }), /link_busy/);
    assert.equal((await a.rpc.call('LocalDevice')).deviceId, aDevice);
    let output = '';
    const observed = b.rpc.watch('SubscribeTerminal', event => {
      if (event.type === 'data') output += Buffer.from(event.data, 'base64').toString('utf8');
      return output.includes('PITON_E2E_TERMINAL_OK') && output.includes(resolve(runDir, 'workspace'));
    }, { targetDeviceId: aDevice, terminalId: terminal.id, afterSeq: 0, hostReplies: true });
    // Splitting the marker in the command means terminal input echo cannot satisfy the assertion.
    const command = "printf '%s%s\\n' PITON_E2E_ TERMINAL_OK\rpwd\r";
    await Promise.all([observed, b.rpc.call('WriteTerminal', { targetDeviceId: aDevice,
      terminalId: terminal.id, data: Buffer.from(command).toString('base64') })]);
    report.terminal = { id: terminal.id, cwd: terminal.cwd, markerObserved: true,
      route: 'normal remote terminal RPC; direct versus relay selection not explicitly asserted' };
  } finally {
    await b.rpc.call('CloseTerminal', { targetDeviceId: aDevice, terminalId: terminal.id });
  }
  pass('remote terminal opens on A, executes marker/pwd, streams output to B and closes; open terminal blocks idle stop');
}
async function assertPrivateCredential(instance, secret) {
  const directory = resolve(instance.dir, 'link-credentials');
  assert.equal((await lstat(directory)).mode & 0o777, 0o700);
  const files = await readdir(directory);
  assert.equal(files.length, 1, 'one credential and no temporary file expected');
  assert.match(files[0], /^[a-f0-9]{64}\.json$/);
  const path = resolve(directory, files[0]);
  const metadata = await lstat(path);
  assert(metadata.isFile() && !metadata.isSymbolicLink());
  assert.equal(metadata.mode & 0o777, 0o600);
  if (instance.credentialFile) assert.equal(path, instance.credentialFile, 'rotation changed credential identity');
  instance.credentialFile = path;
  const credential = JSON.parse(await readFile(path, 'utf8'));
  assert.deepEqual(Object.keys(credential), ['key']);
  assert(credential.key === secret, 'saved key differs');
  const config = await readFile(resolve(instance.dir, 'link.json'), 'utf8');
  for (const value of [secret, oldKey].filter(Boolean)) assert(!config.includes(value), 'secret in non-secret config');
}
async function assertNoSecretLogs() {
  async function visit(dir) {
    for (const entry of await readdir(dir, { withFileTypes: true })) {
      const path = resolve(dir, entry.name);
      if (entry.isDirectory()) await visit(path);
      else if (/\.log(?:\..*)?$|\.jsonl$/.test(entry.name)) {
        const data = await readFile(path, 'utf8');
        for (const secret of [key, oldKey].filter(Boolean)) assert(!data.includes(secret), 'secret leaked into log');
      }
    }
  }
  await visit(runDir);
}
async function run() {
  assert.equal(process.platform, 'darwin', 'this desktop regression targets macOS');
  await access(engine); await access(probeBinary); await access(workerd);
  for (const binary of [engine, probeBinary]) {
    assert((await readFile(binary)).includes(Buffer.from('link-credentials')),
      'stale binary: rebuild the engine and piton-link probe before running file-credential tests');
  }
  report.engineBuildId = (await promisify(execFile)(engine, ['--build-id'])).stdout.trim();
  report.checkoutCommit = (await promisify(execFile)('git', ['rev-parse', 'HEAD'], { cwd: root })).stdout.trim();
  await mkdir(resolve(root, '.local'), { recursive: true });
  runDir = await mkdtemp(resolve(root, '.local/piton-e2e-'));
  report.runDir = runDir; console.log(`Test artifacts: ${runDir}`);
  report.credentialStorage = 'private local JSON files; no Keychain';
  edgeDir = resolve(runDir, 'edge'); report.edgePort = await port(); endpoint = `http://127.0.0.1:${report.edgePort}`;
  await initialize(edgeDir); key = (await readFile(resolve(edgeDir, 'link-key'), 'utf8')).trim();
  await rm(resolve(edgeDir, 'link-key')); await rm(resolve(edgeDir, 'admin-key'));
  await buildWorker(); await startEdge();
  await mkdir(resolve(runDir, 'workspace')); await writeFile(resolve(runDir, 'workspace/fixture.txt'), 'Piton E2E remote file fixture\n');
  // The terminal fixture ignores the engine's -l argument and never loads user shell startup files.
  await writeFile(resolve(runDir, 'fixture-shell'), '#!/bin/sh\nexec /bin/bash --noprofile --norc -i\n', { mode: 0o700 });
  await promisify(execFile)('git', ['init', '--quiet', resolve(runDir, 'workspace')]);
  for (const name of ['A', 'B']) {
    const instance = { name, dir: resolve(runDir, `device-${name}`), port: await port() };
    await mkdir(instance.dir); instances.push(instance);
  }
  const [a, b] = instances;
  await startEngine(a); await startEngine(b);
  const aDevice = (await a.rpc.call('LocalDevice')).deviceId, bDevice = (await b.rpc.call('LocalDevice')).deviceId;
  assert.notEqual(aDevice, bDevice); assert.notEqual(a.port, b.port);
  for (const i of instances) { await access(resolve(i.dir, 'profiles/local')); await access(resolve(i.dir, 'device-id')); }
  assert.notEqual(await readFile(resolve(a.dir, 'ipc-token'), 'utf8'), await readFile(resolve(b.dir, 'ipc-token'), 'utf8'));
  report.devices = { A: { id: aDevice, port: a.port, dir: a.dir }, B: { id: bDevice, port: b.port, dir: b.dir } };
  const local = await createChat(a, aDevice);
  await a.rpc.watch('WatchChats', has(local.chatId));
  await queueMock(a, local.chatId); await completedMock(a, local.chatId, aDevice);
  assert(!(await latestChats(b)).some(row => row.id === local.chatId));
  pass('local mock history works; profiles, device IDs, IPC ports and tokens are isolated');
  await stopEngine(a); await stopEngine(b); pass('local engines stop through StopEngine onlyIfIdle');
  await probe('connect', a, randomBytes(32).toString('base64url'), true);
  assert.equal((await probe('status', a)).config, null); pass('wrong key rejected without changing local link metadata');
  const linkedA = await probe('connect', a, key), linkedB = await probe('connect', b, key);
  assert.equal(linkedA.profileId, linkedB.profileId); report.profileId = linkedA.profileId;
  for (const i of instances) await assertPrivateCredential(i, key);
  assert.notEqual(a.credentialFile, b.credentialFile);
  assert.notEqual(a.credentialFile.split('/').at(-1), b.credentialFile.split('/').at(-1));
  pass('real credential files are private JSON, separate from link metadata and isolated per data root');
  await startEngine(a); await startEngine(b);
  assert.equal((await a.rpc.call('LocalDevice')).deviceId, aDevice);
  assert.equal((await b.rpc.call('LocalDevice')).deviceId, bDevice);
  await a.rpc.watch('WatchDevices', has(bDevice)); await b.rpc.watch('WatchDevices', has(aDevice));
  for (const i of instances) {
    await access(resolve(i.dir, 'profiles/linked', linkedA.profileId));
    assert(!(await latestChats(i)).some(row => row.id === local.chatId));
  }
  pass('saved local credentials link both engines across process restart; registry devices mutually visible; local history stays private');
  const linked = await createChat(a, aDevice);
  await b.rpc.watch('WatchSpaces', has(linked.spaceId)); await b.rpc.watch('WatchChats', has(linked.chatId));
  const file = await b.rpc.call('ReadWorkspaceFile', { targetDeviceId: aDevice, spaceId: linked.spaceId, path: 'fixture.txt' });
  assert(JSON.stringify(file).includes('Piton E2E remote file fixture'));
  pass('space/chat rows synchronize and remote workspace file RPC returns fixture');
  await remoteTerminal(a, b, linked.chatId, aDevice);
  await queueMock(b, linked.chatId); await completedMock(b, linked.chatId, aDevice);
  pass('remote queued mock run executes on A; transcript and idle session synchronize to B');
  await terminate(edgeProcess); await startEdge();
  const afterRestart = await createChat(a, aDevice, linked.spaceId);
  await b.rpc.watch('WatchChats', has(afterRestart.chatId));
  pass('engines reconnect after workerd restart and synchronize new chat');
  await stopEngine(a); await stopEngine(b); await terminate(edgeProcess);
  const identityPath = resolve(edgeDir, 'identity.json'); const identity = JSON.parse(await readFile(identityPath, 'utf8'));
  oldKey = key; key = randomBytes(32).toString('base64url');
  identity.keyHashes = [createHash('sha256').update(key).digest('hex')];
  await writeFile(identityPath, JSON.stringify(identity), { mode: 0o600 }); await startEdge();
  assert.equal((await fetch(endpoint + '/link/identity', { headers: { Authorization: `Bearer ${oldKey}` } })).status, 401);
  for (const i of instances) {
    assert.equal((await probe('connect', i, key)).profileId, linkedA.profileId);
    await assertPrivateCredential(i, key);
  }
  await startEngine(a); await startEngine(b);
  await b.rpc.watch('WatchChats', has(linked.chatId)); await a.rpc.watch('WatchDevices', has(bDevice));
  pass('key rotation rejects old key and preserves profile and synced history across engine restart');
  await stopEngine(a); await probe('disconnect', a);
  assert.equal((await readdir(resolve(a.dir, 'link-credentials'))).length, 0);
  await startEngine(a);
  assert.equal((await a.rpc.call('LocalDevice')).deviceId, aDevice);
  await a.rpc.watch('WatchChats', has(local.chatId));
  await completedMock(a, local.chatId, aDevice, false);
  assert(!(await latestChats(a)).some(row => row.id === linked.chatId));
  pass('disconnect restores original local history and stable device ID');
  await stopEngine(a); assert.equal((await probe('connect', a, key)).profileId, linkedA.profileId);
  await startEngine(a); await a.rpc.watch('WatchChats', has(linked.chatId));
  assert(!(await latestChats(a)).some(row => row.id === local.chatId));
  pass('relink reopens prior synced history without importing local history');
  await stopEngine(a); await stopEngine(b); await assertNoSecretLogs();
  pass('no link key in engine/server logs'); report.success = true;
}
try { await run(); }
catch (error) {
  report.success = false; report.error = error.message; console.error(`FAIL: ${error.message}`); process.exitCode = 1;
  report.diagnostics = {};
  for (const instance of instances) if (instance.rpc?.ws.readyState === WebSocket.OPEN) {
    try {
      report.diagnostics[instance.name] = {
        sync: await instance.rpc.call('SyncStatus'),
        connectivity: await instance.rpc.watch('WatchConnectivity', () => true),
      };
    } catch { /* Keep the original failure if the engine already exited. */ }
  }
}
finally {
  for (const rpc of clients) rpc.close();
  for (const child of [...children]) await terminate(child);
  for (const instance of instances) {
    try {
      await probe('disconnect', instance);
      const files = await readdir(resolve(instance.dir, 'link-credentials')).catch(error => {
        if (error.code === 'ENOENT') return [];
        throw error;
      });
      assert.equal(files.length, 0, 'test credential remains after disconnect');
      (report.cleanedInstances ??= []).push(instance.name);
    }
    catch (error) { report.cleanupError = error.message; process.exitCode = 1; }
  }
  if (runDir) {
    await assertNoSecretLogs();
    if (report.cleanupError) report.success = false;
    await writeFile(resolve(runDir, 'result.json'), JSON.stringify(report, null, 2) + '\n', { mode: 0o600 });
    console.log(`Evidence: ${resolve(runDir, 'result.json')}`);
  }
}
