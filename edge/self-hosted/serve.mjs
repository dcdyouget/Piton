import { spawn } from 'node:child_process';
import { resolve } from 'node:path';
import { buildWorker, configure, edgeRoot, initialize, workerd } from './runtime.mjs';
const args = process.argv.slice(2);
const option = (name, fallback) => { const at = args.indexOf(name); return at < 0 ? fallback : args[at + 1]; };
const stateDir = resolve(option('--state-dir', resolve(edgeRoot, '.piton-server')));
try {
  if (args.includes('--init')) {
    await initialize(stateDir);
    console.log(`Piton identity initialized in ${stateDir}. The private link-key and admin-key files contain separate join and management keys; it is never printed.`);
    process.exit(0);
  }
  if (!args.includes("--skip-build")) await buildWorker();
  const configPath = await configure(stateDir, Number(option('--port', '28740')));
  const child = spawn(workerd, ['serve', configPath], { stdio: 'inherit' });
  for (const signal of ['SIGINT', 'SIGTERM']) process.on(signal, () => child.kill(signal));
  child.on('exit', code => process.exit(code ?? 1));
  child.on('error', () => { console.error('Unable to start workerd'); process.exit(1); });
} catch (error) {
  console.error(error.code === 'EEXIST' ? 'Piton identity already exists; initialization refused.' : error.code === 'ENOENT' ? 'Initialize a new state directory with --init first.' : error.message);
  process.exit(1);
}
