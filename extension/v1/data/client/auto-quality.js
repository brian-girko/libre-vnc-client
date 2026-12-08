// Bandwidth-driven quality policy for the Color — Auto display mode.
//
// The native bridge reports one tunnel byte total per second; the app derives
// a down-rate from consecutive totals and feeds it here. Sustained slow
// samples lower the Tight JPEG quality hint in steps, sustained fast samples
// raise it again. Steps are deliberately coarse and rate-limited so a
// fluctuating link cannot cause visible quality flapping.

export const AUTO_BASE_QUALITY = 6;
export const AUTO_MIN_QUALITY = 0;
export const AUTO_MAX_QUALITY = 9;
export const AUTO_STEP = 2;
// ~750 Kbps and ~2.5 Mbps expressed as bits per second.
export const AUTO_LOW_BITS_PER_SECOND = 750_000;
export const AUTO_HIGH_BITS_PER_SECOND = 2_500_000;
export const AUTO_LOW_SAMPLES = 3;
export const AUTO_HIGH_SAMPLES = 5;
export const AUTO_COOLDOWN_MS = 4000;

const BITS_PER_BYTE = 8;

export function createAutoQuality() {
  return {
    level: AUTO_BASE_QUALITY,
    lowStreak: 0,
    highStreak: 0,
    lastAdjustAt: Number.NEGATIVE_INFINITY
  };
}

function resetStreaks(state) {
  state.lowStreak = 0;
  state.highStreak = 0;
}

// Consumes one down-rate sample (bytes per second) and returns the quality
// level to request, or null when no change is due. The returned level is
// already stored on the state, so callers just forward it to the client.
export function nextAutoQuality(state, bytesPerSecond, now) {
  const bitsPerSecond = bytesPerSecond * BITS_PER_BYTE;
  state.lowStreak = bitsPerSecond < AUTO_LOW_BITS_PER_SECOND ? state.lowStreak + 1 : 0;
  state.highStreak = bitsPerSecond > AUTO_HIGH_BITS_PER_SECOND ? state.highStreak + 1 : 0;
  if (now - state.lastAdjustAt < AUTO_COOLDOWN_MS) {
    return null;
  }
  if (state.lowStreak >= AUTO_LOW_SAMPLES && state.level > AUTO_MIN_QUALITY) {
    state.level = Math.max(AUTO_MIN_QUALITY, state.level - AUTO_STEP);
    state.lastAdjustAt = now;
    resetStreaks(state);
    return state.level;
  }
  if (state.highStreak >= AUTO_HIGH_SAMPLES && state.level < AUTO_MAX_QUALITY) {
    state.level = Math.min(AUTO_MAX_QUALITY, state.level + AUTO_STEP);
    state.lastAdjustAt = now;
    resetStreaks(state);
    return state.level;
  }
  return null;
}
