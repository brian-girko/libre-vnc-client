import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

const html = readFileSync(new URL('../v1/data/client/index.html', import.meta.url), 'utf8');
const app = readFileSync(new URL('../v1/data/client/app.js', import.meta.url), 'utf8');
const styles = readFileSync(new URL('../v1/data/client/styles.css', import.meta.url), 'utf8');

test('toolbar keeps session actions left, zoom centered, and view controls right', () => {
  const leftStart = html.indexOf('class="toolbar-left"');
  const zoomStart = html.indexOf('class="toolbar-zoom"');
  const endStart = html.indexOf('class="toolbar-end"');
  assert.ok(leftStart >= 0 && zoomStart > leftStart && endStart > zoomStart);
  const left = html.slice(leftStart, zoomStart);
  const zoom = html.slice(zoomStart, endStart);
  const end = html.slice(endStart, html.indexOf('<p id="security-note"'));
  for (const id of ['clipboard-sync', 'auto-fullscreen', 'full-refresh', 'ctrl-alt-del', 'paste', 'copy']) {
    assert.ok(left.includes(`id="${id}"`), `missing left control: ${id}`);
  }
  assert.ok(zoom.includes('id="zoom-out"'));
  for (const id of ['display-mode', 'fullscreen', 'connection-toggle']) {
    assert.ok(end.includes(`id="${id}"`), `missing right control: ${id}`);
  }
  assert.doesNotMatch(end, /id="(?:color-mode|quality)"/);
  assert.doesNotMatch(left, /id="(?:color-mode|quality|fullscreen)"/);
  assert.match(styles, /grid-template-columns:\s*minmax\(0, 1fr\) auto minmax\(0, 1fr\)/);
  assert.match(styles, /\.toolbar-left\s*\{[^}]*justify-content:\s*flex-start;/s);
  assert.match(styles, /\.toolbar-zoom\s*\{[^}]*justify-content:\s*center;/s);
  assert.match(styles, /\.toolbar-end\s*\{[^}]*justify-content:\s*flex-end;/s);
});

test('session action groups stay top-aligned when controls wrap', () => {
  assert.match(styles, /\.session-actions\s*\{[^}]*align-items:\s*start;/s);
});

test('toolbar uses compact labels without losing full text or state', () => {
  const leftStart = html.indexOf('class="toolbar-left"');
  const zoomStart = html.indexOf('class="toolbar-zoom"');
  const left = html.slice(leftStart, zoomStart);
  assert.ok(left.includes('<span class="label-optional">Auto-</span><span class="label-optional">sync </span>clipboard:'));
  assert.ok(left.includes('<span class="button-state">Off</span>'));
  assert.match(styles, /\.toolbar-left\s*\{[^}]*container:\s*session-actions\s*\/\s*inline-size;/s);

  const compact = styles.match(/@container session-actions\s*\(inline-size < 60rem\)\s*\{([\s\S]*?)\n\}/)?.[1];
  assert.ok(compact);
  assert.match(compact, /\.toolbar-left \.label-optional\s*\{[^}]*clip-path:\s*inset\(50%\);/s);
  assert.doesNotMatch(compact, /\.label-optional\s*\{[^}]*display:\s*none;/s);
  assert.match(compact, /\.toolbar-left > button\s*\{[^}]*padding-inline:\s*0\.5rem;/s);

  assert.ok(app.includes("clipboardSyncState.textContent = clipboardSyncEnabled ? 'On' : 'Off';"));
  assert.ok(app.includes("autoFullscreenState.textContent = autoFullscreenEnabled ? 'On' : 'Off';"));
  assert.doesNotMatch(app, /clipboardSyncButton\.textContent/);
  assert.doesNotMatch(app, /autoFullscreenButton\.textContent/);
});

test('the connection button toggles between connecting and disconnecting', () => {
  assert.ok(app.includes('form.requestSubmit()'));
  assert.ok(app.includes("connectionToggle.textContent = currentState === 'connecting'"));
  assert.ok(app.includes("? 'Disconnect'"));
  assert.ok(app.includes("connectionToggle.addEventListener('click'"));
});
