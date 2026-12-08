import init, * as wasmModule from '../../pkg/rust_vnc_client.js';
import {
  detectNativeHost,
  detectWsTlsBridge,
  startWsTlsBridge
} from '../../core/native/ws-bridge-client.mjs';
import { toRfbButtonMask } from './pointer-mask.js';
import { createAutoQuality, nextAutoQuality } from './auto-quality.js';
import { preparePasteText } from './clipboard-paste.js';
import {
  DEFAULT_DISPLAY_MODE,
  applyDisplayCapabilities,
  createDefaultDisplayCapabilities,
  displayModeLabel,
  isDisplayModeDisabled,
  normalizeDisplayCapabilities,
  normalizeDisplayMode,
  syncDisplayModeSelects
} from './view-mode.js';
import {
  MAX_ZOOM,
  MIN_ZOOM,
  clampZoom,
  formatZoom,
  nextZoom,
  zoomDimensions
} from './zoom.js';
import {
  decryptProfilePassword,
  encryptProfilePassword,
  verifyMasterPassword
} from './crypto.js';
import {
  DEFAULT_SETTINGS,
  SESSION_MASTER_PASSWORD_KEY,
  STORAGE_KEYS,
  createProfile,
  normalizeSettings,
  profileSettings,
  settingsEqual,
  validateProfileName,
  validateSettings
} from './profiles.js';
import {
  BRIDGE_MODES,
  BRIDGE_STORAGE_KEYS,
  normalizeBridgeMode,
  parseBridgeUrl
} from './bridge-settings.js';

// The adaptive-quality and spotlight bindings only exist after a WASM rebuild
// (see README.md). Destructuring keeps every call site unchanged while a
// stale pkg/ simply reports undefined instead of failing the module import.
const {
  connect,
  disconnect,
  fullRefresh,
  pasteClipboard,
  sendClipboard,
  sendKey,
  sendPointer,
  setDebugLogging,
  setDisplayMode,
  setQualityLevel,
  setSpotlight
} = wasmModule;

const form = document.querySelector('#connection-form');
const connectionSettings = document.querySelector('#connection-settings');
const hostInput = document.querySelector('#host');
const portInput = document.querySelector('#port');
const authMode = document.querySelector('#auth-mode');
const usernameField = document.querySelector('#username-field');
const usernameInput = document.querySelector('#username');
const passwordInput = document.querySelector('#password');
const passwordToggle = document.querySelector('#password-toggle');
const secureInput = document.querySelector('#secure');
const selfSignedInput = document.querySelector('#allow-self-signed');
const debugLoggingInput = document.querySelector('#debug-logging');
const connectionToggle = document.querySelector('#connection-toggle');
const displayModeSelect = document.querySelector('#display-mode');
const fullRefreshButton = document.querySelector('#full-refresh');
const ctrlAltDelButton = document.querySelector('#ctrl-alt-del');
const pasteButton = document.querySelector('#paste');
const clipboardSyncButton = document.querySelector('#clipboard-sync');
const clipboardSyncState = clipboardSyncButton.querySelector('.button-state');
const copyButton = document.querySelector('#copy');
const autoFullscreenButton = document.querySelector('#auto-fullscreen');
const autoFullscreenState = autoFullscreenButton.querySelector('.button-state');
const spotlightButton = document.querySelector('#spotlight');
const spotlightState = spotlightButton.querySelector('.button-state');
const spotlightOverlay = document.querySelector('#spotlight-overlay');
const fullscreenButton = document.querySelector('#fullscreen');
const viewer = document.querySelector('#viewer');
const stage = document.querySelector('#canvas-stage');
const canvas = document.querySelector('#vnc-canvas');
const zoomOutButton = document.querySelector('#zoom-out');
const zoomInButton = document.querySelector('#zoom-in');
const zoomFitButton = document.querySelector('#zoom-fit');
const zoomLevel = document.querySelector('#zoom-level');
const zoomOutOverlay = document.querySelector('#zoom-out-overlay');
const zoomInOverlay = document.querySelector('#zoom-in-overlay');
const zoomFitOverlay = document.querySelector('#zoom-fit-overlay');
const zoomLevelOverlay = document.querySelector('#zoom-level-overlay');
const minibarHandle = document.querySelector('#minibar-handle');
const overlay = document.querySelector('#fullscreen-overlay');
const displayModeOverlay = document.querySelector('#display-mode-overlay');
const fullRefreshOverlay = document.querySelector('#full-refresh-overlay');
const ctrlAltDelOverlay = document.querySelector('#ctrl-alt-del-overlay');
const pasteOverlay = document.querySelector('#paste-overlay');
const clipboardSyncOverlay = document.querySelector('#clipboard-sync-overlay');
const copyOverlay = document.querySelector('#copy-overlay');
const disconnectOverlay = document.querySelector('#disconnect-overlay');
const exitFullscreenButton = document.querySelector('#exit-fullscreen');
const statusMessage = document.querySelector('#status-message');
const connectionInfo = document.querySelector('#connection-info');
const connectionSpeed = document.querySelector('#connection-speed');
const securityNote = document.querySelector('#security-note');
const profileSelect = document.querySelector('#profile-select');
const profileNameInput = document.querySelector('#profile-name');
const updateProfileButton = document.querySelector('#update-profile');
const deleteProfileButton = document.querySelector('#delete-profile');
const saveProfileButton = document.querySelector('#save-profile');
const forgetPasswordButton = document.querySelector('#forget-password');
const advancedToggle = document.querySelector('#advanced-toggle');
const advancedPanel = document.querySelector('#advanced-panel');
const profileNameDialog = document.querySelector('#profile-name-dialog');
const profileNameForm = document.querySelector('#profile-name-form');
const profileNameError = document.querySelector('#profile-name-error');
const profileNameCancel = document.querySelector('#profile-name-cancel');
const masterStatus = document.querySelector('#master-status');
const confirmDialog = document.querySelector('#confirm-dialog');
const confirmMessage = document.querySelector('#confirm-message');
const masterRequiredDialog = document.querySelector('#master-required-dialog');
const masterPasswordDialog = document.querySelector('#master-password-dialog');
const masterPasswordForm = document.querySelector('#master-password-form');
const masterPasswordInput = document.querySelector('#master-password-input');
const masterPasswordError = document.querySelector('#master-password-error');
const masterPasswordCancel = document.querySelector('#master-password-cancel');
const bridgeSetupButton = document.querySelector('#bridge-setup');
const bridgeSetupDialog = document.querySelector('#bridge-setup-dialog');
const bridgeTabNative = document.querySelector('#bridge-tab-native');
const bridgeTabRemote = document.querySelector('#bridge-tab-remote');
const bridgePanelNative = document.querySelector('#bridge-panel-native');
const bridgePanelRemote = document.querySelector('#bridge-panel-remote');
const nativeStatus = document.querySelector('#native-status');
const nativeInstallSteps = document.querySelector('#native-install-steps');
const nativeCheckButton = document.querySelector('#native-check');
const nativeContinueButton = document.querySelector('#native-continue');
const remoteBridgeUrlInput = document.querySelector('#remote-bridge-url');
const remoteStatus = document.querySelector('#remote-status');
const remoteVerifyButton = document.querySelector('#remote-verify');
const remoteContinueButton = document.querySelector('#remote-continue');
const bridgeCloseButton = document.querySelector('#bridge-close');
const nativeExtensionOrigin = document.querySelector('#native-extension-origin');
const remoteExtensionOrigin = document.querySelector('#remote-extension-origin');

let wasmPromise;
let initialized = false;
let bridge = null;
// Global bridge choice: the local native client or a remote ws(s) bridge.
let bridgeMode = BRIDGE_MODES.native;
let remoteBridgeUrl = '';
// Resolves once the stored choice is loaded; acquireBridge waits on it so an
// early Connect click cannot use the default before storage was read.
let bridgeConfigReady = Promise.resolve();
// A locked setup dialog cannot be dismissed until one method is usable.
let bridgeSetupLocked = false;
// True once a method was proven usable (or a remote URL was already granted).
let bridgeMethodReady = false;
let nativeReady = false;
let nativeChecking = false;
let nativeProbed = false;
let busy = false;
let currentState = 'disconnected';
let attempt = 0;
let remoteClipboard = '';
// True once the server advertised extended-clipboard (UTF-8) support.
let remoteClipboardUtf8 = false;
// Auto-sync bookkeeping: the clipboard text this session considers already
// reflected in the local clipboard, and the server's first push of a session.
// That first push is often a stale re-send of the selection the server held
// before this connect (x11vnc re-sends its current selection shortly after a
// connect), so it is recorded without writing it; only later distinct pushes
// sync automatically. Both texts stay deduplicated for the session, so
// selection-ownership churn cannot resurrect stale content.
let lastSyncedClipboard = '';
let clipboardBaselineText = null;
let clipboardBaselineReceived = false;
// True once any pointer or keyboard event was delivered to the remote this
// session: a clipboard push after that is the user actively copying, not a
// stale connect-time re-send.
let remoteInputSent = false;
// The last local clipboard content observed by the watcher. The first read
// of a session only establishes this baseline; later changes are pushed to
// the remote desktop.
let localClipboardBaseline = null;
let clipboardSyncEnabled = false;
let clipboardWriteQueue = Promise.resolve();
let autoFullscreenEnabled = false;
let spotlightEnabled = false;
let displayModeSwitching = false;
let activeDisplayMode = DEFAULT_DISPLAY_MODE;
let displayCapabilities = createDefaultDisplayCapabilities();
// Non-null only while the Color — Auto policy is driving the quality hint.
let autoQuality = null;
// Frozen until the server demonstrates JPEG compression: ZRLE-only servers
// (TigerVNC) answer every quality level losslessly, so stepping cannot
// change the stream. The first JPEG rect observed unfreezes it.
let autoQualityFrozen = true;
let staleWasmWarned = false;
let overlayTimer;
let zoom = 1;
let serverName = '';
let sessionEndpoint = null;
let speedSample = null;
const DEFAULT_CANVAS_WIDTH = 800;
const DEFAULT_CANVAS_HEIGHT = 600;
const SPOTLIGHT_TITLE = 'Sticky spotlight: keeps the whole screen at maximum quality while it is on (bandwidth cost). Turning it off restores the display mode quality.';
let profiles = [];
let activeProfileId = '';
let baselineSettings = normalizeSettings(DEFAULT_SETTINGS);
let baselinePassword = '';
let debugLoggingEnabled = false;
let masterVerifier = null;
let sessionMasterPassword = '';
let sessionMasterVerifierSignature = '';
let draftTimer;
const pressedKeys = new Map();

function setStatus(message, error = false) {
  statusMessage.textContent = message;
  statusMessage.classList.toggle('error', error);
  // The message line truncates with an ellipsis; the hover title keeps the
  // full text reachable.
  statusMessage.title = message;
}

// Console diagnostics for connection timeouts and quality-switch stalls. The
// WASM client logs under the same `[vnc +ms]` prefix so both sides read as one
// timeline when Debug logging is enabled. Everything uses console.log so the
// stream is visible without the DevTools "Verbose" filter.
function debugLog(scope, message) {
  if (debugLoggingEnabled) {
    console.log(`[vnc ${scope}] ${message}`);
  }
}

function applyDebugLogging() {
  if (initialized) {
    setDebugLogging(debugLoggingEnabled);
  }
}

function formatBytes(bytes) {
  if (!Number.isFinite(bytes) || bytes <= 0) {
    return '0 B';
  }
  const units = ['B', 'kB', 'MB', 'GB'];
  let value = bytes;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit += 1;
  }
  const text = unit === 0 || value >= 100 ? Math.round(value).toString() : value.toFixed(1);
  return `${text} ${units[unit]}`;
}

function formatSpeed(bytesPerSecond) {
  return `${formatBytes(bytesPerSecond)}/s`;
}

