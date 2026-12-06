import { mkdtemp, mkdir, cp, writeFile, rm, readFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import { buildWorker, edgeRoot } from './runtime.mjs';
const staging = await mkdtemp(resolve(tmpdir(), 'piton-package-'));
try {
  await buildWorker();
  const root = resolve(staging, 'piton-edge');
  await mkdir(resolve(root, 'dist/piton'), { recursive: true });
  await cp(resolve(edgeRoot, 'dist/piton/index.js'), resolve(root, 'dist/piton/index.js'));
  await mkdir(resolve(root, 'self-hosted'));
  for (const name of ['runtime.mjs', 'serve.mjs', 'rotate-key.mjs', 'piton.service', 'Caddyfile.example', 'journald-piton.conf']) await cp(resolve(edgeRoot, 'self-hosted', name), resolve(root, 'self-hosted', name));
  await cp(resolve(edgeRoot, '../docs/piton/EDGE.md'), resolve(root, 'README.md'));
  const devPackage = JSON.parse(await readFile(resolve(edgeRoot, 'package.json'), 'utf8'));
  await writeFile(resolve(root, 'package.json'), JSON.stringify({ name: 'piton-edge-runtime', version: '0.1.0', private: true, type: 'module', engines: { node: '>=20.20.2' },
    scripts: { start: 'node self-hosted/serve.mjs --skip-build', init: 'node self-hosted/serve.mjs --init', 'rotate-key': 'node self-hosted/rotate-key.mjs' },
    dependencies: { workerd: devPackage.devDependencies.workerd } }, null, 2));
  const lock = spawnSync('npm', ['install', '--package-lock-only', '--ignore-scripts', '--no-audit', '--no-fund'], { cwd: root, stdio: 'inherit' });
  if (lock.status !== 0) throw new Error('Runtime lockfile generation failed');
  const output = resolve(edgeRoot, 'dist/piton-edge-runtime.tar.gz');
  const archive = spawnSync('tar', ['--no-xattrs', '-czf', output, '-C', staging, 'piton-edge'], { stdio: 'inherit', env: { ...process.env, COPYFILE_DISABLE: '1' } });
  if (archive.status !== 0) throw new Error('Runtime archive creation failed');
  console.log(`Runtime package: ${output}`);
} finally { await rm(staging, { recursive: true, force: true }); }
