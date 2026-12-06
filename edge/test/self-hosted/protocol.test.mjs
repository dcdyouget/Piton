import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { mkdtemp, readFile, writeFile, rm, readdir, cp } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { createServer } from 'node:net';
import { once } from 'node:events';
import { randomBytes, createHash, generateKeyPairSync, sign } from 'node:crypto';
import WebSocket from 'ws';
import { BytesWriter, BytesReader } from 'loro-protocol';
import { buildWorker, configure, initialize, workerd } from '../../self-hosted/runtime.mjs';
const delay = ms => new Promise(r => setTimeout(r, ms));
async function until(fn) { for (let i=0;i<100;i++) { const v=await fn(); if(v) return v; await delay(30); } throw new Error('condition timed out'); }
async function port() { const s=createServer(); s.listen(0,'127.0.0.1'); await once(s,'listening'); const p=s.address().port; await new Promise(r=>s.close(r)); return p; }
function deviceFrame(header, payload) { const w=new BytesWriter(); w.pushVarString(JSON.stringify(header)); w.pushBytes(Buffer.from(payload)); return w.finalize(); }
function decodeDevice(b) { const r=new BytesReader(new Uint8Array(b)); const header=JSON.parse(r.readVarString()); return {header,payload:Buffer.from(r.readBytes(r.remaining)).toString()}; }
function chatFrame(type, header, payload=Buffer.alloc(0)) { const h=Buffer.from(JSON.stringify(header)); const out=Buffer.alloc(5+h.length+payload.length);out[0]=type;out.writeUInt32LE(h.length,1);h.copy(out,5);payload.copy(out,5+h.length);return out; }
function decodeChat(b) { const n=b.readUInt32LE(1);return {type:b[0],header:JSON.parse(b.subarray(5,5+n).toString()),payload:b.subarray(5+n)}; }

