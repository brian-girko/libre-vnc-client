import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

const app = readFileSync(new URL('../v1/data/client/app.js', import.meta.url), 'utf8');

test('remote input is blocked until WASM is initialized and connected', () => {
  assert.ok(app.includes('function canSendRemoteInput()'));
  assert.ok(app.includes('return initialized && currentState === \'connected\''));
  assert.ok(app.includes('canvas.tabIndex = connected ? 0 : -1'));
  assert.ok(app.includes("canvas.setAttribute('aria-disabled', String(!connected))"));
});

test('canvas pointer, wheel, and keyboard handlers guard before calling WASM', () => {
  for (const event of ['pointerdown', 'pointermove', 'pointerup', 'pointercancel', 'wheel', 'keydown', 'keyup']) {
    const pattern = new RegExp(`canvas\\.addEventListener\\('${event}', \\(event\\) => \\{\\s*if \\(!canSendRemoteInput\\(\\)\\) \\{\\s*return;\\s*\\}`);
    assert.match(app, pattern, `${event} is not guarded`);
  }
  assert.match(app, /function releasePressedKeys\(\) \{\s*if \(canSendRemoteInput\(\)\)/);
});