// Renders the right side of the status bar: connection details and live speed.
function renderConnectionInfo() {
  if (currentState !== 'connected' || !sessionEndpoint) {
    connectionInfo.hidden = true;
    connectionInfo.textContent = '';
    connectionSpeed.hidden = true;
    connectionSpeed.textContent = '';
    speedSample = null;
    return;
  }
  const parts = [
    `${sessionEndpoint.host}:${sessionEndpoint.port}`,
    sessionEndpoint.secure ? 'TLS' : 'no TLS',
    sessionEndpoint.profileName ? `profile: ${sessionEndpoint.profileName}` : 'manual connection'
  ];
  if (serverName) {
    parts.push(serverName);
  }
  connectionInfo.textContent = parts.join(' · ');
  connectionInfo.hidden = false;
}

// The bridge pushes byte totals once per second; derive a rate from the delta.
function handleBridgeStats(message) {
  const now = performance.now();
  if (currentState !== 'connected' || !speedSample) {
    if (currentState !== 'connected') {
      // During the connect window these totals are the decisive diagnostic:
      // down=0 for the whole handshake window means the server's RFB banner
      // never crossed the bridge tunnel.
      debugLog('bridge', `tunnel bytes while connecting: down=${message.down} up=${message.up}`);
    }
    speedSample = { down: message.down, up: message.up, at: now };
    return;
  }
  const elapsed = (now - speedSample.at) / 1000;
  if (elapsed > 0) {
    const downRate = Math.max(0, message.down - speedSample.down) / elapsed;
    const upRate = Math.max(0, message.up - speedSample.up) / elapsed;
    connectionSpeed.textContent = `↓ ${formatSpeed(downRate)} · ↑ ${formatSpeed(upRate)}`;
    connectionSpeed.hidden = false;
    // The sticky spotlight owns the hint while it is on; the policy pauses.
    if (autoQuality && !autoQualityFrozen && !spotlightEnabled) {
      const level = nextAutoQuality(autoQuality, downRate, now);
      if (level !== null) {
        adaptQualityLevel(level);
      }
    }
  }
  speedSample = { down: message.down, up: message.up, at: now };
}

// The Color — Auto policy runs only while connected with that mode active;
// every other combination leaves the negotiated quality hint untouched. The
// key guards against recreating (and resetting) the policy on unrelated
// updateControls() calls.
let autoQualityKey = '';

function syncAutoQuality() {
  const key = currentState === 'connected' && activeDisplayMode === 'color-auto' ? 'on' : 'off';
  if (key === autoQualityKey) {
    return;
  }
  autoQualityKey = key;
  autoQuality = key === 'on' ? createAutoQuality() : null;
}

function warnStaleWasmOnce() {
  if (staleWasmWarned) {
    return;
  }
  staleWasmWarned = true;
  setStatus('The WASM core is older than this UI. Rebuild rust-vnc-client and run npm run build for Auto quality and Spotlight.', true);
}

// Forwards the auto policy's decision to the WASM client. Returns false when
// the binding is missing (stale build) or the client rejected the level.
function adaptQualityLevel(level) {
  if (typeof setQualityLevel !== 'function') {
    warnStaleWasmOnce();
    return false;
  }
  try {
    setQualityLevel(level);
    return true;
  } catch (error) {
    debugLog('auto-quality', `quality level ${level} rejected: ${error}`);
    return false;
  }
}

// The Tight JPEG quality hint each display mode negotiates. Color — Auto
// negotiates the Medium wire quality; its live level is tracked separately.
const DISPLAY_MODE_QUALITY = {
  'color-auto': 6,
  'color-very-low': 1,
  'color-low': 2,
  'color-medium': 6,
  'color-high': 9
};

const SPOTLIGHT_QUALITY = 9;

// The effective quality hint, or null in lossless modes. For Color — Auto it
// is the policy's live level, which may have stepped away from the base.
function baseQualityLevel() {
  if (activeDisplayMode === 'color-auto' && autoQuality) {
    return autoQuality.level;
  }
  return DISPLAY_MODE_QUALITY[activeDisplayMode] ?? null;
}

// The quality the spotlight must restore when it turns off: whatever was
// effective right before the sticky raise.
let preSpotlightQuality = null;

function isLosslessMode(mode) {
  return mode === 'color-lossless' || mode === 'grayscale-lossless';
}

// Sticky spotlight: raise the whole-connection hint to maximum. It persists
// until the spotlight is turned off or a display mode changes — RFB has no
// per-region quality, so "around the cursor" can only mean "everywhere,
// while enabled".
function raiseSpotlightQuality() {
  if (currentState !== 'connected' || isLosslessMode(activeDisplayMode)) {
    return;
  }
  preSpotlightQuality = baseQualityLevel();
  adaptQualityLevel(SPOTLIGHT_QUALITY);
}

// Restores whatever the display mode (or Auto policy) negotiated before the
// sticky raise.
function restoreSpotlightQuality() {
  if (currentState !== 'connected') {
    return;
  }
  const level = preSpotlightQuality ?? baseQualityLevel();
  preSpotlightQuality = null;
  if (level !== null && !isLosslessMode(activeDisplayMode)) {
    adaptQualityLevel(level);
  }
}

function applySpotlight(enabled) {
  if (!initialized) {
    return;
  }
  if (typeof setSpotlight !== 'function') {
    warnStaleWasmOnce();
    return;
  }
  setSpotlight(enabled);
}

function updateSpotlightButtons() {
  spotlightButton.setAttribute('aria-pressed', String(spotlightEnabled));
  spotlightState.textContent = spotlightEnabled ? 'On' : 'Off';
  spotlightOverlay.textContent = `Spotlight: ${spotlightEnabled ? 'On' : 'Off'}`;
  // In lossless modes the spotlight cannot raise anything; disable the
  // controls so the toolbar explains why toggling has no effect during the
  // session.
  const lossless = isLosslessMode(activeDisplayMode);
  const disabled = currentState === 'connected' && lossless;
  spotlightButton.disabled = disabled;
  spotlightOverlay.disabled = disabled;
  // Once connected, reflect what the session has actually shown: a server
  // that has not used JPEG may keep answering losslessly, where the
  // spotlight sharpens nothing. "May" because JPEG only appears with
  // photographic damage.
  const jpegHint = currentState === 'connected' && !displayCapabilities.jpeg
    ? ' This server has not used JPEG yet — the spotlight may have no visible effect on lossless streams.'
    : '';
  spotlightButton.title = SPOTLIGHT_TITLE + jpegHint;
  spotlightOverlay.title = SPOTLIGHT_TITLE + jpegHint;
}

async function toggleSpotlight() {
  spotlightEnabled = !spotlightEnabled;
  applySpotlight(spotlightEnabled);
  if (spotlightEnabled) {
    raiseSpotlightQuality();
  } else {
    restoreSpotlightQuality();
    // The Auto policy resumes after its sticky-pause, unmodified.
  }
  updateSpotlightButtons();
  await chrome.storage.local.set({
    [STORAGE_KEYS.spotlight]: spotlightEnabled
  }).catch(error => {
    console.error('Could not save the spotlight preference:', error);
  });
  setStatus(spotlightEnabled
    ? 'Spotlight enabled: maximum quality while it stays on.'
    : 'Spotlight disabled: back to the display mode quality.');
}

function applyZoom() {
  invalidateCanvasBounds();
  if (canvas.width <= 0 || canvas.height <= 0) {
    return;
  }
  const style = getComputedStyle(viewer);
  const containerWidth = viewer.clientWidth
    - parseFloat(style.paddingLeft)
    - parseFloat(style.paddingRight);
  const containerHeight = viewer.clientHeight
    - parseFloat(style.paddingTop)
    - parseFloat(style.paddingBottom);
  const dimensions = zoomDimensions({
    containerWidth,
    containerHeight,
    canvasWidth: canvas.width,
    canvasHeight: canvas.height,
    zoom
  });
  stage.style.width = `${dimensions.width}px`;
  stage.style.height = `${dimensions.height}px`;
  const label = formatZoom(zoom);
  zoomLevel.textContent = label;
  zoomLevelOverlay.textContent = label;
  const disabled = currentState !== 'connected';
  zoomOutButton.disabled = disabled || zoom <= MIN_ZOOM;
  zoomOutOverlay.disabled = disabled || zoom <= MIN_ZOOM;
  zoomInButton.disabled = disabled || zoom >= MAX_ZOOM;
  zoomInOverlay.disabled = disabled || zoom >= MAX_ZOOM;
  zoomFitButton.disabled = disabled;
  zoomFitOverlay.disabled = disabled;
}

function setZoom(value) {
  zoom = clampZoom(value);
  applyZoom();
}

function zoomBy(direction) {
  setZoom(nextZoom(zoom, direction));
}

function updateClipboardSyncButtons() {
  for (const button of [clipboardSyncButton, clipboardSyncOverlay]) {
    button.setAttribute('aria-pressed', String(clipboardSyncEnabled));
  }
  clipboardSyncState.textContent = clipboardSyncEnabled ? 'On' : 'Off';
  clipboardSyncOverlay.textContent = `Clipboard sync: ${clipboardSyncEnabled ? 'On' : 'Off'}`;
}

function currentSettings() {
  return normalizeSettings({
    host: hostInput.value,
    port: Number(portInput.value),
    authMode: authMode.value,
    username: usernameInput.value,
    secure: secureInput.checked,
    allowSelfSigned: selfSignedInput.checked,
    displayMode: displayModeSelect.value,
    clipboardSync: clipboardSyncEnabled,
    autoFullscreen: autoFullscreenEnabled
  });
}

function selectedProfile() {
  return profiles.find(profile => profile.id === profileSelect.value) ?? null;
}

function activeProfile() {
  return profiles.find(profile => profile.id === activeProfileId) ?? null;
}

function updateMasterStatus() {
  masterStatus.textContent = masterVerifier
    ? 'Master password: configured'
    : 'Master password: not configured';
}

function profileOptionLabel(profile, dirty = false) {
  return `${profile.name}${dirty ? ' (Unsaved)' : ''}`;
}

function updateProfileButtonStates() {
  const connected = currentState === 'connected';
  const active = busy || connected || currentState === 'connecting';
  const selected = selectedProfile();
  const activeProfileValue = activeProfile();
  const selectionIsActive = Boolean(selected && activeProfileValue && selected.id === activeProfileValue.id);
  const dirty = selectionIsActive
    && (!settingsEqual(currentSettings(), baselineSettings) || passwordInput.value !== baselinePassword);

  profileSelect.disabled = active;
  saveProfileButton.disabled = active;
  advancedToggle.disabled = active;
  updateProfileButton.hidden = !selectionIsActive || !dirty;
  updateProfileButton.disabled = active || !dirty;
  deleteProfileButton.hidden = !selectionIsActive;
  deleteProfileButton.disabled = active;
  forgetPasswordButton.disabled = active || !activeProfileValue?.credential;
  if (selectionIsActive && selected) {
    const selectedOption = profileSelect.selectedOptions[0];
    if (selectedOption) {
      selectedOption.textContent = profileOptionLabel(selected, dirty);
    }
  }
}

