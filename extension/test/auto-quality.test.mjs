import assert from 'node:assert/strict';
import test from 'node:test';
import {
  AUTO_BASE_QUALITY,
  AUTO_COOLDOWN_MS,
  AUTO_HIGH_BITS_PER_SECOND,
  AUTO_LOW_BITS_PER_SECOND,
  AUTO_MAX_QUALITY,
  AUTO_MIN_QUALITY,
  AUTO_STEP,
  createAutoQuality,
  nextAutoQuality
} from '../v1/data/client/auto-quality.js';

const LOW_BYTES = AUTO_LOW_BITS_PER_SECOND / 8 - 1;
const MEDIUM_BYTES = (AUTO_LOW_BITS_PER_SECOND + AUTO_HIGH_BITS_PER_SECOND) / 16;
const HIGH_BYTES = AUTO_HIGH_BITS_PER_SECOND / 8 + 1;

// Feeds one sample per second starting at startAt and collects the actions.
function feed(state, samples, startAt = 0) {
  return samples.map((bytesPerSecond, index) =>
    nextAutoQuality(state, bytesPerSecond, startAt + index * 1000));
}

test('the policy starts at the Color Medium quality and stays put on a quiet link', () => {
  const state = createAutoQuality();
  assert.equal(state.level, AUTO_BASE_QUALITY);
  assert.deepEqual(feed(state, [MEDIUM_BYTES, MEDIUM_BYTES, MEDIUM_BYTES, MEDIUM_BYTES]), [null, null, null, null]);
  assert.equal(state.level, AUTO_BASE_QUALITY);
});

test('sustained slow samples step the quality down without touching the mode', () => {
  const state = createAutoQuality();
  // Two slow samples are not enough; the third crosses the threshold.
  const results = feed(state, [LOW_BYTES, LOW_BYTES, LOW_BYTES, LOW_BYTES]);
  assert.deepEqual(results, [null, null, AUTO_BASE_QUALITY - AUTO_STEP, null]);
  assert.equal(state.level, 4);
});

test('the streak restarts after an adjustment, so the next drop waits again', () => {
  const state = createAutoQuality();
  feed(state, [LOW_BYTES, LOW_BYTES, LOW_BYTES], 0);
  assert.equal(state.level, 4);
  // Samples within the cooldown window accumulate but cannot fire.
  assert.deepEqual(feed(state, [LOW_BYTES, LOW_BYTES], 4000), [null, null]);
  assert.equal(state.level, 4);
  // The third sample after the reset passes both gates and drops again.
  assert.deepEqual(feed(state, [LOW_BYTES], 8000), [2]);
  assert.equal(state.level, 2);
});

test('the quality floor is level zero and raising needs more evidence', () => {
  const state = createAutoQuality();
  // Cooldown-gated drops land at t=2s (level 4), t=6s (level 2), t=10s (level 0).
  feed(state, Array(11).fill(LOW_BYTES), 0);
  assert.equal(state.level, AUTO_MIN_QUALITY);
  // Already at the floor: slow samples keep returning no action.
  assert.equal(nextAutoQuality(state, LOW_BYTES, 11_000), null);
  assert.equal(nextAutoQuality(state, LOW_BYTES, 12_000), null);
  assert.equal(state.level, AUTO_MIN_QUALITY);

  const climber = createAutoQuality();
  // Four fast samples stay below the five-sample threshold.
  assert.deepEqual(feed(climber, [HIGH_BYTES, HIGH_BYTES, HIGH_BYTES, HIGH_BYTES], 0), [null, null, null, null]);
  assert.equal(climber.level, AUTO_BASE_QUALITY);
  assert.deepEqual(feed(climber, [HIGH_BYTES], 5000), [AUTO_BASE_QUALITY + AUTO_STEP]);
  assert.equal(climber.level, 8);
});

test('the quality ceiling is level nine', () => {
  const state = createAutoQuality();
  feed(state, Array(5).fill(HIGH_BYTES), 0);
  assert.equal(state.level, 8);
  feed(state, Array(5).fill(HIGH_BYTES), 10_000);
  assert.equal(state.level, AUTO_MAX_QUALITY);
  assert.equal(nextAutoQuality(state, HIGH_BYTES, 20_000), null);
});

test('a mixed link never adjusts: slow and fast streaks cancel each other', () => {
  const state = createAutoQuality();
  const samples = [LOW_BYTES, LOW_BYTES, HIGH_BYTES, HIGH_BYTES, LOW_BYTES, HIGH_BYTES, LOW_BYTES];
  assert.deepEqual(feed(state, samples, 0), [null, null, null, null, null, null, null]);
  assert.equal(state.level, AUTO_BASE_QUALITY);
});

test('adjustments respect the cooldown window', () => {
  const state = createAutoQuality();
  feed(state, [LOW_BYTES, LOW_BYTES, LOW_BYTES], 0);
  assert.equal(state.level, 4);
  const afterAdjust = 2000;
  assert.equal(nextAutoQuality(state, LOW_BYTES, afterAdjust + 1000), null);
  assert.equal(nextAutoQuality(state, LOW_BYTES, afterAdjust + 2000), null);
  assert.equal(nextAutoQuality(state, LOW_BYTES, afterAdjust + AUTO_COOLDOWN_MS - 1), null);
  // Once the cooldown passes, the accumulated streak fires immediately.
  assert.equal(nextAutoQuality(state, LOW_BYTES, afterAdjust + AUTO_COOLDOWN_MS), 2);
  assert.equal(state.level, 2);
});
