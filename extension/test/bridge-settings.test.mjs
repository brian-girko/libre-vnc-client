import assert from 'node:assert/strict';
import test from 'node:test';
import {
  BRIDGE_MODES,
  normalizeBridgeMode,
  parseBridgeUrl
} from '../v1/data/client/bridge-settings.js';

test('bridge mode defaults to native and only accepts remote explicitly', () => {
  assert.equal(normalizeBridgeMode('remote'), BRIDGE_MODES.remote);
  assert.equal(normalizeBridgeMode('native'), BRIDGE_MODES.native);
  assert.equal(normalizeBridgeMode(''), BRIDGE_MODES.native);
  assert.equal(normalizeBridgeMode(undefined), BRIDGE_MODES.native);
  assert.equal(normalizeBridgeMode('REMOTE'), BRIDGE_MODES.native);
});

test('bridge URLs must be ws or wss', () => {
  assert.equal(parseBridgeUrl(''), null);
  assert.equal(parseBridgeUrl('http://example.com'), null);
  assert.equal(parseBridgeUrl('ws://'), null);
  assert.equal(parseBridgeUrl('not a url'), null);
  assert.equal(parseBridgeUrl(null), null);
});

test('ws URLs map to http origin permissions', () => {
  const parsed = parseBridgeUrl('  ws://127.0.0.1:8080/token  ');
  assert.equal(parsed.url, 'ws://127.0.0.1:8080/token');
  assert.equal(parsed.origin, 'http://127.0.0.1:8080');
  assert.equal(parsed.pattern, 'http://127.0.0.1:8080/*');
  assert.equal(parsed.secure, false);
});

test('wss URLs map to https origin permissions', () => {
  const parsed = parseBridgeUrl('wss://bridge.example.com/token');
  assert.equal(parsed.origin, 'https://bridge.example.com');
  assert.equal(parsed.pattern, 'https://bridge.example.com/*');
  assert.equal(parsed.secure, true);
});