function updateControls() {
  const connected = currentState === 'connected';
  const active = busy || connected || currentState === 'connecting';
  connectionToggle.textContent = currentState === 'connecting'
    ? 'Cancel'
    : connected
      ? 'Disconnect'
      : 'Connect';
  connectionToggle.classList.toggle('danger', connected || currentState === 'connecting');
  const viewState = {
    busy,
    state: currentState,
    switching: displayModeSwitching
  };
  const displayState = applyDisplayCapabilities(
    displayModeSelect,
    displayModeOverlay,
    displayCapabilities
  );
  if (displayState.changed) {
    activeDisplayMode = displayState.mode;
    scheduleDraftSave();
  }
  const displayDisabled = isDisplayModeDisabled(viewState);
  displayModeSelect.disabled = displayDisabled;
  displayModeOverlay.disabled = displayDisabled;
  fullRefreshButton.disabled = !connected;
  fullRefreshOverlay.disabled = !connected;
  ctrlAltDelButton.disabled = !connected;
  ctrlAltDelOverlay.disabled = !connected;
  pasteButton.disabled = !connected;
  pasteOverlay.disabled = !connected;
  copyButton.disabled = !connected || remoteClipboard.length === 0;
  copyOverlay.disabled = !connected || remoteClipboard.length === 0;
  disconnectOverlay.disabled = !active;
  updateClipboardSyncButtons();
  autoFullscreenButton.setAttribute('aria-pressed', String(autoFullscreenEnabled));
  autoFullscreenState.textContent = autoFullscreenEnabled ? 'On' : 'Off';
  updateSpotlightButtons();
  syncAutoQuality();
  fullscreenButton.disabled = !connected;
  connectionSettings.disabled = active;
  canvas.tabIndex = connected ? 0 : -1;
  canvas.setAttribute('aria-disabled', String(!connected));
  applyZoom();
  renderConnectionInfo();
  updateMasterStatus();
  updateProfileButtonStates();
}

function applySettings(settings, password = '') {
  const normalized = normalizeSettings(settings);
  hostInput.value = normalized.host;
  portInput.value = String(normalized.port);
  authMode.value = normalized.authMode;
  usernameInput.value = normalized.username;
  passwordInput.value = password;
  secureInput.checked = normalized.secure;
  selfSignedInput.checked = normalized.allowSelfSigned;
  syncDisplayModeSelects(displayModeSelect, displayModeOverlay, normalized.displayMode);
  clipboardSyncEnabled = normalized.clipboardSync;
  autoFullscreenEnabled = normalized.autoFullscreen;
  updateAuthFields();
  updateSecurityNote();
  updateControls();
}

function populateProfiles() {
  const selectedId = profileSelect.value;
  profileSelect.replaceChildren(new Option('Manual', ''));
  const sorted = [...profiles].sort((left, right) => left.name.localeCompare(right.name));
  for (const profile of sorted) {
    profileSelect.add(new Option(profileOptionLabel(profile), profile.id));
  }
  const selectedExists = profiles.some(profile => profile.id === selectedId);
  const activeExists = profiles.some(profile => profile.id === activeProfileId);
  profileSelect.value = selectedExists ? selectedId : activeExists ? activeProfileId : '';
  updateProfileButtonStates();
}

async function saveDraftNow() {
  const draftSettings = currentSettings();
  await chrome.storage.local.set({
    [STORAGE_KEYS.draftSettings]: draftSettings
  });
  updateProfileButtonStates();
}

function scheduleDraftSave() {
  updateProfileButtonStates();
  clearTimeout(draftTimer);
  draftTimer = setTimeout(() => {
    chrome.storage.local.set({
      [STORAGE_KEYS.draftSettings]: currentSettings()
    }).catch(error => {
      console.error('Could not save the connection draft:', error);
    });
  }, 200);
}

function openSimpleDialog(dialog) {
  return new Promise(resolve => {
    dialog.returnValue = 'cancel';
    dialog.addEventListener('close', () => resolve(dialog.returnValue), { once: true });
    dialog.showModal();
  });
}

async function openConfirmDialog(message) {
  confirmMessage.textContent = message;
  return openSimpleDialog(confirmDialog);
}

async function openMasterRequiredDialog() {
  return openSimpleDialog(masterRequiredDialog);
}

function openProfileNamePrompt(defaultName = '') {
  return new Promise(resolve => {
    let settled = false;
    const finish = value => {
      if (settled) {
        return;
      }
      settled = true;
      profileNameError.textContent = '';
      profileNameInput.value = '';
      profileNameDialog.close();
      resolve(value);
    };

    profileNameForm.onsubmit = (event) => {
      event.preventDefault();
      const name = profileNameInput.value.trim();
      const error = validateProfileName(name, profiles);
      if (error) {
        profileNameError.textContent = error;
        profileNameInput.select();
        return;
      }
      finish(name);
    };
    profileNameCancel.onclick = () => finish(null);
    profileNameDialog.onclose = () => finish(null);
    profileNameError.textContent = '';
    profileNameInput.value = defaultName;
    profileNameDialog.showModal();
    profileNameInput.focus();
    profileNameInput.select();
  });
}

function positionAdvancedPanel(event) {
  if (event.newState !== 'open' || CSS.supports('position-area', 'bottom span-inline-end')) {
    return;
  }
  const trigger = advancedToggle.getBoundingClientRect();
  const panelWidth = advancedPanel.offsetWidth;
  const panelHeight = advancedPanel.offsetHeight;
  advancedPanel.style.left = `${Math.max(8, Math.min(window.innerWidth - panelWidth - 8, trigger.right - panelWidth))}px`;
  advancedPanel.style.top = `${trigger.bottom + panelHeight + 8 <= window.innerHeight ? trigger.bottom + 6 : trigger.top - panelHeight - 6}px`;
}

function masterVerifierSignature() {
  return masterVerifier ? `${masterVerifier.salt}:${masterVerifier.hash}` : '';
}

async function cacheMasterPassword(password) {
  sessionMasterPassword = password;
  sessionMasterVerifierSignature = masterVerifierSignature();
  await chrome.storage.session.set({
    [SESSION_MASTER_PASSWORD_KEY]: {
      password,
      verifierSignature: sessionMasterVerifierSignature
    }
  });
}

async function clearMasterPasswordSession() {
  sessionMasterPassword = '';
  sessionMasterVerifierSignature = '';
  await chrome.storage.session.remove(SESSION_MASTER_PASSWORD_KEY);
}

async function getMasterPassword() {
  if (!masterVerifier) {
    return null;
  }
  if (sessionMasterPassword && sessionMasterVerifierSignature === masterVerifierSignature()) {
    return sessionMasterPassword;
  }
  const password = await openMasterPasswordPrompt();
  if (password) {
    await cacheMasterPassword(password);
  }
  return password;
}

function openMasterPasswordPrompt() {
  return new Promise(resolve => {
    let settled = false;
    const finish = value => {
      if (settled) {
        return;
      }
      settled = true;
      masterPasswordError.textContent = '';
      masterPasswordInput.value = '';
      masterPasswordDialog.close();
      resolve(value);
    };

    masterPasswordForm.onsubmit = async (event) => {
      event.preventDefault();
      const password = masterPasswordInput.value;
      if (await verifyMasterPassword(password, masterVerifier)) {
        finish(password);
      } else {
        masterPasswordError.textContent = 'Master password is incorrect.';
        masterPasswordInput.select();
      }
    };
    masterPasswordCancel.onclick = () => finish(null);
    masterPasswordDialog.onclose = () => finish(null);
    masterPasswordError.textContent = '';
    masterPasswordInput.value = '';
    masterPasswordDialog.showModal();
    masterPasswordInput.focus();
  });
}

async function openMasterOptions() {
  try {
    await chrome.runtime.openOptionsPage();
    return true;
  } catch {
    try {
      await chrome.tabs.create({
        url: chrome.runtime.getURL('data/options/options.html')
      });
      return true;
    } catch (error) {
      setStatus(`Could not open master password options: ${error}`, true);
      return false;
    }
  }
}

async function resolveCredentialForSave(password, profileId, existingCredential) {
  if (!password) {
    return { credential: existingCredential, cancelled: false };
  }
  if (!masterVerifier) {
    const choice = await openMasterRequiredDialog();
    if (choice === 'options') {
      await saveDraftNow();
      if (await openMasterOptions()) {
        setStatus('Set a master password in extension options, then update the profile to save its password.');
      }
      return { credential: null, cancelled: true };
    }
    if (choice !== 'skip') {
      return { credential: null, cancelled: true };
    }
    return { credential: null, cancelled: false };
  }

  const masterPassword = await getMasterPassword();
  if (!masterPassword) {
    return { credential: null, cancelled: true };
  }
  try {
    return {
      credential: await encryptProfilePassword(password, masterPassword, profileId),
      cancelled: false
    };
  } catch (error) {
    setStatus(`Could not encrypt the profile password: ${error}`, true);
    return { credential: null, cancelled: true };
  }
}

async function loadSelectedProfile() {
  const profile = selectedProfile();
  if (!profile) {
    return;
  }
  const previousId = activeProfileId;
  const previousSettings = currentSettings();
  const previousPassword = passwordInput.value;
  const previousBaselinePassword = baselinePassword;
  const rollback = (message) => {
    activeProfileId = previousId;
    baselinePassword = previousBaselinePassword;
    applySettings(previousSettings, previousPassword);
    profileSelect.value = previousId;
    populateProfiles();
    setStatus(message, true);
  };

  let password = '';
  if (profile.credential) {
    if (!masterVerifier) {
      rollback('This profile has a saved password, but no master password is configured.');
      return;
    }
    const masterPassword = await getMasterPassword();
    if (!masterPassword) {
      rollback('Profile load cancelled.');
      return;
    }
    try {
      password = await decryptProfilePassword(profile.credential, masterPassword, profile.id);
    } catch (error) {
      rollback(`Could not decrypt the saved password: ${error}`);
      return;
    }
  }

  activeProfileId = profile.id;
  baselineSettings = profileSettings(profile);
  baselinePassword = password;
  applySettings(baselineSettings, password);
  populateProfiles();
  await chrome.storage.local.set({
    [STORAGE_KEYS.activeProfileId]: activeProfileId,
    [STORAGE_KEYS.draftSettings]: baselineSettings
  });
  setStatus(`Profile “${profile.name}” loaded.`);
}

async function saveAsNewProfile() {
  if (!form.reportValidity()) {
    return;
  }
  const defaultName = hostInput.value.trim() ? `${hostInput.value.trim()}:${portInput.value}` : '';
  const name = await openProfileNamePrompt(defaultName);
  if (!name) {
    return;
  }
  const settings = currentSettings();
  const settingsError = validateSettings(settings);
  if (settingsError) {
    setStatus(settingsError, true);
    return;
  }

  const id = crypto.randomUUID();
  const password = passwordInput.value;
  const resolved = await resolveCredentialForSave(password, id, null);
  if (resolved.cancelled) {
    return;
  }
  const profile = createProfile({ id, name, settings, credential: resolved.credential });
  profiles.push(profile);
  activeProfileId = id;
  baselineSettings = settings;
  // Keep the password box as-is: the password is only replaced when the
  // user switches profiles.
  baselinePassword = passwordInput.value;
  populateProfiles();
  await chrome.storage.local.set({
    [STORAGE_KEYS.profiles]: profiles,
    [STORAGE_KEYS.activeProfileId]: activeProfileId,
    [STORAGE_KEYS.draftSettings]: baselineSettings
  });
  updateControls();
  setStatus(`Profile “${name}” saved.`);
}

async function updateActiveProfile() {
  const profile = activeProfile();
  if (!profile
      || profileSelect.value !== profile.id
      || (settingsEqual(currentSettings(), baselineSettings) && passwordInput.value === baselinePassword)) {
    return;
  }
  if (!form.reportValidity()) {
    return;
  }
  const settings = currentSettings();
  const settingsError = validateSettings(settings);
  if (settingsError) {
    setStatus(settingsError, true);
    return;
  }

  const resolved = await resolveCredentialForSave(
    passwordInput.value,
    profile.id,
    profile.credential
  );
  if (resolved.cancelled) {
    return;
  }
  const updated = {
    ...profile,
    ...settings,
    credential: resolved.credential,
    updatedAt: Date.now()
  };
  delete updated.quality;
  delete updated.colorMode;
  profiles = profiles.map(item => item.id === profile.id ? updated : item);
  baselineSettings = settings;
  // Keep the password box as-is: the password is only replaced when the
  // user switches profiles.
  baselinePassword = passwordInput.value;
  populateProfiles();
  await chrome.storage.local.set({
    [STORAGE_KEYS.profiles]: profiles,
    [STORAGE_KEYS.draftSettings]: baselineSettings
  });
  updateControls();
  setStatus(`Profile “${profile.name}” updated.`);
}

