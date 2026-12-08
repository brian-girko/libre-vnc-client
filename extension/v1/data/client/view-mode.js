export const DISPLAY_MODE_LABELS = Object.freeze({
  'color-auto': 'Color — Auto',
  'color-very-low': 'Color — Very Low',
  'color-low': 'Color — Low',
  'color-medium': 'Color — Medium',
  'color-high': 'Color — High',
  'color-lossless': 'Color — Lossless',
  'grayscale-lossless': 'Grayscale — Lossless'
});

export const DEFAULT_DISPLAY_MODE = 'color-medium';

export function normalizeDisplayMode(value) {
  return Object.hasOwn(DISPLAY_MODE_LABELS, value) ? value : DEFAULT_DISPLAY_MODE;
}

export function displayModeLabel(value) {
  return DISPLAY_MODE_LABELS[normalizeDisplayMode(value)];
}

export function normalizeLegacyDisplayMode(value = {}) {
  if (value?.colorMode === 'grayscale') {
    return 'grayscale-lossless';
  }
  switch (Number(value?.quality)) {
    case 2:
      return 'color-low';
    case 6:
      return 'color-medium';
    case 9:
      return 'color-high';
    default:
      return DEFAULT_DISPLAY_MODE;
  }
}

export function syncDisplayModeSelects(primary, secondary, value) {
  const mode = normalizeDisplayMode(value);
  primary.value = mode;
  secondary.value = mode;
  return mode;
}

export function isDisplayModeDisabled({ busy, state, switching }) {
  return busy || state === 'connecting' || switching === true;
}

export function createDefaultDisplayCapabilities() {
  return {
    grayscale: false,
    tight: false,
    jpeg: false,
    ready: false
  };
}

export function normalizeDisplayCapabilities(value = {}) {
  return {
    grayscale: Boolean(value?.grayscale),
    tight: Boolean(value?.tight),
    jpeg: Boolean(value?.jpeg),
    ready: Boolean(value?.ready)
  };
}

export function applyDisplayCapabilities(primary, secondary, capabilities) {
  const normalized = normalizeDisplayCapabilities(capabilities);
  const disabledModes = new Set();
  // Grayscale is a client-side rendering filter, so it never depends on a
  // server capability and stays available in every session.
  if (normalized.ready && !normalized.tight) {
    disabledModes.add('color-auto');
    disabledModes.add('color-very-low');
    disabledModes.add('color-low');
    disabledModes.add('color-medium');
    disabledModes.add('color-high');
  }

  const selectedMode = normalizeDisplayMode(primary.value);
  for (const select of [primary, secondary]) {
    for (const option of Array.from(select.options ?? [])) {
      option.disabled = disabledModes.has(option.value);
    }
  }

  syncDisplayModeSelects(primary, secondary, selectedMode);
  const changed = disabledModes.has(selectedMode);
  if (changed) {
    syncDisplayModeSelects(primary, secondary, 'color-lossless');
  }
  return {
    capabilities: normalized,
    mode: primary.value,
    changed
  };
}
