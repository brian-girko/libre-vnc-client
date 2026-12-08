import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

const html = readFileSync(new URL('../v1/data/client/index.html', import.meta.url), 'utf8');
const app = readFileSync(new URL('../v1/data/client/app.js', import.meta.url), 'utf8');
const profiles = readFileSync(new URL('../v1/data/client/profiles.js', import.meta.url), 'utf8');
const bridgeClient = readFileSync(new URL('../v1/core/native/ws-bridge-client.mjs', import.meta.url), 'utf8');
const bindings = readFileSync(new URL('../../rust-vnc-client/pkg/rust_vnc_client.d.ts', import.meta.url), 'utf8');

test('debug logging is an Advanced toggle persisted outside profile settings', () => {
  const advancedPanel = html.match(/<div id="advanced-panel"[\s\S]*?<\/div>/)?.[0];
  assert.ok(advancedPanel);
  assert.match(advancedPanel, /<input id="debug-logging" name="debugLogging" type="checkbox">/);
  assert.ok(profiles.includes("debugLogging: 'debugLogging'"));
  assert.ok(!app.includes('debugLogging: normalizeSettings'));
  assert.ok(app.includes('debugLoggingEnabled = saved[STORAGE_KEYS.debugLogging] === true;'));
  assert.ok(app.includes('[STORAGE_KEYS.debugLogging]: debugLoggingEnabled'));
});

test('the toggle feeds the WASM logger and the bridge dial args', () => {
  assert.match(bindings, /export function setDebugLogging\(enabled: boolean\): void;/);
  assert.ok(app.includes('function applyDebugLogging()'));
  assert.ok(app.includes('debug: debugLoggingEnabled,'));
  assert.ok(app.includes("debugLog('bridge', message.message)"));
  assert.ok(bridgeClient.includes("const debug = typeof options === 'object' && options.debug === true;"));
  assert.match(bridgeClient, /allowedOrigins,\s*\n\s*debug\n/s);
});

test('diagnostics never carry the bridge token or credentials', () => {
  const rust = readFileSync(new URL('../../rust-vnc-client/src/transport.rs', import.meta.url), 'utf8');
  assert.ok(rust.includes('opening the native bridge websocket'));
  assert.ok(!/log::[a-z]+!\([^)]*bridge_url/.test(rust));
});