test('standalone workerd authenticates, relays, persists and rotates without changing space', {timeout:120000}, async t => {
  const dir=await mkdtemp(resolve(tmpdir(),'piton-edge-test-'));
  let runtimeDir=dir; let backupDir;
  const listen=await port(); let child; let logs=''; const sockets=[];
  const base=`http://127.0.0.1:${listen}`;
  const stop=async(signal='SIGTERM')=>{ if(child&&child.exitCode===null){const exiting=child;const exited=once(exiting,'exit');exiting.kill(signal);const timeout=setTimeout(()=>exiting.kill('SIGKILL'),2000);await exited;clearTimeout(timeout);} child=undefined; };
  t.after(async()=>{for(const ws of sockets)ws.terminate(); await stop(); await rm(dir,{recursive:true,force:true}); if(backupDir) await rm(backupDir,{recursive:true,force:true});});
  await initialize(dir); await buildWorker();
  const adminKey=(await readFile(resolve(dir,'admin-key'),'utf8')).trim();
  let key=(await readFile(resolve(dir,'link-key'),'utf8')).trim();
  const call=(path, options={})=> fetch(base+path,{signal:AbortSignal.timeout(10000),...options,headers:{Authorization:`Bearer ${key}`,...options.headers}});
  const start=async()=>{ const path=await configure(runtimeDir,listen);child=spawn(workerd,['serve',path],{stdio:['ignore','pipe','pipe']});child.stdout.on('data',b=>logs+=b);child.stderr.on('data',b=>{logs+=b;t.diagnostic(String(b));});await until(async()=>{try{return (await fetch(base+'/health')).ok;}catch{return false;}}); };
  const ws=async path=>{const socket=new WebSocket(base.replace('http:','ws:')+path,{headers:{Authorization:`Bearer ${key}`}});const frames=[];socket.on('message',(b,isBinary)=>frames.push({b,isBinary}));sockets.push(socket);await once(socket,'open');return {socket,frames};};
  await start();
  assert.equal((await fetch(base+'/link/identity')).status,401);
  assert.equal((await call('/link/identity',{headers:{Authorization:'Bearer invalid'}})).status,401);
  assert.equal((await call('/link/identity',{headers:{Authorization:'Bearer user@org'}})).status,401);
  assert.equal((await fetch(base+'/link/identity?token=invalid')).status,400);
  const deniedSocket=new WebSocket(base.replace('http:','ws:')+'/device/denied/ws?role=host',{headers:{Authorization:'Bearer invalid'}});
  const denied=await new Promise(resolve=>{deniedSocket.on('unexpected-response',(_,response)=>{resolve(response.statusCode);response.resume();deniedSocket.terminate();});deniedSocket.on('error',()=>{});});assert.equal(denied,401);
  const identity=await (await call('/link/identity')).json();
  assert.equal(identity.protocolVersion,1); assert.equal(identity.identity.orgId,identity.spaceId); assert.equal(identity.keyHashes,undefined);
  const org=identity.spaceId;
  assert.equal((await call('/registry/wrong/rows')).status,403);
  assert.equal((await call('/auth/login')).status,404); assert.equal((await call('/cloud/devices')).status,404);
  assert.equal((await fetch(base+'/admin/status')).status,401);
  const a=await ws(`/registry/${org}/ws?device=mac-a`);
  a.socket.send(JSON.stringify({t:'hello',cursor:null,device:'mac-a'}));
  await until(()=>a.frames.some(f=>JSON.parse(f.b).t==='state'));
  const op={kind:'devices',id:'mac-a',op:'upsert',hlc:`${Date.now()}-000001-mac-a`,set:{id:'mac-a',name:'Piton test device',platform:'macos'}};
  a.socket.send(JSON.stringify({t:'push',batch:'registration',ops:[op]}));
  await until(()=>a.frames.some(f=>JSON.parse(f.b).t==='ack'));
  const rows=await(await call(`/registry/${org}/rows`)).json();
  assert.ok(rows.rows.some(r=>r.id==='mac-a'));
  assert.equal((await call('/admin/status')).status,401);
  assert.equal((await call('/link/identity',{headers:{Authorization:`Bearer ${adminKey}`}})).status,401);
  assert.equal((await call('/admin/cleanup',{method:'POST'})).status,401);
  assert.deepEqual(await(await call('/admin/cleanup',{method:'POST',headers:{Authorization:`Bearer ${adminKey}`}})).json(),{removed:0,retentionDays:30,morePossible:false});
  const admin=await(await call('/admin/status',{headers:{Authorization:`Bearer ${adminKey}`}})).json();assert.equal(admin.devices.length,1);
  a.socket.close();await once(a.socket,'close');
  const b=await ws(`/registry/${org}/ws?device=mac-b`); b.socket.send(JSON.stringify({t:'hello',cursor:null,device:'mac-b'}));
  await until(()=>b.frames.some(f=>JSON.parse(f.b).t==='state'));
  const signalA=await ws(`/preview/${org}/ws?device=mac-a`);const signalB=await ws(`/preview/${org}/ws?device=mac-b`);
  signalA.socket.send(JSON.stringify({type:'signal',to:'mac-b',signal:{kind:'connect',session:'terminal-one'}}));
  await until(()=>signalB.frames.some(f=>JSON.parse(f.b).signal?.session==='terminal-one'));
  signalA.socket.send(JSON.stringify({type:'catalog',services:[{id:'website'}]}));const [closeCode]=await once(signalA.socket,'close');assert.equal(closeCode,1008);signalB.socket.terminate();
  const signing=generateKeyPairSync('ed25519');const publicKey=signing.publicKey.export({format:'jwk'}).x;
  const registrationProof=sign(null,Buffer.from('piton-plugin-key:v1:'+publicKey),signing.privateKey).toString('base64url');
  assert.equal((await call('/plugin-keys',{method:'POST',body:JSON.stringify({key:publicKey,deviceId:'mac-b',proof:'bad'})})).status,400);
  assert.equal((await call('/plugin-keys',{method:'POST',body:JSON.stringify({key:publicKey,deviceId:'mac-b',proof:registrationProof})})).status,201);
  assert.equal((await call('/plugin-keys',{method:'POST',body:JSON.stringify({key:publicKey,deviceId:'forged-device',proof:registrationProof})})).status,409);
  const lookup=await(await call('/plugin-keys/'+publicKey)).json();assert.equal(lookup.verified,false);assert.equal(lookup.username,null);
  assert.equal((await(await call('/plugin-keys?since=0')).json()).keys.length,1);
  const callerQuery=conn=>{const ts=Date.now();const proof=sign(null,Buffer.from(`zeron-device-link:v1:mac-a:${conn}:${ts}`),signing.privateKey).toString('base64url');return `&callerDevice=mac-b&callerKey=${publicKey}&callerTs=${ts}&callerProof=${proof}`;};
  const host=await ws('/device/mac-a/ws?role=host');
  const peer=await ws('/device/mac-a/ws?role=client&connId=peer-b'+callerQuery('peer-b'));
  peer.socket.send(deviceFrame({s:'c1',k:'rpc'},'control request'));
  const received=await until(()=>host.frames.map(f=>decodeDevice(f.b)).find(f=>f.payload==='control request'));
  assert.equal(received.header.from,'peer-b');assert.equal(received.header.fromDevice,'mac-b');
  const forged=await ws('/device/mac-a/ws?role=client&connId=forged'+callerQuery('different-conn'));forged.socket.send(deviceFrame({s:'c1',k:'rpc',fromDevice:'mac-b'},'forged request'));
  const forgedReceived=await until(()=>host.frames.map(f=>decodeDevice(f.b)).find(f=>f.payload==='forged request'));assert.equal(forgedReceived.header.fromDevice,undefined);forged.socket.terminate();
  host.socket.send(deviceFrame({s:'c1',k:'rpc',to:'peer-b'},'control reply'));
  await until(()=>peer.frames.map(f=>decodeDevice(f.b)).some(f=>f.payload==='control reply'));
  assert.equal((await(await call('/device/mac-a/status')).json()).hostConnected,true);
  await call('/device/mac-a/sidecar/metadata',{method:'POST',body:JSON.stringify({persisted:true})});
  const chat=await ws('/chat2/chat-one/ws?device=mac-a');
  chat.socket.send(chatFrame(1,{device:'mac-a',cursor:0}));
  await until(()=>chat.frames.some(f=>decodeChat(f.b).type===2));
  assert.equal((await call('/chat2/chat-one/checkpoint?seqCovered=0',{method:'POST',body:Buffer.from('checkpoint-zero')})).status,200);
  assert.equal((await call('/chat2/chat-one/rows?device=mac-a&batchId=batch-1',{method:'POST',body:Buffer.from('durable-row')})).status,200);
  assert.equal((await(await call('/chat2/chat-one/stats')).json()).headSeq,1);
  const payload=randomBytes(2_000_001); const sha=createHash('sha256').update(payload).digest('hex');
  const attachment='/blob/chat-one/attachments/upload-one';
  assert.equal((await call(attachment,{method:'PUT',headers:{'x-zeron-sha256':sha},body:payload})).status,200);
  assert.deepEqual(Buffer.from(await(await call(attachment)).arrayBuffer()),payload);
  assert.equal((await call(attachment,{method:'HEAD'})).headers.get('x-zeron-sha256'),sha);
  assert.equal((await call('/blob/chat-other/attachments/upload-one')).status,404);
  assert.equal((await fetch(base+attachment)).status,401);
  assert.equal((await call('/blob/chat-one/attachments/bad-sum',{method:'PUT',headers:{'x-zeron-sha256':'0'.repeat(64)},body:'invalid'})).status,503);
  const tool='/blob/chat-one/part-one';
  assert.equal((await call(tool,{method:'PUT',headers:{'x-zeron-blob-rev':'2'},body:'tool text'})).status,200);
  assert.equal((await call(tool,{method:'PUT',headers:{'x-zeron-blob-rev':'1'},body:'stale text'})).status,409);
  assert.equal(await(await call(tool)).text(),'tool text');
  for(const {socket} of [b,host,peer,chat]) socket.terminate();
  assert.equal((await call('/device/mac-a/nudge',{method:'POST',body:JSON.stringify({chatId:'queued-chat'})})).status,200);
  // Abrupt process death, then new workerd process over the same SQLite directory.
  await stop('SIGKILL'); await start();
  assert.deepEqual(await(await call('/link/identity')).json(),identity);
  const restored=await(await call(`/registry/${org}/rows`)).json();assert.ok(restored.rows.some(r=>r.id==='mac-a'));assert.equal(restored.seq,rows.seq);
  assert.equal((await(await call('/chat2/chat-one/stats')).json()).headSeq,1);
  const wire=Buffer.from(await(await call('/chat2/chat-one/rows?after=0')).arrayBuffer());assert.ok(wire.includes(Buffer.from('durable-row')));
  assert.equal((await(await call('/device/mac-a/sidecar/metadata')).json()).persisted,true);
  assert.equal((await(await call('/plugin-keys/'+publicKey)).json()).deviceId,'mac-b');
  assert.deepEqual(Buffer.from(await(await call(attachment)).arrayBuffer()),payload);
  assert.equal(await(await call(tool)).text(),'tool text');
  const range=await call('/chat2/chat-one/checkpoint',{headers:{Range:'bytes=2-'}});assert.equal(range.status,206);assert.equal(await range.text(),'eckpoint-zero');
  const reconnect=await ws('/device/mac-a/ws?role=host&nudgeAck=1'); await until(()=>reconnect.frames.some(f=>f.isBinary&&decodeDevice(f.b).header.s==='queued-chat'));reconnect.socket.send('ping');await until(()=>reconnect.frames.some(f=>f.b.toString()==='pong'));reconnect.socket.terminate();
  const ackHost=await ws('/device/mac-a/ws?role=host&nudgeAck=1');
  const queued=await until(()=>ackHost.frames.filter(f=>f.isBinary).map(f=>decodeDevice(f.b)).find(f=>f.header.s==='queued-chat'));
  ackHost.socket.send(deviceFrame({s:'queued-chat',k:'nudgeAck'},queued.payload));ackHost.socket.send('ping');await until(()=>ackHost.frames.some(f=>f.b.toString()==='pong'));ackHost.socket.terminate();
  await stop();
  const configPath=resolve(dir,'identity.json');const config=JSON.parse(await readFile(configPath,'utf8'));
  const oldKey=key;key=randomBytes(32).toString('base64url');config.keyHashes=[createHash('sha256').update(key).digest('hex')];
  await writeFile(configPath,JSON.stringify(config),{mode:0o600});await start();
  assert.equal((await call('/link/identity',{headers:{Authorization:`Bearer ${oldKey}`}})).status,401);
  assert.deepEqual(await(await call('/link/identity')).json(),identity);
  await stop();backupDir=await mkdtemp(resolve(tmpdir(),'piton-edge-restore-'));await cp(dir,backupDir,{recursive:true});runtimeDir=backupDir;await start();
  assert.deepEqual(await(await call('/link/identity')).json(),identity);assert.deepEqual(Buffer.from(await(await call(attachment)).arrayBuffer()),payload);
  await stop();
  const restoreIdentityPath=resolve(runtimeDir,'identity.json');const original=JSON.parse(await readFile(restoreIdentityPath,'utf8'));
  const otherSpace={...original,spaceId:'other-space',identity:{...original.identity,orgId:'other-space'}};
  await writeFile(restoreIdentityPath,JSON.stringify(otherSpace),{mode:0o600});await start();
  assert.equal((await call(attachment)).status,404);assert.equal((await call('/device/mac-a/sidecar/metadata')).status,404);assert.equal((await call('/plugin-keys/'+publicKey)).status,404);
  assert.equal((await(await call('/chat2/chat-one/stats')).json()).headSeq,0);
  assert.equal((await call(`/registry/${org}/rows`)).status,403);
  await stop();await writeFile(restoreIdentityPath,JSON.stringify(original),{mode:0o600});await start();
  assert.deepEqual(Buffer.from(await(await call(attachment)).arrayBuffer()),payload);
  assert.equal((await call(attachment,{method:'DELETE'})).status,200); assert.equal((await call(attachment)).status,404);
  await call('/blob/chat-one/attachments/expired-upload',{method:'PUT',body:'old transfer'});
  await call('/blob/chat-one/attachments/recent-upload',{method:'PUT',body:'recent transfer'});
  await stop();
  const { DatabaseSync }=await import('node:sqlite');
  for(const namespace of (await readdir(resolve(runtimeDir,'sqlite'))).filter(n=>n.endsWith('-BlobRoom-v1'))) {
    for(const file of (await readdir(resolve(runtimeDir,'sqlite',namespace))).filter(n=>n.endsWith('.sqlite'))) {
      const db=new DatabaseSync(resolve(runtimeDir,'sqlite',namespace,file));
      if(db.prepare("SELECT name FROM sqlite_master WHERE name = 'objects'").get()) db.prepare("UPDATE objects SET metadata=json_set(metadata,'$.uploaded','2000-01-01T00:00:00.000Z') WHERE key LIKE '%/expired-upload'").run();db.close();
    }
  }
  await start();
  assert.equal((await(await call('/admin/cleanup',{method:'POST',headers:{Authorization:`Bearer ${adminKey}`}})).json()).removed,1);
  assert.equal((await call('/blob/chat-one/attachments/expired-upload')).status,404);
  assert.equal(await(await call('/blob/chat-one/attachments/recent-upload')).text(),'recent transfer');
  assert.equal(await(await call(tool)).text(),'tool text');
  assert.equal((await call('/plugin-keys/'+publicKey,{method:'DELETE'})).status,200);
  assert.equal((await(await call('/plugin-keys/'+publicKey)).json()).revoked,true);
  assert.equal((await call('/plugin-keys',{method:'POST',body:JSON.stringify({key:publicKey,deviceId:'mac-b',proof:registrationProof})})).status,409);
  const revokedHost=await ws('/device/mac-a/ws?role=host');const revokedPeer=await ws('/device/mac-a/ws?role=client&connId=revoked'+callerQuery('revoked'));revokedPeer.socket.send(deviceFrame({s:'c1',k:'rpc'},'revoked request'));
  const revokedReceived=await until(()=>revokedHost.frames.map(f=>decodeDevice(f.b)).find(f=>f.payload==='revoked request'));assert.equal(revokedReceived.header.fromDevice,undefined);revokedPeer.socket.terminate();revokedHost.socket.terminate();
  let limitedStatus;
  for(let i=0;i<125;i++) limitedStatus=(await call('/link/identity',{headers:{Authorization:'Bearer invalid'}})).status;
  assert.equal(limitedStatus,429);assert.equal((await call('/link/identity')).status,200);
  assert.ok((await readdir(resolve(dir,'sqlite'))).length>=5);
  assert.ok(!logs.includes(key)&&!logs.includes(oldKey),'secrets never appear in server logs');
});

