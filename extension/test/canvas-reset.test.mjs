import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

const app = readFileSync(new URL('../v1/data/client/app.js', import.meta.url), 'utf8');
const html = readFileSync(new URL('../v1/data/client/index.html', import.meta.url), 'utf8');

test('canvas returns to its original 800 by 600 backing size', () => {
  assert.match(html, /id="vnc-canvas" width="800" height="600"/);
  assert.ok(app.includes('const DEFAULT_CANVAS_WIDTH = 800'));
  assert.ok(app.includes('const DEFAULT_CANVAS_HEIGHT = 600'));
  assert.ok(app.includes('canvas.width = DEFAULT_CANVAS_WIDTH'));
  assert.ok(app.includes('canvas.height = DEFAULT_CANVAS_HEIGHT'));
});

test('disconnect clears pixels, scroll position, zoom, and cursor', () => {
  assert.ok(app.includes('context.clearRect(0, 0, DEFAULT_CANVAS_WIDTH, DEFAULT_CANVAS_HEIGHT)'));
  assert.ok(app.includes('viewer.scrollLeft = 0'));
  assert.ok(app.includes('viewer.scrollTop = 0'));
  assert.ok(app.includes("canvas.style.setProperty('cursor', 'default')"));
  assert.ok(app.includes("function resetSessionUi() {\n  currentState = 'disconnected';\n  displayModeSwitching = false;\n  activeDisplayMode = DEFAULT_DISPLAY_MODE;\n  displayCapabilities = createDefaultDisplayCapabilities();\n  preSpotlightQuality = null;\n  resetCanvas();\n  zoom = 1;"));
  assert.ok(app.includes('await exitViewerFullscreen();\n    resetSessionUi();'));
});