async function deleteActiveProfile() {
  const profile = activeProfile();
  if (!profile || profileSelect.value !== profile.id) {
    return;
  }
  const choice = await openConfirmDialog(`Delete profile “${profile.name}”? This cannot be undone.`);
  if (choice !== 'confirm') {
    return;
  }
  profiles = profiles.filter(item => item.id !== profile.id);
  activeProfileId = '';
  passwordInput.value = '';
  baselinePassword = '';
  baselineSettings = currentSettings();
  populateProfiles();
  await chrome.storage.local.set({
    [STORAGE_KEYS.profiles]: profiles,
    [STORAGE_KEYS.activeProfileId]: '',
    [STORAGE_KEYS.draftSettings]: baselineSettings
  });
  updateControls();
  setStatus(`Profile “${profile.name}” deleted.`);
}

async function forgetActiveProfilePassword() {
  const profile = activeProfile();
  if (!profile?.credential) {
    return;
  }
  profiles = profiles.map(item => item.id === profile.id ? { ...item, credential: null } : item);
  baselinePassword = '';
  passwordInput.value = '';
  await chrome.storage.local.set({
    [STORAGE_KEYS.profiles]: profiles
  });
  if (advancedPanel.matches(':popover-open')) {
    advancedPanel.hidePopover();
  }
  updateControls();
  setStatus(`Saved password removed from profile “${profile.name}”.`);
}

function setOverlayVisible(visible, focusFirst = false) {
  overlay.classList.toggle('is-visible', visible);
  overlay.inert = !visible;
  overlay.setAttribute('aria-hidden', String(!visible));
  minibarHandle.setAttribute('aria-expanded', String(visible));
  if (visible && focusFirst) {
    overlay.querySelector('button:not(:disabled), select:not(:disabled)')?.focus();
  }
}

function scheduleOverlayHide() {
  clearTimeout(overlayTimer);
  overlayTimer = setTimeout(() => {
    if (!overlay.matches(':hover')
        && !minibarHandle.matches(':hover')
        && !overlay.contains(document.activeElement)
        && document.activeElement !== minibarHandle) {
      setOverlayVisible(false);
    }
  }, 1800);
}

function showOverlay(focusFirst = false) {
  if (document.fullscreenElement !== viewer) {
    return;
  }
  clearTimeout(overlayTimer);
  setOverlayVisible(true, focusFirst);
  scheduleOverlayHide();
}

async function enterFullscreen() {
  if (document.fullscreenElement === viewer) {
    return true;
  }
  try {
    await viewer.requestFullscreen();
    return true;
  } catch (error) {
    setStatus(`Could not enter fullscreen: ${error}`, true);
    return false;
  }
}

async function exitViewerFullscreen() {
  if (document.fullscreenElement === viewer) {
    try {
      await document.exitFullscreen();
    } catch (error) {
      setStatus(`Could not exit fullscreen: ${error}`, true);
    }
  }
}

function enqueueClipboardWrite(text) {
  const write = clipboardWriteQueue.then(() => navigator.clipboard.writeText(text));
  clipboardWriteQueue = write.catch(() => {});
  return write;
}

async function copyRemoteClipboard(text, automatic = false) {
  try {
    await enqueueClipboardWrite(text);
    setStatus(automatic ? 'Remote clipboard synced locally.' : 'Remote clipboard copied locally.');
    return true;
  } catch (error) {
    debugLog('clipboard', `clipboard write failed: ${error}`);
  }
  // Chromium refuses clipboard writes from an unfocused document even with
  // the clipboardWrite permission. The tab may have merely lost focus inside
  // the same browser window, so refocus and try once more before giving up.
  try {
    window.focus();
    await navigator.clipboard.writeText(text);
    setStatus(automatic ? 'Remote clipboard synced locally.' : 'Remote clipboard copied locally.');
    return true;
  } catch (retryError) {
    debugLog('clipboard', `clipboard write retry failed: ${retryError}`);
    setStatus(automatic
      ? 'Remote clipboard changed but the page lost focus. Click the page, then use Copy remote clipboard.'
      : 'Could not copy — click the page first, then try again.', true);
    return false;
  }
}

function updateAuthFields() {
  const ard = authMode.value === 'ard';
  usernameField.hidden = !ard;
  usernameInput.required = ard;
  if (!ard) {
    usernameInput.setCustomValidity('');
  }
}

function updateSecurityNote() {
  const secure = secureInput.checked;
  selfSignedInput.disabled = !secure;
  securityNote.classList.toggle('safe', secure);
  securityNote.textContent = secure
    ? 'TLS wraps the VNC connection before the RFB handshake. Certificate verification stays enabled unless explicitly overridden.'
    : 'Plain VNC sends credentials and screen contents without transport encryption. Use TLS when the server supports it.';
}

function detachBridge() {
  if (bridge) {
    bridge.detach();
    bridge = null;
  }
}

// --- Bridge setup -----------------------------------------------------------
// The dialog is the only place that changes the bridge choice. A locked
// dialog (opened on startup or after a failed connect) cannot be dismissed
// until the local probe succeeds or a remote URL is verified, so the client
// can never be left without a usable transport.

const BRIDGE_EXTENSION_ORIGIN = chrome.runtime.getURL('').slice(0, -1);
nativeExtensionOrigin.textContent = BRIDGE_EXTENSION_ORIGIN;
remoteExtensionOrigin.textContent = BRIDGE_EXTENSION_ORIGIN;

function updateBridgeButton() {
  bridgeSetupButton.textContent = bridgeMode === BRIDGE_MODES.remote
    ? 'Bridge: Remote'
    : 'Bridge: Local';
}

function setNativeStatus(message, kind = '') {
  nativeStatus.textContent = message;
  nativeStatus.classList.toggle('success', kind === 'success');
  nativeStatus.classList.toggle('error', kind === 'error');
}

function setRemoteStatus(message, kind = '') {
  remoteStatus.textContent = message;
  remoteStatus.classList.toggle('success', kind === 'success');
  remoteStatus.classList.toggle('error', kind === 'error');
}

function selectBridgeTab(tab) {
  const remote = tab === 'remote';
  bridgeTabNative.setAttribute('aria-selected', String(!remote));
  bridgeTabRemote.setAttribute('aria-selected', String(remote));
  bridgePanelNative.hidden = remote;
  bridgePanelRemote.hidden = !remote;
  if (remote) {
    remoteBridgeUrlInput.focus();
  }
  else if (!nativeProbed) {
    void checkNativeClient();
  }
}

// Full readiness probe: boot the actual ws bridge in the native sandbox and
// wait for its connected push. Only that proves the VNC transport works.
async function checkNativeClient() {
  if (nativeChecking) {
    return;
  }
  nativeChecking = true;
  nativeProbed = true;
  nativeReady = false;
  nativeContinueButton.disabled = true;
  nativeCheckButton.disabled = true;
  nativeInstallSteps.hidden = true;
  setNativeStatus('Checking native client…');
  try {
    const result = await detectWsTlsBridge();
    if (result.installed) {
      nativeReady = true;
      bridgeMethodReady = true;
      // The lock exists only until a method is usable: a successful probe is
      // that moment, so dismissal no longer needs the Continue click.
      bridgeSetupLocked = false;
      bridgeCloseButton.hidden = false;
      setNativeStatus('Native client is ready.', 'success');
      nativeContinueButton.disabled = false;
    }
    else {
      setNativeStatus(`Native client is not available. ${result.error || ''}`.trim(), 'error');
      nativeInstallSteps.hidden = false;
    }
  }
  finally {
    nativeChecking = false;
    nativeCheckButton.disabled = false;
  }
}

// One dial-protocol probe against a remote bridge: open the socket, send the
// dummy open request and accept any protocol answer. A speaking bridge replies
// {op:'ready'} or {op:'error'} even for a dial that cannot succeed. The socket
// is closed on every path.
function probeRemoteBridge(url, cap = 5000) {
  return new Promise((resolve, reject) => {
    let socket;
    try {
      socket = new WebSocket(url);
    }
    catch (error) {
      reject(error);
      return;
    }
    let done = false;
    let timer = null;
    const finish = (fn, value) => {
      if (done) {
        return;
      }
      done = true;
      clearTimeout(timer);
      try {
        socket.close();
      }
      catch {
        // the socket already died on its own
      }
      fn(value);
    };
    timer = setTimeout(() => finish(() => reject(new Error('Connection timed out'))), cap);
    socket.onopen = () => {
      try {
        socket.send(JSON.stringify({op: 'open', host: 'localhost', port: 1, secure: false}));
      }
      catch (error) {
        finish(() => reject(error));
      }
    };
    socket.onmessage = (event) => {
      let result = {op: 'unknown'};
      try {
        result = JSON.parse(event.data);
      }
      catch {
        // not JSON: the caller reports it as an unexpected format
      }
      finish(() => resolve(result));
    };
    socket.onclose = () => finish(() => reject(new Error('Connection closed before the bridge answered')));
    socket.onerror = () => finish(() => reject(new Error('Cannot connect to the bridge')));
  });
}

// The permission request must run inside the button click, so this is only
// called from the Allow & verify handler.
async function verifyRemoteBridge() {
  const parsed = parseBridgeUrl(remoteBridgeUrlInput.value);
  if (!parsed) {
    setRemoteStatus('Enter a valid ws:// or wss:// URL.', 'error');
    return;
  }
  remoteVerifyButton.disabled = true;
  remoteContinueButton.disabled = true;
  try {
    setRemoteStatus(`Requesting access to ${parsed.origin}…`);
    const granted = await chrome.permissions.request({origins: [parsed.pattern]});
    if (!granted) {
      setRemoteStatus(`Permission for ${parsed.origin} was denied.`, 'error');
      return;
    }
    setRemoteStatus('Checking the bridge…');
    const result = await probeRemoteBridge(parsed.url);
    if (result.op !== 'ready' && result.op !== 'error') {
      setRemoteStatus('The bridge replied with an unexpected message.', 'error');
      return;
    }
    remoteBridgeUrl = parsed.url;
    await chrome.storage.local.set({[BRIDGE_STORAGE_KEYS.remoteUrl]: remoteBridgeUrl});
    setRemoteStatus(result.op === 'error'
      ? 'Bridge is working — it refused the dummy dial, as expected.'
      : 'Bridge is working.', 'success');
    remoteContinueButton.disabled = false;
    bridgeMethodReady = true;
    bridgeSetupLocked = false;
    bridgeCloseButton.hidden = false;
  }
  catch (error) {
    setRemoteStatus(`Bridge check failed: ${error?.message || error}`, 'error');
  }
  finally {
    remoteVerifyButton.disabled = false;
  }
}

async function continueWithNative() {
  if (!nativeReady) {
    return;
  }
  bridgeMode = BRIDGE_MODES.native;
  await chrome.storage.local.set({[BRIDGE_STORAGE_KEYS.mode]: bridgeMode});
  updateBridgeButton();
  // A working method releases the startup lock: this Continue is the
  // dismissal the lock was waiting for.
  bridgeSetupLocked = false;
  closeBridgeSetup();
}

async function continueWithRemote() {
  const parsed = parseBridgeUrl(remoteBridgeUrl);
  if (!parsed || remoteContinueButton.disabled) {
    return;
  }
  bridgeMode = BRIDGE_MODES.remote;
  await chrome.storage.local.set({
    [BRIDGE_STORAGE_KEYS.mode]: bridgeMode,
    [BRIDGE_STORAGE_KEYS.remoteUrl]: parsed.url
  });
  remoteBridgeUrl = parsed.url;
  updateBridgeButton();
  bridgeSetupLocked = false;
  closeBridgeSetup();
}

