import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { runInNewContext } from 'node:vm';
import {
  DEFAULT_DISPLAY_MODE,
  applyDisplayCapabilities,
  createDefaultDisplayCapabilities,
  displayModeLabel,
  isDisplayModeDisabled,
  normalizeDisplayCapabilities,
  normalizeDisplayMode,
  syncDisplayModeSelects
} from '../v1/data/client/view-mode.js';

const html = readFileSync(new URL('../v1/data/client/index.html', import.meta.url), 'utf8');
const app = readFileSync(new URL('../v1/data/client/app.js', import.meta.url), 'utf8');
const callbacks = readFileSync(new URL('../v1/data/client/callbacks.js', import.meta.url), 'utf8');
const styles = readFileSync(new URL('../v1/data/client/styles.css', import.meta.url), 'utf8');
const displayModes = [
  ['color-auto', 'Color — Auto'],
  ['color-very-low', 'Color — Very Low'],
  ['color-low', 'Color — Low'],
  ['color-medium', 'Color — Medium'],
  ['color-high', 'Color — High'],
  ['color-lossless', 'Color — Lossless'],
  ['grayscale-lossless', 'Grayscale — Lossless']
];
const lossyModes = ['color-auto', 'color-very-low', 'color-low', 'color-medium', 'color-high'];

function createSelect(value) {
  return {
    value,
    options: displayModes.map(([mode]) => ({ value: mode, disabled: false }))
  };
}

for (const id of ['display-mode', 'display-mode-overlay']) {
  test(`${id} exposes the combined Display choices with accessible labeling`, () => {
    const select = html.match(new RegExp(`<select id="${id}"[^>]*>([\\s\\S]*?)<\\/select>`))?.[1];
    assert.ok(select, `missing ${id}`);
    const options = Array.from(select.matchAll(/<option value="([^"]+)"( selected)?>([^<]+)<\/option>/g));
    assert.deepEqual(options.map(option => [option[1], option[3]]), displayModes);
    assert.deepEqual(options.filter(option => option[2]).map(option => option[1]), [DEFAULT_DISPLAY_MODE]);
    assert.match(html, new RegExp(`<label class="display-control" for="${id}">Display`));
    assert.match(html, new RegExp(`<select id="${id}" name="displayMode" title="Switch display mode live">`));
  });
}

test('separate Mode and Quality selectors are removed', () => {
  assert.doesNotMatch(html, /id="(?:color-mode(?:-overlay)?|quality(?:-overlay)?)"/);
  assert.match(styles, /\.display-control\s*\{[^}]*display:\s*flex;/s);
  assert.match(styles, /\.display-control select\s*\{[^}]*min-width:\s*11rem;/s);
  assert.match(styles, /select:focus-visible/);
});

test('display mode is persisted as the single shared setting', () => {
  assert.ok(app.includes('displayMode: displayModeSelect.value,'));
  assert.ok(app.includes('syncDisplayModeSelects(displayModeSelect, displayModeOverlay, normalized.displayMode);'));
  assert.ok(app.includes("displayModeSelect.addEventListener('change', changeDisplayMode);"));
  assert.ok(app.includes("displayModeOverlay.addEventListener('change', changeDisplayMode);"));
});

test('the combined display string is passed into the WASM connection', () => {
  assert.ok(app.includes('const display = displayModeSelect.value;'));
  assert.match(app, /allowSelfSigned,\s*display,\s*ard,/);
  assert.doesNotMatch(app, /\bsetQuality\b/);
});

test('display controls stay enabled while connected but lock during transitions', () => {
  assert.ok(app.includes('displayModeSelect.disabled = displayDisabled;'));
  assert.ok(app.includes('displayModeOverlay.disabled = displayDisabled;'));
  const connected = { busy: false, state: 'connected', switching: false };
  assert.equal(isDisplayModeDisabled(connected), false);
  assert.equal(isDisplayModeDisabled({ ...connected, busy: true }), true);
  assert.equal(isDisplayModeDisabled({ ...connected, state: 'connecting' }), true);
  assert.equal(isDisplayModeDisabled({ ...connected, switching: true }), true);
});

test('connected changes call setDisplayMode with the combined value', () => {
  assert.ok(app.includes('setDisplayMode(mode);'));
  assert.ok(app.includes("window.addEventListener('vnc-display-mode'"));
  assert.ok(app.includes('activeDisplayMode = normalizeDisplayMode(event.detail);'));
  assert.ok(app.includes('syncDisplayModeSelects(displayModeSelect, displayModeOverlay, activeDisplayMode);'));
  assert.ok(app.includes('displayModeSwitching = false;'));
  assert.ok(app.includes('setStatus(`${displayModeLabel(activeDisplayMode)} mode active.`);'));
  assert.ok(app.includes('setStatus(`Switching to ${displayModeLabel(mode)}…`);'));
});

test('display mode helpers normalize and synchronize both selectors', () => {
  const primary = createSelect('color-low');
  const secondary = createSelect('color-medium');
  assert.equal(syncDisplayModeSelects(primary, secondary, 'grayscale-lossless'), 'grayscale-lossless');
  assert.equal(primary.value, 'grayscale-lossless');
  assert.equal(secondary.value, 'grayscale-lossless');
  assert.equal(syncDisplayModeSelects(primary, secondary, 'invalid'), DEFAULT_DISPLAY_MODE);
  assert.equal(primary.value, DEFAULT_DISPLAY_MODE);
  assert.equal(secondary.value, DEFAULT_DISPLAY_MODE);
  assert.equal(normalizeDisplayMode('color-lossless'), 'color-lossless');
  assert.equal(displayModeLabel('grayscale-lossless'), 'Grayscale — Lossless');
});