// A close event alone is insufficient: ws also emits it with 1006 after a timeout.
async function closeCleanly(socket, code, reason = '') {
  const closed = once(socket, 'close');
  const timeout = setTimeout(() => socket.terminate(), 1500);
  try {
    socket.close(code, reason);
    const [actualCode, actualReason] = await closed;
    assert.equal(actualCode, code ?? 1005, 'server must acknowledge the close frame promptly');
    assert.equal(actualReason.toString(), reason);
  } finally {
    clearTimeout(timeout);
  }
}

test('standalone admin hides deleted devices while registry retains sync tombstones', { timeout: 30000 }, async t => {
  const dir = await mkdtemp(resolve(tmpdir(), 'piton-admin-delete-'));
  const base = `http://127.0.0.1:${await port()}`;
  let child;
  t.after(async () => {
    if (child && child.exitCode === null) {
      const exited = once(child, 'exit');
      child.kill();
      const timeout = setTimeout(() => child.kill('SIGKILL'), 2000);
      await exited;
      clearTimeout(timeout);
    }
    await rm(dir, { recursive: true, force: true });
  });
  await initialize(dir);
  await buildWorker();
  const key = (await readFile(resolve(dir, 'link-key'), 'utf8')).trim();
  const adminKey = (await readFile(resolve(dir, 'admin-key'), 'utf8')).trim();
  const config = await configure(dir, Number(new URL(base).port));
  child = spawn(workerd, ['serve', config], { stdio: ['ignore', 'ignore', 'pipe'] });
  child.stderr.on('data', data => t.diagnostic(String(data)));
  await until(async () => { try { return (await fetch(base + '/health')).ok; } catch { return false; } });
  const call = async (path, options = {}, bearer = key) => {
    const response = await fetch(base + path, {
      signal: AbortSignal.timeout(4000), ...options,
      headers: { Authorization: `Bearer ${bearer}`, 'content-type': 'application/json' },
    });
    assert.equal(response.status, 200);
    return response.json();
  };
  const { spaceId } = await call('/link/identity');
  const push = (batch, ops) => call(`/registry/${spaceId}/push?device=admin-test`, {
    method: 'POST', body: JSON.stringify({ batch, ops }),
  });
  const admin = () => call('/admin/status', {}, adminKey);
  const stamp = Date.now();
  const created = await push('create-devices', ['removed-device', 'kept-device'].map(id => ({
    kind: 'devices', id, op: 'upsert', hlc: `${stamp}-000001-admin-test`,
    set: { id, name: id, platform: 'macos' },
  })));
  assert.equal(created.applied, 2);
  assert.deepEqual((await admin()).devices.map(row => row.id).sort(), ['kept-device', 'removed-device']);
  const deleted = await push('delete-device', [{
    kind: 'devices', id: 'removed-device', op: 'delete', hlc: `${stamp}-000002-admin-test`,
  }]);
  assert.equal(deleted.applied, 1);
  const registry = await call(`/registry/${spaceId}/rows`);
  const tombstone = registry.rows.find(row => row.kind === 'devices' && row.id === 'removed-device');
  assert.equal(tombstone?.deleted, true, 'sync clients still receive the deletion');
  assert.ok(tombstone.seq > created.seq);
  assert.equal(registry.rows.find(row => row.id === 'kept-device')?.deleted, false);
  const visible = (await admin()).devices;
  assert.deepEqual(visible.map(row => row.id), ['kept-device']);
  assert.equal(visible[0].connection.hostConnected, false, 'an undeleted offline device stays visible');
});

