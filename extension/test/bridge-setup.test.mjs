import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

const html = readFileSync(new URL('../v1/data/client/index.html', import.meta.url), 'utf8');
const app = readFileSync(new URL('../v1/data/client/app.js', import.meta.url), 'utf8');

test('bridge setup dialog offers the local and remote methods', () => {
  assert.ok(html.includes('id="bridge-setup-dialog"'));
  for (const id of [
    'bridge-tab-native',
    'bridge-tab-remote',
    'bridge-panel-native',
    'bridge-panel-remote',
    'native-continue',
    'remote-bridge-url',
    'remote-continue'
  ]) {
    assert.ok(html.includes(`id="${id}"`), `missing bridge setup control: ${id}`);
  }
  assert.ok(html.includes('https://github.com/andy-portmen/native-client/releases'));
});

test('the bridge setup dialog cannot be dismissed while locked', () => {
  assert.match(
    app,
    /bridgeSetupDialog\.addEventListener\('cancel',\s*\(event\)\s*=>\s*\{[^}]*bridgeSetupLocked[^}]*event\.preventDefault\(\)/s
  );
  assert.match(app, /bridgeCloseButton\.hidden\s*=\s*locked/);
});

test('remote bridges request the origin permission before use', () => {
  assert.match(app, /chrome\.permissions\.request\(\{origins:\s*\[parsed\.pattern\]\}\)/);
  assert.match(app, /chrome\.permissions\.contains\(\{origins:\s*\[parsed\.pattern\]\}\)/);
  assert.match(app, /await acquireBridge\(/);
});
