import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { runInNewContext } from 'node:vm';

const html = readFileSync(new URL('../v1/data/client/index.html', import.meta.url), 'utf8');
const app = readFileSync(new URL('../v1/data/client/app.js', import.meta.url), 'utf8');
const callbacks = readFileSync(new URL('../v1/data/client/callbacks.js', import.meta.url), 'utf8');
const profiles = readFileSync(new URL('../v1/data/client/profiles.js', import.meta.url), 'utf8');
const autoQualitySource = readFileSync(new URL('../v1/data/client/auto-quality.js', import.meta.url), 'utf8');

test('both toolbars expose the spotlight toggle with state and explanation', () => {
  for (const id of ['spotlight', 'spotlight-overlay']) {
    assert.match(html, new RegExp(`<button id="${id}" type="button" aria-pressed="false"`));
  }
  assert.match(html, /<button id="spotlight" type="button" aria-pressed="false"[^>]*>Spotlight: <span class="button-state">Off<\/span><\/button>/);
  assert.match(html, /<button id="spotlight-overlay" type="button" aria-pressed="false"[^>]*>Spotlight: Off<\/button>/);
  // The title explains the sticky semantics and the bandwidth trade-off.
  assert.match(html, /title="Sticky spotlight: keeps the whole screen at maximum quality while it is on \(bandwidth cost\)\. Turning it off restores the display mode quality\."/);
});

test('the app persists, applies, and toggles the spotlight preference', () => {
  assert.ok(app.includes('const spotlightButton = document.querySelector(\'#spotlight\');'));
  assert.ok(app.includes('const spotlightOverlay = document.querySelector(\'#spotlight-overlay\');'));
  assert.ok(app.includes('spotlightEnabled = saved[STORAGE_KEYS.spotlight] === true;'));
  assert.ok(app.includes('[STORAGE_KEYS.spotlight]: spotlightEnabled'));
  assert.ok(app.includes('spotlightButton.addEventListener(\'click\', toggleSpotlight);'));
  assert.ok(app.includes('spotlightOverlay.addEventListener(\'click\', toggleSpotlight);'));
  assert.ok(app.includes('applySpotlight(spotlightEnabled);'));
  assert.ok(app.includes('updateSpotlightButtons();'));
  // The preference is stored under its own key, not inside connection settings.
  assert.ok(profiles.includes('spotlight: \'spotlight\''));
  assert.doesNotMatch(app, /spotlightEnabled: /);
});

test('spotlight controls disable in lossless modes while connected', () => {
  assert.ok(app.includes('const lossless = isLosslessMode(activeDisplayMode);'));
  assert.ok(app.includes('const disabled = currentState === \'connected\' && lossless;'));
  assert.ok(app.includes('spotlightButton.disabled = disabled;'));
  assert.ok(app.includes('spotlightOverlay.disabled = disabled;'));
});

test('the spotlight tooltip explains unproven JPEG support once connected', () => {
  assert.ok(app.includes('spotlightButton.title = SPOTLIGHT_TITLE + jpegHint;'));
  assert.ok(app.includes('spotlightOverlay.title = SPOTLIGHT_TITLE + jpegHint;'));
  assert.match(app, /const jpegHint = currentState === 'connected' && !displayCapabilities\.jpeg/);
  assert.ok(app.includes('This server has not used JPEG yet — the spotlight may have no visible effect on lossless streams.'));
  assert.ok(app.includes("const SPOTLIGHT_TITLE = 'Sticky spotlight: keeps the whole screen at maximum quality while it is on (bandwidth cost). Turning it off restores the display mode quality.';"));
});