test('standalone workerd acknowledges peer WebSocket closes and retains disconnect cleanup', { timeout: 60000 }, async t => {
  const dir = await mkdtemp(resolve(tmpdir(), 'piton-ws-close-'));
  const listener = createServer().listen(0, '127.0.0.1');
  await once(listener, 'listening');
  const port = listener.address().port;
  await new Promise(resolve => listener.close(resolve));
  const base = `http://127.0.0.1:${port}`;
  const sockets = [];
  let child;
  t.after(async () => {
    for (const socket of sockets) socket.terminate();
    if (child && child.exitCode === null) {
      const exited = once(child, 'exit');
      child.kill();
      const timeout = setTimeout(() => child.kill('SIGKILL'), 2000);
      await exited;
      clearTimeout(timeout);
    }
    await rm(dir, { recursive: true, force: true });
  });
  await initialize(dir);
  await buildWorker();
  const config = await configure(dir, port);
  const key = (await readFile(resolve(dir, 'link-key'), 'utf8')).trim();
  const headers = { Authorization: `Bearer ${key}` };
  child = spawn(workerd, ['serve', config], { stdio: ['ignore', 'ignore', 'pipe'] });
  child.stderr.on('data', data => t.diagnostic(String(data)));
  await until(async () => { try { return (await fetch(base + '/health')).ok; } catch { return false; } });
  const identity = await (await fetch(base + '/link/identity', { headers })).json();
  const open = async path => {
    const socket = new WebSocket(base.replace('http:', 'ws:') + path, { headers });
    const frames = [];
    socket.on('message', data => frames.push(data));
    socket.on('error', () => {});
    sockets.push(socket);
    await once(socket, 'open', { signal: AbortSignal.timeout(4000) });
    return { socket, frames };
  };

  for (const [name, path] of [
    ['registry', `/registry/${identity.spaceId}/ws?device=close-registry`],
    ['chat', '/chat2/close-chat/ws?device=close-chat'],
    ['device', '/device/close-device/ws?role=host'],
    ['peer', `/preview/${identity.spaceId}/ws?device=close-peer`],
  ]) {
    await t.test(`${name} echoes normal and application closes, and accepts an empty close`, async () => {
      for (const code of [1000, 3001, undefined]) {
        const { socket } = await open(path);
        await closeCleanly(socket, code, code === undefined ? '' : 'done-测试');
      }
    });
  }

  await t.test('device host disconnect still notifies clients and clears presence', async () => {
    const host = await open('/device/cleanup-device/ws?role=host');
    let client = await open('/device/cleanup-device/ws?role=client&connId=cleanup-client');
    const hasRelayError = (frames, error) => frames.some(data => {
      const reader = new BytesReader(new Uint8Array(data));
      reader.readVarString();
      return Buffer.from(reader.readBytes(reader.remaining)).toString().includes(error);
    });
    await closeCleanly(client.socket, 1000);
    await until(() => hasRelayError(host.frames, 'client_closed'));
    assert.equal((await (await fetch(base + '/device/cleanup-device/status', { headers })).json()).hostConnected, true);
    client = await open('/device/cleanup-device/ws?role=client&connId=cleanup-client');
    await closeCleanly(host.socket, 1000);
    await until(() => hasRelayError(client.frames, 'host_closed'));
    const status = await (await fetch(base + '/device/cleanup-device/status', { headers })).json();
    assert.equal(status.hostConnected, false);
    await closeCleanly(client.socket, 1000);
  });

  await t.test('peer disconnect still broadcasts gone', async () => {
    const observer = await open(`/preview/${identity.spaceId}/ws?device=cleanup-observer`);
    const peer = await open(`/preview/${identity.spaceId}/ws?device=cleanup-peer`);
    await closeCleanly(peer.socket, 1000);
    await until(() => observer.frames.some(data => {
      const frame = JSON.parse(data);
      return frame.type === 'gone' && frame.device === 'cleanup-peer';
    }));
    await closeCleanly(observer.socket, 1000);
  });
});