test('capabilities remain unrestricted until the server is ready', () => {
  const primary = createSelect('color-high');
  const secondary = createSelect('grayscale-lossless');
  const result = applyDisplayCapabilities(primary, secondary, {
    grayscale: false,
    tight: false,
    jpeg: false,
    ready: false
  });
  assert.equal(result.changed, false);
  assert.equal(primary.value, 'color-high');
  assert.equal(secondary.value, 'color-high');
  assert.ok(primary.options.every(option => !option.disabled));
  assert.ok(secondary.options.every(option => !option.disabled));
});

test('ready capabilities disable unsupported modes and fall back to Color Lossless', () => {
  const primary = createSelect('color-high');
  const secondary = createSelect('color-medium');
  const result = applyDisplayCapabilities(primary, secondary, {
    grayscale: false,
    tight: false,
    jpeg: true,
    ready: true
  });
  assert.equal(result.changed, true);
  assert.equal(result.mode, 'color-lossless');
  assert.equal(primary.value, 'color-lossless');
  assert.equal(secondary.value, 'color-lossless');
  assert.deepEqual(result.capabilities, { grayscale: false, tight: false, jpeg: true, ready: true });
  for (const select of [primary, secondary]) {
    const disabled = select.options.filter(option => option.disabled).map(option => option.value);
    assert.deepEqual(disabled, lossyModes);
    assert.equal(select.options.find(option => option.value === 'color-lossless').disabled, false);
  }
});

test('Tight capability gates quality levels while Grayscale stays available', () => {
  const grayscaleSelected = createSelect('grayscale-lossless');
  const tightResult = applyDisplayCapabilities(grayscaleSelected, createSelect('color-low'), {
    grayscale: false,
    tight: true,
    jpeg: true,
    ready: true
  });
  assert.equal(tightResult.changed, false);
  assert.equal(grayscaleSelected.value, 'grayscale-lossless');
  assert.ok(grayscaleSelected.options.every(option => !option.disabled));

  const noTight = createSelect('color-high');
  const noTightResult = applyDisplayCapabilities(noTight, createSelect('grayscale-lossless'), {
    grayscale: false,
    tight: false,
    jpeg: false,
    ready: true
  });
  assert.equal(noTightResult.changed, true);
  assert.equal(noTightResult.mode, 'color-lossless');
  const disabled = noTight.options.filter(option => option.disabled).map(option => option.value);
  assert.deepEqual(disabled, lossyModes);
  assert.equal(noTight.options.find(option => option.value === 'grayscale-lossless').disabled, false);
});

test('all ready capabilities leave every mode enabled', () => {
  const primary = createSelect('grayscale-lossless');
  const secondary = createSelect('color-low');
  const result = applyDisplayCapabilities(primary, secondary, {
    grayscale: true,
    tight: true,
    jpeg: true,
    ready: true
  });
  assert.equal(result.changed, false);
  assert.ok(primary.options.every(option => !option.disabled));
  assert.ok(secondary.options.every(option => !option.disabled));
  assert.deepEqual(normalizeDisplayCapabilities(), createDefaultDisplayCapabilities());
});

test('the app stores capabilities, shows warnings, and resets capabilities on disconnect', () => {
  assert.ok(app.includes('displayCapabilities = normalizeDisplayCapabilities(event.detail);'));
  assert.ok(app.includes("window.addEventListener('vnc-display-warning'"));
  assert.ok(app.includes('setStatus(event.detail, true);'));
  assert.ok(app.includes('displayCapabilities = createDefaultDisplayCapabilities();'));
  assert.ok(app.includes('if (displayState.changed) {\n    activeDisplayMode = displayState.mode;\n    scheduleDraftSave();\n  }'));
  assert.ok(app.includes("window.addEventListener('vnc-display-switching'"));
  assert.ok(app.includes('displayModeSwitching = Boolean(event.detail);'));
});

test('WASM callbacks emit the combined display events and payloads', () => {
  const events = [];
  class TestCustomEvent {
    constructor(type, { detail }) {
      this.type = type;
      this.detail = detail;
    }
  }
  const window = {
    dispatchEvent(event) {
      events.push(event);
    }
  };
  runInNewContext(callbacks, { window, CustomEvent: TestCustomEvent });
  window.notifyDisplayMode('color-lossless');
  window.notifyDisplayCapabilities(true, false, true, true);
  window.notifyDisplayWarning('Tight encoding is unavailable.');
  window.notifyDisplaySwitching(true);
  assert.deepEqual(events.map(event => event.type), [
    'vnc-display-mode',
    'vnc-display-capabilities',
    'vnc-display-warning',
    'vnc-display-switching'
  ]);
  assert.equal(events[0].detail, 'color-lossless');
  assert.deepEqual({ ...events[1].detail }, { grayscale: true, tight: false, jpeg: true, ready: true });
  assert.equal(events[2].detail, 'Tight encoding is unavailable.');
  assert.equal(events[3].detail, true);
});