function closeBridgeSetup() {
  if (!bridgeSetupLocked && bridgeSetupDialog.open) {
    bridgeSetupDialog.close();
  }
}

function openBridgeSetup({tab = 'native', locked = false} = {}) {
  bridgeSetupLocked = locked;
  bridgeCloseButton.hidden = locked;
  nativeProbed = false;
  remoteBridgeUrlInput.value = remoteBridgeUrl;
  remoteContinueButton.disabled = true;
  if (!bridgeSetupDialog.open) {
    try {
      bridgeSetupDialog.showModal();
    }
    catch (error) {
      console.error('Could not open the bridge setup dialog:', error);
      return;
    }
  }
  selectBridgeTab(tab === 'remote' ? 'remote' : 'native');
}

// Resolves the WebSocket endpoint the WASM client should dial. Native mode
// boots the sandbox bridge; remote mode uses the stored URL once its origin
// permission is granted.
async function acquireBridge(options) {
  await bridgeConfigReady;
  if (bridgeMode === BRIDGE_MODES.remote) {
    const parsed = parseBridgeUrl(remoteBridgeUrl);
    if (!parsed) {
      throw new Error('No remote bridge is configured. Choose a connection method in the bridge setup.');
    }
    const granted = await chrome.permissions.contains({origins: [parsed.pattern]})
      .catch(() => false);
    if (!granted) {
      throw new Error(`Access to ${parsed.origin} was not granted. Choose a connection method in the bridge setup.`);
    }
    debugLog('bridge', `using remote bridge ${parsed.origin}`);
    return {url: parsed.url, detach() {}};
  }
  return startWsTlsBridge(options);
}

bridgeSetupButton.addEventListener('click', () => {
  openBridgeSetup({
    tab: bridgeMode === BRIDGE_MODES.remote ? 'remote' : 'native',
    // With no proven method yet the dialog is a blocker here too: it can be
    // left only after the probe succeeds or the remote URL verifies.
    locked: !bridgeMethodReady
  });
});
bridgeTabNative.addEventListener('click', () => selectBridgeTab('native'));
bridgeTabRemote.addEventListener('click', () => selectBridgeTab('remote'));
nativeCheckButton.addEventListener('click', () => void checkNativeClient());
nativeContinueButton.addEventListener('click', () => void continueWithNative());
remoteVerifyButton.addEventListener('click', () => void verifyRemoteBridge());
remoteContinueButton.addEventListener('click', () => void continueWithRemote());
bridgeCloseButton.addEventListener('click', closeBridgeSetup);
remoteBridgeUrlInput.addEventListener('input', () => {
  remoteContinueButton.disabled = true;
  setRemoteStatus('');
});
remoteBridgeUrlInput.addEventListener('keydown', (event) => {
  if (event.key === 'Enter') {
    event.preventDefault();
    void verifyRemoteBridge();
  }
});
bridgeSetupDialog.addEventListener('cancel', (event) => {
  if (bridgeSetupLocked) {
    event.preventDefault();
  }
});

function resetCanvas() {
  canvas.width = DEFAULT_CANVAS_WIDTH;
  canvas.height = DEFAULT_CANVAS_HEIGHT;
  const context = canvas.getContext('2d');
  if (context) {
    context.setTransform(1, 0, 0, 1, 0, 0);
    context.clearRect(0, 0, DEFAULT_CANVAS_WIDTH, DEFAULT_CANVAS_HEIGHT);
    context.fillStyle = '#000000';
    context.fillRect(0, 0, DEFAULT_CANVAS_WIDTH, DEFAULT_CANVAS_HEIGHT);
  }
  viewer.scrollLeft = 0;
  viewer.scrollTop = 0;
  invalidateCanvasBounds();
  canvas.style.setProperty('cursor', 'default');
}

function resetSessionUi() {
  currentState = 'disconnected';
  displayModeSwitching = false;
  activeDisplayMode = DEFAULT_DISPLAY_MODE;
  displayCapabilities = createDefaultDisplayCapabilities();
  preSpotlightQuality = null;
  resetCanvas();
  zoom = 1;
  applyZoom();
  remoteClipboard = '';
  remoteClipboardUtf8 = false;
  lastSyncedClipboard = '';
  clipboardBaselineText = null;
  clipboardBaselineReceived = false;
  remoteInputSent = false;
  localClipboardBaseline = null;
  serverName = '';
  resetInputDelivery();
  updateControls();
}

async function ensureWasm() {
  if (!wasmPromise) {
    wasmPromise = init({
      module_or_path: new URL('../../pkg/rust_vnc_client_bg.wasm', import.meta.url)
    });
  }
  await wasmPromise;
  initialized = true;
  applyDebugLogging();
}

form.addEventListener('submit', async (event) => {
  event.preventDefault();
  updateAuthFields();
  if (!form.reportValidity() || busy) {
    return;
  }

  const currentAttempt = ++attempt;
  const host = hostInput.value.trim();
  const port = Number(portInput.value);
  const ard = authMode.value === 'ard';
  const username = usernameInput.value;
  const password = passwordInput.value;
  const secure = secureInput.checked;
  const allowSelfSigned = selfSignedInput.checked;
  const display = displayModeSelect.value;
  const token = crypto.randomUUID();
  const selected = selectedProfile();

  busy = true;
  currentState = 'connecting';
  sessionEndpoint = {
    host,
    port,
    secure,
    profileName: selected ? selected.name : ''
  };
  speedSample = null;
  setStatus(bridgeMode === BRIDGE_MODES.remote
    ? 'Connecting through the remote bridge…'
    : 'Starting the native bridge…');
  updateControls();
  if (autoFullscreenEnabled) {
    void enterFullscreen();
  }

  try {
    await chrome.storage.local.set({
      [STORAGE_KEYS.draftSettings]: currentSettings()
    });

    try {
      bridge = await acquireBridge({
        token,
        allowedOrigins: [BRIDGE_EXTENSION_ORIGIN],
        debug: debugLoggingEnabled,
        onEvent: (message) => {
          if (currentAttempt !== attempt) {
            return;
          }
          if (message.kind === 'down') {
            setStatus(`Native bridge stopped: ${message.message}`, true);
            if (initialized) {
              disconnect();
            }
            detachBridge();
          }
          else if (message.kind === 'stats') {
            handleBridgeStats(message);
          }
          else if (message.kind === 'log') {
            debugLog('bridge', message.message);
          }
        }
      });
    }
    catch (error) {
      // A bridge that cannot be reached is a setup problem, not a VNC
      // problem: surface the dialog and keep it blocking until fixed.
      openBridgeSetup({
        tab: bridgeMode === BRIDGE_MODES.remote ? 'remote' : 'native',
        locked: true
      });
      throw error;
    }

    if (currentAttempt !== attempt) {
      detachBridge();
      return;
    }

    setStatus('Connecting to the VNC server…');
    await ensureWasm();
    await connect(
      bridge.url,
      host,
      port,
      secure,
      allowSelfSigned,
      display,
      ard,
      username,
      password
    );
  } catch (error) {
    detachBridge();
    if (initialized) {
      disconnect();
    }
    await exitViewerFullscreen();
    resetSessionUi();
    setStatus(error instanceof Error ? error.message : String(error), true);
  } finally {
    if (currentAttempt === attempt) {
      busy = false;
      updateControls();
    }
  }
});

async function disconnectSession() {
  attempt += 1;
  busy = false;
  if (initialized) {
    disconnect();
  }
  detachBridge();
  await exitViewerFullscreen();
  resetSessionUi();
  setStatus('Disconnected');
}

connectionToggle.addEventListener('click', () => {
  const active = busy || currentState === 'connected' || currentState === 'connecting';
  if (active) {
    void disconnectSession();
  } else {
    form.requestSubmit();
  }
});
disconnectOverlay.addEventListener('click', disconnectSession);

window.addEventListener('vnc-state', async (event) => {
  currentState = event.detail;
  if (currentState === 'disconnected') {
    busy = false;
    detachBridge();
    await exitViewerFullscreen();
    resetSessionUi();
  }
  if (currentState === 'connected') {
    activeDisplayMode = normalizeDisplayMode(displayModeSelect.value);
    speedSample = null;
    setStatus(serverName ? `Connected to ${serverName}` : 'Connected');
    applySpotlight(spotlightEnabled);
    if (spotlightEnabled) {
      raiseSpotlightQuality();
    }
    canvas.focus();
  } else if (currentState === 'connecting') {
    setStatus('Connecting…');
  } else {
    setStatus('Disconnected');
  }
  updateControls();
});

window.addEventListener('vnc-server-name', (event) => {
  serverName = event.detail;
  if (currentState === 'connected') {
    setStatus(serverName ? `Connected to ${serverName}` : 'Connected');
    renderConnectionInfo();
  }
});

window.addEventListener('vnc-display-mode', (event) => {
  const previousMode = displayModeSelect.value;
  displayModeSwitching = false;
  activeDisplayMode = normalizeDisplayMode(event.detail);
  syncDisplayModeSelects(displayModeSelect, displayModeOverlay, activeDisplayMode);
  if (displayModeSelect.value !== previousMode) {
    scheduleDraftSave();
  }
  // A display mode change rewrote the encoding list, so the negotiated
  // quality hint is back at the mode's base level: rebuild the Auto policy
  // around it instead of trusting a stale tracked level.
  autoQualityKey = '';
  updateControls();
  // The sticky spotlight re-raises after the mode's base quality lands.
  if (spotlightEnabled) {
    raiseSpotlightQuality();
  }
  setStatus(`${displayModeLabel(activeDisplayMode)} mode active.`);
});

window.addEventListener('vnc-display-capabilities', (event) => {
  displayCapabilities = normalizeDisplayCapabilities(event.detail);
  const wasFrozen = autoQualityFrozen;
  autoQualityFrozen = !displayCapabilities.jpeg;
  if (wasFrozen && !autoQualityFrozen) {
    // First JPEG sighting: resume the Auto policy from a fresh state so
    // stale streaks or cooldowns do not fire immediately.
    autoQualityKey = '';
  }
  updateControls();
});

window.addEventListener('vnc-display-warning', (event) => {
  setStatus(event.detail, true);
});

window.addEventListener('vnc-display-hint', (event) => {
  // Hints are informational: plain status styling, never error red.
  setStatus(event.detail);
});

window.addEventListener('vnc-display-switching', (event) => {
  displayModeSwitching = Boolean(event.detail);
  updateControls();
});

window.addEventListener('vnc-quality-level', (event) => {
  // The WASM client confirms the level it actually applied; keep the policy
  // in step even if a request was skipped. Sticky spotlight raises are
  // outside the policy and must not corrupt its tracked level.
  if (autoQuality && !spotlightEnabled) {
    autoQuality.level = event.detail;
  }
  setStatus(spotlightEnabled
    ? `Spotlight quality set to level ${event.detail}.`
    : `Auto quality adapted to level ${event.detail}.`);
});

window.addEventListener('vnc-error', (event) => {
  const wasSwitching = displayModeSwitching;
  displayModeSwitching = false;
  if (wasSwitching) {
    syncDisplayModeSelects(displayModeSelect, displayModeOverlay, activeDisplayMode);
    scheduleDraftSave();
  }
  updateControls();
  setStatus(event.detail, true);
});

