import {
  DEFAULT_DISPLAY_MODE,
  normalizeDisplayMode,
  normalizeLegacyDisplayMode
} from './view-mode.js';

export const STORAGE_KEYS = {
  profiles: 'profiles',
  activeProfileId: 'activeProfileId',
  draftSettings: 'draftSettings',
  masterPasswordVerifier: 'masterPasswordVerifier',
  debugLogging: 'debugLogging',
  spotlight: 'spotlight'
};

export const SESSION_MASTER_PASSWORD_KEY = 'masterPasswordSession';

export const DEFAULT_SETTINGS = Object.freeze({
  host: '',
  port: 5900,
  authMode: 'vnc',
  username: '',
  secure: false,
  allowSelfSigned: false,
  displayMode: DEFAULT_DISPLAY_MODE,
  clipboardSync: false,
  autoFullscreen: false
});

export function normalizeSettings(value = {}) {
  const port = Number(value.port);
  return {
    host: typeof value.host === 'string' ? value.host.trim() : '',
    port: Number.isInteger(port) && port >= 1 && port <= 65535 ? port : DEFAULT_SETTINGS.port,
    authMode: value.authMode === 'ard' ? 'ard' : 'vnc',
    username: typeof value.username === 'string' ? value.username : '',
    secure: value.secure === true,
    allowSelfSigned: value.allowSelfSigned === true,
    displayMode: value.displayMode === undefined
      ? normalizeLegacyDisplayMode(value)
      : normalizeDisplayMode(value.displayMode),
    clipboardSync: value.clipboardSync === true,
    autoFullscreen: value.autoFullscreen === true
  };
}

export function validateSettings(settings) {
  const normalized = normalizeSettings(settings);
  if (!normalized.host) {
    return 'Enter a VNC host.';
  }
  if (normalized.host.length > 253 || /[\u0000-\u001f\u007f]/.test(normalized.host)) {
    return 'Enter a valid VNC host.';
  }
  const port = Number(settings.port);
  if (!Number.isInteger(port) || port < 1 || port > 65535) {
    return 'Enter a port between 1 and 65535.';
  }
  if (normalized.authMode === 'ard' && !normalized.username.trim()) {
    return 'Apple Remote Desktop authentication requires a username.';
  }
  return '';
}

export function validateProfileName(name, profiles = [], excludedId = '') {
  const trimmed = name.trim();
  if (!trimmed) {
    return 'Enter a profile name.';
  }
  if (trimmed.length > 48) {
    return 'Profile names must be 48 characters or fewer.';
  }
  const duplicate = profiles.some(profile =>
    profile.id !== excludedId && profile.name.toLocaleLowerCase() === trimmed.toLocaleLowerCase()
  );
  if (duplicate) {
    return 'A profile with that name already exists.';
  }
  return '';
}

export function createProfile({ id, name, settings, credential = null, now = Date.now() }) {
  return {
    id,
    name: name.trim(),
    ...normalizeSettings(settings),
    credential,
    createdAt: now,
    updatedAt: now
  };
}

export function profileSettings(profile) {
  return normalizeSettings(profile);
}

export function settingsEqual(left, right) {
  const a = normalizeSettings(left);
  const b = normalizeSettings(right);
  return Object.keys(DEFAULT_SETTINGS).every(key => a[key] === b[key]);
}
