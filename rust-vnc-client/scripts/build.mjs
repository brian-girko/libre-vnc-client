import { cp, mkdir, readFile, rm, stat } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const extensionRoot = path.resolve(root, '..', 'extension', 'v1');
const extensionPkg = path.join(extensionRoot, 'pkg');

async function requireFile(file) {
  const info = await stat(file);
  if (!info.isFile()) {
    throw new Error(`Required build output is missing: ${file}`);
  }
}

await rm(extensionPkg, { recursive: true, force: true });
await mkdir(extensionPkg, { recursive: true });
await cp(path.join(root, 'pkg'), extensionPkg, { recursive: true });

await requireFile(path.join(extensionPkg, 'rust_vnc_client.js'));
await requireFile(path.join(extensionPkg, 'rust_vnc_client_bg.wasm'));
await requireFile(path.join(extensionRoot, 'manifest.json'));
await requireFile(path.join(extensionRoot, 'service-worker.js'));
await requireFile(path.join(extensionRoot, 'data', 'client', 'index.html'));
await requireFile(path.join(extensionRoot, 'data', 'client', 'app.js'));
await requireFile(path.join(extensionRoot, 'data', 'client', 'crypto.js'));
await requireFile(path.join(extensionRoot, 'data', 'client', 'profiles.js'));
await requireFile(path.join(extensionRoot, 'data', 'client', 'view-mode.js'));
await requireFile(path.join(extensionRoot, 'data', 'client', 'zoom.js'));
await requireFile(path.join(extensionRoot, 'data', 'options', 'options.html'));
await requireFile(path.join(extensionRoot, 'data', 'options', 'options.js'));
await requireFile(path.join(extensionRoot, 'core', 'ws-to-tls', 'ws-to-tls.js'));
await requireFile(path.join(extensionRoot, 'core', 'native', 'ws-bridge-client.mjs'));

const manifest = JSON.parse(await readFile(path.join(extensionRoot, 'manifest.json'), 'utf8'));
if (manifest.manifest_version !== 3) {
  throw new Error('The extension manifest must use Manifest V3.');
}

console.log(`WASM package copied to ${extensionPkg}`);
console.log(`Load ${extensionRoot} with Chrome Developer mode enabled.`);