window.addEventListener('vnc-clipboard', async (event) => {
  remoteClipboard = event.detail;
  updateControls();
  if (!remoteClipboard) {
    setStatus('Remote clipboard cleared.');
    return;
  }
  debugLog('clipboard', `remote clipboard update: ${remoteClipboard.length} characters`);
  if (!clipboardSyncEnabled) {
    setStatus('Remote clipboard updated. Use “Copy remote clipboard” to copy it locally.');
    return;
  }
  // The session's first server push is often a stale re-send of the
  // selection the server already held before this connect — but only when
  // the user has not interacted with the remote yet. After input was sent,
  // a push is a deliberate copy and syncs right away.
  if (!clipboardBaselineReceived) {
    clipboardBaselineReceived = true;
    if (!remoteInputSent) {
      clipboardBaselineText = remoteClipboard;
      lastSyncedClipboard = remoteClipboard;
      debugLog('clipboard', `auto-sync: baseline of ${remoteClipboard.length} characters stored; local clipboard left untouched`);
      setStatus('Remote clipboard received. Auto-sync will write further changes to it.');
      return;
    }
  }
  // Servers re-send identical selections on ownership churn; rewriting the
  // same text over newer local content would only undo the user's work.
  if (remoteClipboard === lastSyncedClipboard || remoteClipboard === clipboardBaselineText) {
    debugLog('clipboard', 'auto-sync: text already synced; write skipped');
    return;
  }
  if (await copyRemoteClipboard(remoteClipboard, true)) {
    lastSyncedClipboard = remoteClipboard;
  }
});

window.addEventListener('vnc-clipboard-encoding', (event) => {
  remoteClipboardUtf8 = event.detail === 'utf8';
  if (remoteClipboardUtf8) {
    debugLog('clipboard', 'The server supports the extended clipboard; paste sends UTF-8.');
  }
});

window.addEventListener('vnc-bell', () => {
  setStatus('Remote bell received.');
});

window.addEventListener('beforeunload', () => {
  attempt += 1;
  if (initialized) {
    disconnect();
  }
  detachBridge();
});

authMode.addEventListener('change', updateAuthFields);
secureInput.addEventListener('change', updateSecurityNote);
form.addEventListener('input', scheduleDraftSave);
form.addEventListener('change', scheduleDraftSave);
saveProfileButton.addEventListener('click', saveAsNewProfile);
updateProfileButton.addEventListener('click', updateActiveProfile);
deleteProfileButton.addEventListener('click', deleteActiveProfile);
forgetPasswordButton.addEventListener('click', forgetActiveProfilePassword);
debugLoggingInput.addEventListener('change', () => {
  debugLoggingEnabled = debugLoggingInput.checked;
  applyDebugLogging();
  chrome.storage.local.set({
    [STORAGE_KEYS.debugLogging]: debugLoggingEnabled
  }).catch(error => {
    console.error('Could not save the debug logging preference:', error);
  });
  setStatus(debugLoggingEnabled
    ? 'Debug logging enabled. Console diagnostics flow from the next connection.'
    : 'Debug logging disabled.');
});
profileSelect.addEventListener('change', async () => {
  if (profileSelect.value) {
    await loadSelectedProfile();
    return;
  }
  activeProfileId = '';
  baselineSettings = currentSettings();
  baselinePassword = passwordInput.value;
  populateProfiles();
  await chrome.storage.local.set({
    [STORAGE_KEYS.activeProfileId]: '',
    [STORAGE_KEYS.draftSettings]: baselineSettings
  });
  updateControls();
  setStatus('Manual connection mode.');
});
passwordToggle.addEventListener('click', () => {
  const show = passwordInput.type === 'password';
  passwordInput.type = show ? 'text' : 'password';
  passwordToggle.setAttribute('aria-pressed', String(show));
  passwordToggle.setAttribute('aria-label', show ? 'Hide password' : 'Show password');
  passwordToggle.textContent = show ? 'Hide' : 'Show';
});
advancedPanel.addEventListener('toggle', positionAdvancedPanel);
masterStatus.addEventListener('click', () => {
  void openMasterOptions();
});

chrome.storage.onChanged.addListener((changes, areaName) => {
  if (areaName === 'session' && changes[SESSION_MASTER_PASSWORD_KEY]) {
    const cached = changes[SESSION_MASTER_PASSWORD_KEY].newValue;
    sessionMasterPassword = cached?.password ?? '';
    sessionMasterVerifierSignature = cached?.verifierSignature ?? '';
    return;
  }
  if (areaName !== 'local') {
    return;
  }
  if (changes[STORAGE_KEYS.masterPasswordVerifier]) {
    masterVerifier = changes[STORAGE_KEYS.masterPasswordVerifier].newValue ?? null;
    sessionMasterPassword = '';
    sessionMasterVerifierSignature = '';
    chrome.storage.session.remove(SESSION_MASTER_PASSWORD_KEY).catch(() => {});
    if (!masterVerifier) {
      passwordInput.value = '';
    }
    updateMasterStatus();
  }
  if (changes[STORAGE_KEYS.profiles]) {
    profiles = Array.isArray(changes[STORAGE_KEYS.profiles].newValue)
      ? changes[STORAGE_KEYS.profiles].newValue
      : [];
    populateProfiles();
    updateControls();
  }
});

function changeDisplayMode(event) {
  const mode = syncDisplayModeSelects(
    displayModeSelect,
    displayModeOverlay,
    event.currentTarget.value
  );
  scheduleDraftSave();
  if (currentState !== 'connected') {
    updateControls();
    setStatus(`${displayModeLabel(mode)} selected. It will apply on the next connection.`);
    return;
  }

  displayModeSwitching = true;
  updateControls();
  setStatus(`Switching to ${displayModeLabel(mode)}…`);
  try {
    setDisplayMode(mode);
  } catch (error) {
    displayModeSwitching = false;
    syncDisplayModeSelects(displayModeSelect, displayModeOverlay, activeDisplayMode);
    scheduleDraftSave();
    updateControls();
    setStatus(`Could not change display mode: ${error}`, true);
  }
}

displayModeSelect.addEventListener('change', changeDisplayMode);
displayModeOverlay.addEventListener('change', changeDisplayMode);

function requestFullRefresh() {
  try {
    fullRefresh();
  } catch (error) {
    setStatus(String(error), true);
  }
}

// The Ctrl+Alt+Del sequence is queued one key event at a time on the ordered
// input chain (see Reliable input delivery below): every event is retried
// until the core accepts it, so a full queue can never tear the sequence and
// leave a modifier latched at the server.
function sendCtrlAltDelete() {
  for (const [keysym, down] of CTRL_ALT_DEL_KEY_EVENTS) {
    queueKeyEvent(keysym, down);
  }
}

async function pasteLocalClipboard() {
  let text;
  try {
    text = await navigator.clipboard.readText();
  } catch (error) {
    setStatus(`Could not read the local clipboard: ${error}`, true);
    return;
  }
  try {
    const prepared = preparePasteText(text, remoteClipboardUtf8);
    if (remoteClipboardUtf8) {
      pasteClipboard(prepared.text);
    } else {
      // The Latin-1 path is the text plus a Ctrl+V pair; all of it travels
      // the ordered input chain so a full queue can never tear it apart.
      queueClipboardText(prepared.text);
      for (const [keysym, down] of PASTE_KEY_EVENTS) {
        queueKeyEvent(keysym, down);
      }
    }
    setStatus(prepared.note ?? 'Clipboard sent and Ctrl+V pressed on the remote desktop.');
  } catch (error) {
    setStatus(`Could not paste the clipboard: ${error}`, true);
  }
}

fullRefreshButton.addEventListener('click', requestFullRefresh);
fullRefreshOverlay.addEventListener('click', requestFullRefresh);
ctrlAltDelButton.addEventListener('click', sendCtrlAltDelete);
ctrlAltDelOverlay.addEventListener('click', sendCtrlAltDelete);
pasteButton.addEventListener('click', pasteLocalClipboard);
pasteOverlay.addEventListener('click', pasteLocalClipboard);

// --- Bidirectional clipboard sync -------------------------------------------
// While Auto-sync is on, local clipboard changes are pushed to the remote
// desktop: on extended-clipboard servers the text is announced and delivered
// when the remote side reads the clipboard, on Latin-1 servers it is sent
// immediately. Chrome only allows clipboard reads on a focused document, so
// copies made in other apps are picked up on the next focus or poll.

const CLIPBOARD_POLL_MS = 1000;

async function pushLocalClipboard(text) {
  try {
    const prepared = preparePasteText(text, remoteClipboardUtf8);
    sendClipboard(prepared.text);
    // An echo back would be content the local clipboard already holds.
    lastSyncedClipboard = prepared.text;
    setStatus(prepared.note ?? 'Clipboard synced to the remote desktop.');
    debugLog('clipboard', `local clipboard pushed: ${prepared.text.length} characters`);
  } catch (error) {
    debugLog('clipboard', `local clipboard push failed: ${error}`);
    setStatus(`Could not sync the local clipboard: ${error}`, true);
  }
}

async function pollLocalClipboard() {
  if (!clipboardSyncEnabled || !canSendRemoteInput()) {
    return;
  }
  let text;
  try {
    text = await navigator.clipboard.readText();
  } catch {
    // Unfocused documents may not read the clipboard; the next tick retries.
    return;
  }
  if (localClipboardBaseline === null) {
    // First observation of a session: establish the baseline without
    // pushing, so connecting cannot overwrite the remote clipboard with
    // stale local content.
    localClipboardBaseline = text;
    debugLog('clipboard', `local clipboard baseline: ${text.length} characters`);
    return;
  }
  if (text === localClipboardBaseline) {
    return;
  }
  localClipboardBaseline = text;
  // An empty read is usually a non-text clipboard entry (a file or image);
  // it must not clear the remote text.
  if (!text) {
    return;
  }
  // Content that came from the remote (or was just pushed) is already on the
  // remote desktop; pushing it back would only loop.
  if (text === lastSyncedClipboard) {
    debugLog('clipboard', 'local clipboard push skipped: content already synced');
    return;
  }
  await pushLocalClipboard(text);
}

setInterval(pollLocalClipboard, CLIPBOARD_POLL_MS);
window.addEventListener('focus', pollLocalClipboard);
copyButton.addEventListener('click', async () => {
  if (await copyRemoteClipboard(remoteClipboard)) {
    lastSyncedClipboard = remoteClipboard;
    clipboardBaselineReceived = true;
  }
});
copyOverlay.addEventListener('click', async () => {
  if (await copyRemoteClipboard(remoteClipboard)) {
    lastSyncedClipboard = remoteClipboard;
    clipboardBaselineReceived = true;
  }
});

async function toggleClipboardSync() {
  clipboardSyncEnabled = !clipboardSyncEnabled;
  updateControls();
  scheduleDraftSave();
  if (clipboardSyncEnabled && remoteClipboard) {
    // Enabling sync explicitly pushes the remote clipboard the user can
    // already see, so it counts as an established sync right away.
    if (await copyRemoteClipboard(remoteClipboard, true)) {
      lastSyncedClipboard = remoteClipboard;
      clipboardBaselineReceived = true;
    }
  } else {
    setStatus(clipboardSyncEnabled
      ? 'Automatic clipboard sync enabled.'
      : 'Automatic clipboard sync disabled.');
  }
}

clipboardSyncButton.addEventListener('click', toggleClipboardSync);
clipboardSyncOverlay.addEventListener('click', toggleClipboardSync);
spotlightButton.addEventListener('click', toggleSpotlight);
spotlightOverlay.addEventListener('click', toggleSpotlight);

async function toggleFullscreen() {
  if (document.fullscreenElement === viewer) {
    await exitViewerFullscreen();
  } else {
    await enterFullscreen();
  }
}

async function toggleAutoFullscreen() {
  autoFullscreenEnabled = !autoFullscreenEnabled;
  updateControls();
  scheduleDraftSave();
  if (autoFullscreenEnabled && currentState === 'connected') {
    await enterFullscreen();
  } else {
    setStatus(autoFullscreenEnabled
      ? 'Automatic fullscreen enabled for the next connection.'
      : 'Automatic fullscreen disabled.');
  }
}