test('the sticky spotlight raises on toggle, connect, and mode changes', () => {
  // Toggle: raise to max, restore the pre-spotlight level on off.
  assert.match(app, /async function toggleSpotlight\(\) \{[\s\S]*?raiseSpotlightQuality\(\);[\s\S]*?restoreSpotlightQuality\(\);/);
  // The pre-spotlight level is captured at raise time and restored after.
  assert.ok(app.includes('preSpotlightQuality = baseQualityLevel();'));
  assert.match(app, /const level = preSpotlightQuality \?\? baseQualityLevel\(\);/);
  // Connect with the preference on re-raises after the session starts.
  assert.match(app, /if \(currentState === 'connected'\) \{[\s\S]*?applySpotlight\(spotlightEnabled\);[\s\S]*?raiseSpotlightQuality\(\);/);
  // A display mode change rewrites the encodings; the spotlight re-raises.
  assert.match(app, /window\.addEventListener\('vnc-display-mode'[\s\S]*?raiseSpotlightQuality\(\);/);
  // Raising is refused in lossless modes and while disconnected.
  assert.match(app, /function raiseSpotlightQuality\(\) \{\s*if \(currentState !== 'connected' \|\| isLosslessMode\(activeDisplayMode\)\) \{\s*return;/);
  // The JPEG-less hint logic stays wired through the WASM flag.
  assert.ok(app.includes('applySpotlight(spotlightEnabled);'));
});

test('the Color — Auto policy pauses while the sticky spotlight owns the hint', () => {
  assert.ok(app.includes('if (autoQuality && !autoQualityFrozen && !spotlightEnabled) {'));
  // Sticky raises must not corrupt the policy's tracked level.
  assert.ok(app.includes('if (autoQuality && !spotlightEnabled) {'));
  assert.match(app, /setStatus\(spotlightEnabled\s*\?\s*`Spotlight quality set to level \$\{event\.detail\}\.`/);
  // Disconnected sessions clear the captured pre-spotlight level.
  assert.match(app, /function resetSessionUi\(\) \{[\s\S]*?preSpotlightQuality = null;/);
});

test('a stale WASM build degrades gracefully instead of failing the import', () => {
  assert.match(app, /import init, \* as wasmModule from '\.\.\/\.\.\/pkg\/rust_vnc_client\.js';/);
  assert.match(app, /if \(typeof setQualityLevel !== 'function'\)/);
  assert.match(app, /if \(typeof setSpotlight !== 'function'\)/);
  assert.match(app, /function warnStaleWasmOnce\(\)/);
  assert.match(app, /Rebuild rust-vnc-client/);
});

test('the WASM client reports applied quality levels back to the policy', () => {
  assert.ok(app.includes("window.addEventListener('vnc-quality-level'"));
  assert.ok(app.includes('if (autoQuality && !spotlightEnabled) {'));
  assert.match(app, /setStatus\(spotlightEnabled\s*\?\s*`Spotlight quality set to level \$\{event\.detail\}\.`/);

  const events = [];
  class TestCustomEvent {
    constructor(type, { detail }) {
      this.type = type;
      this.detail = detail;
    }
  }
  const window = { dispatchEvent: event => events.push(event) };
  runInNewContext(callbacks, { window, CustomEvent: TestCustomEvent });
  window.notifyQualityLevel(2);
  assert.equal(events.length, 1);
  assert.equal(events[0].type, 'vnc-quality-level');
  assert.equal(events[0].detail, 2);

  events.length = 0;
  window.notifyDisplayHint('Spotlight hint');
  assert.equal(events.length, 1);
  assert.equal(events[0].type, 'vnc-display-hint');
  assert.equal(events[0].detail, 'Spotlight hint');
});

test('the spotlight hint is informational, never error-styled', () => {
  assert.match(app, /window\.addEventListener\('vnc-display-hint'[\s\S]*?setStatus\(event\.detail\);/);
});

test('the Color — Auto policy activates only while connected in that mode', () => {
  assert.match(app, /function syncAutoQuality\(\) \{\s*const key = currentState === 'connected' && activeDisplayMode === 'color-auto' \? 'on' : 'off';/);
  assert.ok(app.includes('autoQuality = key === \'on\' ? createAutoQuality() : null;'));
  // The policy consumes the bridge's per-second down-rate.
  assert.ok(app.includes('const level = nextAutoQuality(autoQuality, downRate, now);'));
  assert.ok(app.includes('adaptQualityLevel(level);'));
  assert.ok(autoQualitySource.includes("export function nextAutoQuality(state, bytesPerSecond, now)"));
  // Applying a display mode rewrites the encoding list, so the policy state
  // is rebuilt from the mode's base quality afterwards.
  assert.match(app, /window\.addEventListener\('vnc-display-mode'[\s\S]*?autoQualityKey = '';/);
});

test('the Auto policy freezes until the server proves JPEG compression', () => {
  assert.ok(app.includes('let autoQualityFrozen = true;'));
  assert.match(app, /window\.addEventListener\('vnc-display-capabilities'[\s\S]*?autoQualityFrozen = !displayCapabilities\.jpeg;/);
  // Samples are not consumed while frozen or while the sticky spotlight
  // owns the hint, and the policy restarts fresh when unfrozen.
  assert.ok(app.includes('if (autoQuality && !autoQualityFrozen && !spotlightEnabled) {'));
  assert.match(app, /const wasFrozen = autoQualityFrozen;[\s\S]*?if \(wasFrozen && !autoQualityFrozen\) \{[\s\S]*?autoQualityKey = '';/);
});
