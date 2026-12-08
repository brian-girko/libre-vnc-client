import assert from 'node:assert/strict';
import test from 'node:test';
import { toRfbButtonMask } from '../v1/data/client/pointer-mask.js';

test('maps browser pointer buttons to RFB button masks', () => {
  assert.equal(toRfbButtonMask(0), 0);
  assert.equal(toRfbButtonMask(1), 1);
  assert.equal(toRfbButtonMask(2), 4);
  assert.equal(toRfbButtonMask(4), 2);
  assert.equal(toRfbButtonMask(1 | 2), 1 | 4);
  assert.equal(toRfbButtonMask(1 | 4), 1 | 2);
  assert.equal(toRfbButtonMask(1 | 2 | 4), 1 | 2 | 4);
});