fullscreenButton.addEventListener('click', toggleFullscreen);
autoFullscreenButton.addEventListener('click', toggleAutoFullscreen);
exitFullscreenButton.addEventListener('click', exitViewerFullscreen);
zoomOutButton.addEventListener('click', () => zoomBy(-1));
zoomOutOverlay.addEventListener('click', () => zoomBy(-1));
zoomInButton.addEventListener('click', () => zoomBy(1));
zoomInOverlay.addEventListener('click', () => zoomBy(1));
zoomFitButton.addEventListener('click', () => setZoom(1));
zoomFitOverlay.addEventListener('click', () => setZoom(1));

const zoomObserver = new ResizeObserver(() => applyZoom());
zoomObserver.observe(viewer);
zoomObserver.observe(canvas);

minibarHandle.addEventListener('pointerenter', () => showOverlay());
minibarHandle.addEventListener('focus', () => showOverlay());
minibarHandle.addEventListener('click', () => showOverlay(true));
overlay.addEventListener('pointerenter', () => {
  clearTimeout(overlayTimer);
  setOverlayVisible(true);
});
overlay.addEventListener('pointerleave', scheduleOverlayHide);
overlay.addEventListener('focusin', () => showOverlay());
overlay.addEventListener('focusout', scheduleOverlayHide);

document.addEventListener('fullscreenchange', () => {
  if (document.fullscreenElement === viewer) {
    setOverlayVisible(false);
  } else {
    clearTimeout(overlayTimer);
    setOverlayVisible(false);
  }
  applyZoom();
});

document.addEventListener('keydown', (event) => {
  if (event.code === 'F9' && document.fullscreenElement === viewer) {
    event.preventDefault();
    const visible = overlay.classList.contains('is-visible');
    if (visible) {
      setOverlayVisible(false);
      minibarHandle.focus();
    } else {
      showOverlay(true);
    }
    return;
  }
  if (event.code === 'Escape'
      && document.fullscreenElement === viewer
      && overlay.contains(document.activeElement)) {
    event.preventDefault();
    setOverlayVisible(false);
    minibarHandle.focus();
  }
});

// The remote-coordinate conversion runs on every pointer event; a live
// getBoundingClientRect() per event forces a layout pass each time. The
// bounds only change when the viewer's box, the stage size, the scroll
// position, or the fullscreen state changes, all of which invalidate the
// cache explicitly (applyZoom covers resize/zoom/fullscreen, a scroll
// listener covers panning). The click-grade handlers below also invalidate
// before use, so a missed layout change can never land a click on the wrong
// remote pixel — the hot pointermove path keeps reading the cache.
let canvasBoundsCache = null;

function invalidateCanvasBounds() {
  canvasBoundsCache = null;
}

function canvasContentBounds() {
  if (!canvasBoundsCache) {
    canvasBoundsCache = canvas.getBoundingClientRect();
  }
  return canvasBoundsCache;
}

function remoteCoordinates(event) {
  const bounds = canvasContentBounds();
  if (bounds.width <= 0 || bounds.height <= 0 || canvas.width === 0 || canvas.height === 0) {
    return null;
  }
  if (event.clientX < bounds.left || event.clientX >= bounds.left + bounds.width
      || event.clientY < bounds.top || event.clientY >= bounds.top + bounds.height) {
    return null;
  }
  const x = Math.floor((event.clientX - bounds.left) * canvas.width / bounds.width);
  const y = Math.floor((event.clientY - bounds.top) * canvas.height / bounds.height);
  return {
    x: Math.max(0, Math.min(canvas.width - 1, x)),
    y: Math.max(0, Math.min(canvas.height - 1, y))
  };
}

function canSendRemoteInput() {
  return initialized && currentState === 'connected';
}

// --- Reliable input delivery -------------------------------------------------
// RFB never acknowledges pointer or key events, so delivery is enforced here:
// every event gets a sequence number for the debug log, transient queue-full
// rejections are retried until the core accepts the event, and one ordered
// chain carries pointer, wheel, keyboard, and clipboard-key events so a
// retried event can never be overtaken by a later one on the wire.

const INPUT_RETRY_DELAY_MS = 25;
// Retries past this count (~1 s) surface a non-error status: input is still
// being delivered in order, the user just sees that it is delayed.
const INPUT_DELAY_NOTICE_ATTEMPTS = 40;
// Browsers use 500 ms for double-clicks; the server applies its own threshold
// on top, so this only bounds how tightly our own pairs are kept together.
const DOUBLE_CLICK_WINDOW_MS = 500;
// Key sequences sent as single clicks: every event is queued on the input
// chain, so a full queue can never tear them apart.
const CTRL_ALT_DEL_KEY_EVENTS = [
  [0xffe3, true],
  [0xffe9, true],
  [0xffff, true],
  [0xffff, false],
  [0xffe9, false],
  [0xffe3, false]
];
const PASTE_KEY_EVENTS = [
  [0xffe3, true],
  [0x76, true],
  [0x76, false],
  [0xffe3, false]
];

let inputSequence = 0;
// Bumped whenever a session ends; a queued or retried event from an older
// generation is dropped instead of leaking into the next connection.
let inputGeneration = 0;
// Serializes wire order for every input class while retries are pending.
let inputChain = Promise.resolve();
// Steps enqueued but not settled yet; the delay notice clears when it drains.
let pendingInputs = 0;
// Skips pointermove spam that would not change the remote pointer state.
let lastSentPointer = null;
// The last completed click, for double-click candidate detection.
let lastClick = null;
// While the second press of a likely double-click is still in flight, no
// pointermove may interleave between its press and release.
let doubleClickGuard = null;
// True while the delayed-delivery notice is shown, so it is cleared once.
let inputDelayNoticed = false;

function isRetryableInputError(error) {
  // The core reports a full queue as retryable and a closed session as not.
  return String(error ?? '').includes('full');
}

// Shows (or clears) the non-error delivery-delay notice. Recovery only
// rewrites the status while a session is still connected.
function noteInputDelay(delayed) {
  if (delayed === inputDelayNoticed) {
    return;
  }
  inputDelayNoticed = delayed;
  if (delayed) {
    setStatus('Input delivery is delayed — retrying…');
  } else if (canSendRemoteInput()) {
    setStatus(serverName ? `Connected to ${serverName}` : 'Connected');
  }
}

// Sends one input event, retrying while the core reports a full input queue.
// Resolves true once the event was accepted, false when it was dropped (the
// session ended or the failure is not retryable). A full queue is transient
// while the session is alive, so there is no attempt cap: every event is
// delivered in order no matter how long the queue stays full.
// `queuedAt` is the DOM event's performance.now() stamp; when present the
// accept line reports how long the event waited in the delivery queue, which
// is the client-attributable half of the input latency timeline.
// `generation` is the session generation captured when the event was
// enqueued: a retry that outlives its session is dropped, never delivered to
// the next one.
function queueInput(label, describe, send, queuedAt = 0, generation = inputGeneration) {
  return new Promise(resolve => {
    const attempt = (count) => {
      if (generation !== inputGeneration || !canSendRemoteInput()) {
        debugLog('input', `${label} dropped: the session has ended`);
        resolve(false);
        return;
      }
      try {
        send();
        remoteInputSent = true;
        const waited = queuedAt
          ? ` after ${(performance.now() - queuedAt).toFixed(1)} ms in the delivery queue`
          : '';
        debugLog('input', `${label} accepted${describe ? ` ${describe}` : ''}${waited}`);
        resolve(true);
      } catch (error) {
        const retry = isRetryableInputError(error);
        debugLog('input', `${label} rejected (attempt ${count + 1}): ${error}${retry ? ' — retrying' : ''}`);
        if (retry) {
          if (count + 1 >= INPUT_DELAY_NOTICE_ATTEMPTS) {
            noteInputDelay(true);
          }
          setTimeout(() => attempt(count + 1), INPUT_RETRY_DELAY_MS);
          return;
        }
        setStatus(String(error), true);
        resolve(false);
      }
    };
    attempt(0);
  });
}

// Queues one ordered input step on the single delivery chain. The session
// generation is captured now, not when the step finally runs, so a step still
// pending when the session ends can never leak into the next connection.
function enqueueInput(step) {
  const generation = inputGeneration;
  pendingInputs += 1;
  inputChain = inputChain
    .then(() => (generation === inputGeneration ? step(generation) : false))
    .then(result => {
      pendingInputs -= 1;
      if (pendingInputs === 0) {
        noteInputDelay(false);
      }
      return result;
    });
  return inputChain;
}

// Queues one pointer event. Identical consecutive move events are skipped so
// a busy pointer cannot flood the input queue ahead of clicks.
function sendPointerEvent(point, buttons, kind = '', queuedAt = 0) {
  const mask = toRfbButtonMask(buttons);
  if (!kind
      && lastSentPointer
      && lastSentPointer.x === point.x
      && lastSentPointer.y === point.y
      && lastSentPointer.mask === mask) {
    return inputChain;
  }
  lastSentPointer = { x: point.x, y: point.y, mask };
  inputSequence += 1;
  const label = `input #${inputSequence} pointer${kind ? ` ${kind}` : ''}`;
  const describe = `x=${point.x} y=${point.y} mask=${mask}`;
  return enqueueInput(generation =>
    queueInput(label, describe, () => sendPointer(point.x, point.y, mask), queuedAt, generation)
  );
}

// Queues one key press or release on the same ordered chain as the pointer.
function queueKeyEvent(keysym, down, queuedAt = 0) {
  inputSequence += 1;
  const label = `input #${inputSequence} key ${down ? 'press' : 'release'}`;
  const describe = `keysym=0x${keysym.toString(16)}`;
  return enqueueInput(generation =>
    queueInput(label, describe, () => sendKey(keysym, down), queuedAt, generation)
  );
}

// Queues clipboard text ahead of the Ctrl+V that pastes it.
function queueClipboardText(text) {
  inputSequence += 1;
  const label = `input #${inputSequence} clipboard text`;
  const describe = `${text.length} char(s)`;
  return enqueueInput(generation =>
    queueInput(label, describe, () => sendClipboard(text), performance.now(), generation)
  );
}

// Resets all delivery state when a session ends so nothing leaks across
// connections: retries and queued steps of the old session see a stale
// generation and drop instead of reaching the next one.
function resetInputDelivery() {
  inputGeneration += 1;
  inputSequence = 0;
  lastSentPointer = null;
  lastClick = null;
  doubleClickGuard = null;
  pressedKeys.clear();
}

canvas.addEventListener('pointerdown', (event) => {
  if (!canSendRemoteInput()) {
    return;
  }
  event.preventDefault();
  invalidateCanvasBounds();
  setOverlayVisible(false);
  canvas.focus();
  try {
    canvas.setPointerCapture(event.pointerId);
  } catch {
    // Pointer capture is optional when the browser no longer considers the pointer active.
  }
  const point = remoteCoordinates(event);
  if (!point) {
    return;
  }
  const now = performance.now();
  if (lastClick
      && lastClick.buttons === event.buttons
      && lastClick.x === point.x
      && lastClick.y === point.y
      && now - lastClick.at <= DOUBLE_CLICK_WINDOW_MS) {
    doubleClickGuard = { buttons: event.buttons };
    debugLog('input', 'double-click candidate: moves suppressed until release');
  }
  sendPointerEvent(point, event.buttons, 'press', now);
});

canvas.addEventListener('pointermove', (event) => {
  if (!canSendRemoteInput()) {
    return;
  }
  if (doubleClickGuard) {
    // Hold the second click's press→release pair tight.
    return;
  }
  event.preventDefault();
  const point = remoteCoordinates(event);
  if (!point) {
    return;
  }
  sendPointerEvent(point, event.buttons, '', performance.now());
});

canvas.addEventListener('pointerup', (event) => {
  if (!canSendRemoteInput()) {
    return;
  }
  event.preventDefault();
  invalidateCanvasBounds();
  doubleClickGuard = null;
  const point = remoteCoordinates(event);
  if (!point) {
    return;
  }
  lastClick = {
    x: point.x,
    y: point.y,
    buttons: event.buttons,
    at: performance.now()
  };
  sendPointerEvent(point, event.buttons, 'release', lastClick.at);
});

