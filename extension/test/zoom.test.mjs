import assert from 'node:assert/strict';
import test from 'node:test';
import {
  MAX_ZOOM,
  MIN_ZOOM,
  clampZoom,
  fitScale,
  formatZoom,
  nextZoom,
  zoomDimensions
} from '../v1/data/client/zoom.js';

test('zoom clamps and steps through standard levels', () => {
  assert.equal(clampZoom(0.1), MIN_ZOOM);
  assert.equal(clampZoom(10), MAX_ZOOM);
  assert.equal(clampZoom('invalid'), 1);
  assert.equal(nextZoom(1, 1), 1.25);
  assert.equal(nextZoom(1.25, -1), 1);
  assert.equal(nextZoom(MAX_ZOOM, 1), MAX_ZOOM);
  assert.equal(nextZoom(MIN_ZOOM, -1), MIN_ZOOM);
});

test('fit scale preserves aspect ratio within the viewer', () => {
  assert.equal(fitScale(800, 600, 1600, 1200), 0.5);
  assert.equal(fitScale(800, 600, 1000, 1000), 0.6);
  assert.equal(fitScale(0, 600, 1000, 1000), 1);
});

test('zoom dimensions apply zoom relative to fit', () => {
  const dimensions = zoomDimensions({
    containerWidth: 800,
    containerHeight: 600,
    canvasWidth: 1600,
    canvasHeight: 1200,
    zoom: 2
  });
  assert.deepEqual(dimensions, { width: 1600, height: 1200 });
  assert.equal(formatZoom(1.25), '125%');
});
