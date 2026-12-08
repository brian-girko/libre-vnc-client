import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

const html = readFileSync(new URL('../v1/data/client/index.html', import.meta.url), 'utf8');
const app = readFileSync(new URL('../v1/data/client/app.js', import.meta.url), 'utf8');
const styles = readFileSync(new URL('../v1/data/client/styles.css', import.meta.url), 'utf8');

test('auto-fullscreen toggle and fullscreen control overlay are present', () => {
  assert.match(html, /id="auto-fullscreen"[^>]*aria-pressed="false"/);
  assert.match(html, /id="fullscreen-overlay"[^>]*aria-hidden="true"[^>]*inert/);
  for (const id of [
    'minibar-handle',
    'paste-overlay',
    'copy-overlay',
    'ctrl-alt-del-overlay',
    'full-refresh-overlay',
    'display-mode-overlay',
    'disconnect-overlay',
    'exit-fullscreen'
  ]) {
    assert.ok(html.includes(`id="${id}"`), `missing overlay control: ${id}`);
  }
});

test('auto-fullscreen uses the viewer and is requested from the connect gesture', () => {
  assert.ok(app.includes('viewer.requestFullscreen()'));
  assert.ok(app.includes('if (autoFullscreenEnabled) {\n    void enterFullscreen();\n  }'));
  assert.ok(app.includes('document.fullscreenElement !== viewer'));
});

test('minibar uses a tiny deliberate reveal handle without a proximity hit area', () => {
  assert.match(html, /id="minibar-handle"[^>]*aria-expanded="false"[^>]*aria-controls="fullscreen-overlay"/);
  assert.match(styles, /\.minibar-handle\s*\{[^}]*top:\s*-6px;[^}]*width:\s*72px;[^}]*height:\s*12px;/s);
  const overlayRule = styles.match(/\.fullscreen-overlay\s*\{([^}]*)\}/s)?.[1] ?? '';
  assert.match(overlayRule, /visibility:\s*hidden;/);
  assert.match(overlayRule, /pointer-events:\s*none;/);
  assert.doesNotMatch(app, /OVERLAY_PROXIMITY_RADIUS|updateOverlayProximity/);
  assert.ok(app.includes("minibarHandle.addEventListener('pointerenter'"));
  assert.ok(app.includes("minibarHandle.addEventListener('click'"));
  assert.ok(app.includes('setOverlayVisible(false);\n  canvas.focus();'));
  const overlayStart = html.indexOf('id="fullscreen-overlay"');
  const overlayEnd = html.indexOf('id="exit-fullscreen"');
  const overlay = html.slice(overlayStart, overlayEnd);
  assert.ok(overlay.indexOf('id="clipboard-sync-overlay"') < overlay.indexOf('for="display-mode-overlay"'));
  assert.ok(overlay.indexOf('for="display-mode-overlay"') < overlay.indexOf('id="full-refresh-overlay"'));
  assert.ok(overlay.includes('Clipboard sync: Off'));
  assert.ok(app.includes('`Clipboard sync: ${clipboardSyncEnabled'));
});