canvas.addEventListener('pointercancel', (event) => {
  if (!canSendRemoteInput()) {
    return;
  }
  event.preventDefault();
  invalidateCanvasBounds();
  doubleClickGuard = null;
  const point = remoteCoordinates(event);
  if (!point) {
    return;
  }
  sendPointerEvent(point, 0, 'cancel', performance.now());
});

// Sends one wheel click as an atomic press→release pair: the release is
// queued only after the press was accepted, so the wheel mask can never stay
// latched at the server.
function sendWheelClick(point, button, queuedAt = 0) {
  inputSequence += 1;
  const pressLabel = `input #${inputSequence} wheel press`;
  const pressDescribe = `x=${point.x} y=${point.y} mask=${button}`;
  enqueueInput(generation =>
    queueInput(pressLabel, pressDescribe, () => sendPointer(point.x, point.y, button), queuedAt, generation)
      .then((pressed) => {
        if (!pressed) {
          return false;
        }
        inputSequence += 1;
        const releaseLabel = `input #${inputSequence} wheel release`;
        const releaseDescribe = `x=${point.x} y=${point.y} mask=0`;
        return queueInput(releaseLabel, releaseDescribe, () => sendPointer(point.x, point.y, 0), queuedAt, generation);
      })
  );
}

canvas.addEventListener('wheel', (event) => {
  if (!canSendRemoteInput()) {
    return;
  }
  event.preventDefault();
  invalidateCanvasBounds();
  if (event.ctrlKey && event.deltaY !== 0) {
    zoomBy(event.deltaY < 0 ? 1 : -1);
    return;
  }
  if (zoom > 1 && !event.altKey) {
    const multiplier = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? viewer.clientHeight : 1;
    viewer.scrollLeft += event.deltaX * multiplier;
    viewer.scrollTop += event.deltaY * multiplier;
    // The scroll event fires at the next rendering update; invalidate now so
    // a pointermove in the same frame still maps through the fresh bounds.
    invalidateCanvasBounds();
    return;
  }
  if (event.deltaY === 0) {
    return;
  }
  const point = remoteCoordinates(event);
  if (!point) {
    return;
  }
  sendWheelClick(point, event.deltaY < 0 ? 8 : 16, performance.now());
}, { passive: false });

canvas.addEventListener('contextmenu', (event) => event.preventDefault());

// Panning (user scrollbars or the wheel handler's programmatic scrollLeft /
// scrollTop writes) moves the canvas through the viewport, which the cached
// bounds must track.
viewer.addEventListener('scroll', invalidateCanvasBounds, {passive: true});

const specialKeys = {
  Backspace: 0xff08,
  Tab: 0xff09,
  Enter: 0xff0d,
  Pause: 0xff13,
  ScrollLock: 0xff14,
  Escape: 0xff1b,
  Home: 0xff50,
  ArrowLeft: 0xff51,
  ArrowUp: 0xff52,
  ArrowRight: 0xff53,
  ArrowDown: 0xff54,
  PageUp: 0xff55,
  PageDown: 0xff56,
  End: 0xff57,
  Insert: 0xff63,
  Delete: 0xffff,
  ContextMenu: 0xff67,
  NumLock: 0xff7f,
  NumpadEnter: 0xff8d,
  NumpadEqual: 0xffbd,
  NumpadMultiply: 0xffaa,
  NumpadAdd: 0xffab,
  NumpadSubtract: 0xffad,
  NumpadDecimal: 0xffae,
  NumpadDivide: 0xffaf,
  PrintScreen: 0xff61
};

const digitKeysyms = [0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39];
const shiftedDigitKeysyms = [0x29, 0x21, 0x40, 0x23, 0x24, 0x25, 0x5e, 0x26, 0x2a, 0x28];

function punctuationKeysym(code, shift) {
  const punctuation = {
    Backquote: [0x60, 0x7e],
    Minus: [0x2d, 0x5f],
    Equal: [0x3d, 0x2b],
    BracketLeft: [0x5b, 0x7b],
    Backslash: [0x5c, 0x7c],
    BracketRight: [0x5d, 0x7d],
    Semicolon: [0x3b, 0x3a],
    Quote: [0x27, 0x22],
    Comma: [0x2c, 0x3c],
    Period: [0x2e, 0x3e],
    Slash: [0x2f, 0x3f],
    IntlBackslash: [0x5c, 0x7c]
  };
  const pair = punctuation[code];
  return pair ? pair[shift ? 1 : 0] : null;
}

function keysymFor(event) {
  const code = event.code;
  if (specialKeys[code] !== undefined) {
    return specialKeys[code];
  }
  if (code === 'Space') {
    return 0x20;
  }
  if (/^Key[A-Z]$/.test(code)) {
    const base = code.charCodeAt(3);
    const upper = event.shiftKey !== event.getModifierState('CapsLock');
    return upper ? base : base + 0x20;
  }
  if (/^Digit[0-9]$/.test(code)) {
    const index = Number(code.slice(-1));
    return event.shiftKey ? shiftedDigitKeysyms[index] : digitKeysyms[index];
  }
  if (/^Numpad[0-9]$/.test(code)) {
    return 0xffb0 + Number(code.slice(-1));
  }
  if (/^F([1-9]|1[0-9]|2[0-4])$/.test(code)) {
    return 0xffbd + Number(code.slice(1)) - 1;
  }
  switch (code) {
    case 'ShiftLeft': return 0xffe1;
    case 'ShiftRight': return 0xffe2;
    case 'ControlLeft': return 0xffe3;
    case 'ControlRight': return 0xffe4;
    case 'AltLeft': return 0xffe9;
    case 'AltRight': return 0xffea;
    case 'MetaLeft': return 0xffe7;
    case 'MetaRight': return 0xffe8;
    default: return punctuationKeysym(code, event.shiftKey);
  }
}

function isZoomShortcut(event) {
  if (!event.ctrlKey && !event.metaKey) {
    return false;
  }
  return ['Equal', 'NumpadAdd', 'Minus', 'NumpadSubtract', 'Digit0', 'Numpad0'].includes(event.code);
}

canvas.addEventListener('keydown', (event) => {
  if (!canSendRemoteInput()) {
    return;
  }
  if (isZoomShortcut(event)) {
    event.preventDefault();
    if (['Equal', 'NumpadAdd'].includes(event.code)) {
      zoomBy(1);
    } else if (['Minus', 'NumpadSubtract'].includes(event.code)) {
      zoomBy(-1);
    } else {
      setZoom(1);
    }
    return;
  }
  const keysym = keysymFor(event);
  if (keysym === null) {
    return;
  }
  event.preventDefault();
  // Tracked immediately so the matching keyup maps to the same keysym even
  // while the press is still being retried on the ordered chain.
  pressedKeys.set(event.code, keysym);
  queueKeyEvent(keysym, true, performance.now());
});

canvas.addEventListener('keyup', (event) => {
  if (!canSendRemoteInput()) {
    return;
  }
  if (isZoomShortcut(event)) {
    event.preventDefault();
    return;
  }
  const keysym = pressedKeys.get(event.code) ?? keysymFor(event);
  if (keysym === null || keysym === undefined) {
    return;
  }
  event.preventDefault();
  pressedKeys.delete(event.code);
  queueKeyEvent(keysym, false, performance.now());
});

function releasePressedKeys() {
  if (canSendRemoteInput()) {
    // Releases are queued in reverse press order on the same chain, so each
    // one is retried until the core accepts it.
    for (const keysym of Array.from(pressedKeys.values()).reverse()) {
      queueKeyEvent(keysym, false);
    }
  }
  pressedKeys.clear();
}

canvas.addEventListener('blur', releasePressedKeys);
document.addEventListener('visibilitychange', () => {
  if (document.hidden) {
    releasePressedKeys();
  }
});

async function restoreSettings() {
  await chrome.storage.session.setAccessLevel({ accessLevel: 'TRUSTED_CONTEXTS' }).catch(() => {});
  const saved = await chrome.storage.local.get({
    [STORAGE_KEYS.profiles]: [],
    [STORAGE_KEYS.draftSettings]: null,
    [STORAGE_KEYS.masterPasswordVerifier]: null,
    [STORAGE_KEYS.debugLogging]: false,
    [STORAGE_KEYS.spotlight]: false,
    host: '',
    port: 5900,
    authMode: 'vnc',
    username: '',
    secure: false,
    allowSelfSigned: false,
    clipboardSync: false,
    autoFullscreen: false
  });

  profiles = Array.isArray(saved[STORAGE_KEYS.profiles])
    ? saved[STORAGE_KEYS.profiles]
    : [];
  masterVerifier = saved[STORAGE_KEYS.masterPasswordVerifier];
  debugLoggingEnabled = saved[STORAGE_KEYS.debugLogging] === true;
  debugLoggingInput.checked = debugLoggingEnabled;
  spotlightEnabled = saved[STORAGE_KEYS.spotlight] === true;
  const session = await chrome.storage.session.get({
    [SESSION_MASTER_PASSWORD_KEY]: null
  });
  const cachedMaster = session[SESSION_MASTER_PASSWORD_KEY];
  if (cachedMaster && masterVerifier
      && cachedMaster.verifierSignature === masterVerifierSignature()) {
    sessionMasterPassword = cachedMaster.password;
    sessionMasterVerifierSignature = cachedMaster.verifierSignature;
  } else {
    await chrome.storage.session.remove(SESSION_MASTER_PASSWORD_KEY);
  }
  // A page load always starts in Manual mode: the selector resets, the form
  // keeps the last draft values, and the stored active profile id clears.
  activeProfileId = '';
  const initialSettings = saved[STORAGE_KEYS.draftSettings]
    ? normalizeSettings(saved[STORAGE_KEYS.draftSettings])
    : normalizeSettings(saved);

  baselinePassword = '';
  baselineSettings = initialSettings;
  applySettings(initialSettings);
  populateProfiles();
  updateControls();

  await chrome.storage.local.set({
    [STORAGE_KEYS.draftSettings]: initialSettings,
    [STORAGE_KEYS.activeProfileId]: ''
  });
}

// Decide whether the blocking setup dialog must open before the client is
// usable: native mode needs the local host, remote mode needs a saved URL
// whose origin permission still stands.
async function checkBridgeOnStartup() {
  const saved = await chrome.storage.local.get({
    [BRIDGE_STORAGE_KEYS.mode]: BRIDGE_MODES.native,
    [BRIDGE_STORAGE_KEYS.remoteUrl]: ''
  });
  bridgeMode = normalizeBridgeMode(saved[BRIDGE_STORAGE_KEYS.mode]);
  remoteBridgeUrl = typeof saved[BRIDGE_STORAGE_KEYS.remoteUrl] === 'string'
    ? saved[BRIDGE_STORAGE_KEYS.remoteUrl].trim()
    : '';
  updateBridgeButton();
  if (bridgeMode === BRIDGE_MODES.remote) {
    const parsed = parseBridgeUrl(remoteBridgeUrl);
    const granted = parsed
      ? await chrome.permissions.contains({origins: [parsed.pattern]}).catch(() => false)
      : false;
    if (!parsed || !granted) {
      openBridgeSetup({tab: 'remote', locked: true});
    }
    else {
      bridgeMethodReady = true;
    }
    return;
  }
  const probe = await detectNativeHost();
  if (!probe.installed) {
    openBridgeSetup({tab: 'native', locked: true});
  }
}

await restoreSettings();
// Awaited so the dialog decision is made at load; acquireBridge also awaits
// the same promise, so an early Connect click still reads the stored choice.
bridgeConfigReady = checkBridgeOnStartup().catch(error => {
  console.error('Could not check the bridge configuration:', error);
});
await bridgeConfigReady;
applyZoom();
