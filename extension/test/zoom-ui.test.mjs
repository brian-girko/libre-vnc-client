import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

const html = readFileSync(new URL('../v1/data/client/index.html', import.meta.url), 'utf8');
const app = readFileSync(new URL('../v1/data/client/app.js', import.meta.url), 'utf8');

test('zoom controls exist in the toolbar and fullscreen overlay', () => {
  for (const id of [
    'canvas-stage',
    'zoom-out',
    'zoom-level',
    'zoom-in',
    'zoom-fit',
    'zoom-out-overlay',
    'zoom-level-overlay',
    'zoom-in-overlay',
    'zoom-fit-overlay'
  ]) {
    assert.ok(html.includes(`id="${id}"`), `missing zoom control: ${id}`);
  }
});

test('zoom is applied to the stage and uses actual canvas bounds', () => {
  assert.ok(app.includes('zoomDimensions('));
  assert.ok(app.includes('stage.style.width'));
  assert.ok(app.includes('stage.style.height'));
  assert.ok(app.includes('new ResizeObserver'));
  // The bounds are cached per layout epoch: pointer events must not force a
  // layout pass each time, and every layout-changing path invalidates it.
  assert.ok(app.includes('canvasBoundsCache = canvas.getBoundingClientRect()'));
  assert.ok(app.includes('function invalidateCanvasBounds()'));
  assert.ok(app.includes("viewer.addEventListener('scroll', invalidateCanvasBounds"));
});
