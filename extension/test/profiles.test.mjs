import assert from 'node:assert/strict';
import test from 'node:test';
import {
  DEFAULT_SETTINGS,
  createProfile,
  normalizeSettings,
  profileSettings,
  settingsEqual,
  validateProfileName,
  validateSettings
} from '../v1/data/client/profiles.js';

test('settings normalize invalid values to safe defaults', () => {
  const settings = normalizeSettings({
    host: '  example.local  ',
    port: 99999,
    authMode: 'unknown',
    displayMode: 'invalid',
    secure: true
  });
  assert.equal(settings.host, 'example.local');
  assert.equal(settings.port, DEFAULT_SETTINGS.port);
  assert.equal(settings.authMode, 'vnc');
  assert.equal(settings.displayMode, DEFAULT_SETTINGS.displayMode);
  assert.equal(settings.secure, true);
  assert.equal('quality' in settings, false);
  assert.equal('colorMode' in settings, false);
});

test('display mode defaults to Color Medium and participates in settings comparison', () => {
  assert.equal(DEFAULT_SETTINGS.displayMode, 'color-medium');
  assert.equal('quality' in DEFAULT_SETTINGS, false);
  assert.equal('colorMode' in DEFAULT_SETTINGS, false);
  assert.equal(normalizeSettings({}).displayMode, 'color-medium');
  assert.equal(normalizeSettings({ displayMode: 'color-lossless' }).displayMode, 'color-lossless');
  assert.equal(normalizeSettings({ displayMode: 'grayscale-lossless' }).displayMode, 'grayscale-lossless');
  assert.equal(normalizeSettings({ displayMode: 'color-auto' }).displayMode, 'color-auto');
  assert.equal(normalizeSettings({ displayMode: 'color-very-low' }).displayMode, 'color-very-low');
  assert.equal(settingsEqual(DEFAULT_SETTINGS, { ...DEFAULT_SETTINGS, displayMode: 'grayscale-lossless' }), false);
});

test('legacy color mode and quality settings migrate to combined display modes', () => {
  assert.equal(normalizeSettings({ colorMode: 'grayscale' }).displayMode, 'grayscale-lossless');
  assert.equal(normalizeSettings({ colorMode: 'grayscale', quality: 2 }).displayMode, 'grayscale-lossless');
  assert.equal(normalizeSettings({ colorMode: 'grayscale', quality: 9 }).displayMode, 'grayscale-lossless');
  assert.equal(normalizeSettings({ quality: 2 }).displayMode, 'color-low');
  assert.equal(normalizeSettings({ quality: 6 }).displayMode, 'color-medium');
  assert.equal(normalizeSettings({ quality: 9 }).displayMode, 'color-high');
  assert.equal(normalizeSettings({ quality: '9' }).displayMode, 'color-high');
  assert.equal(normalizeSettings({ quality: 42 }).displayMode, 'color-medium');
  assert.equal(normalizeSettings({ colorMode: 'unknown', quality: 2 }).displayMode, 'color-low');
});

test('an explicit display mode takes precedence over legacy fields', () => {
  const settings = normalizeSettings({
    displayMode: 'color-lossless',
    colorMode: 'grayscale',
    quality: 9
  });
  assert.equal(settings.displayMode, 'color-lossless');
  assert.equal(settingsEqual({ quality: 9, colorMode: 'color' }, { displayMode: 'color-high' }), true);
  assert.equal(settingsEqual({ colorMode: 'grayscale', quality: 2 }, { displayMode: 'grayscale-lossless' }), true);
});

test('profile validation checks connection values and unique names', () => {
  assert.match(validateSettings({ host: '', port: 5900 }), /host/i);
  assert.match(validateSettings({ host: 'example.local', port: 0 }), /port/i);
  assert.match(validateSettings({ host: 'example.local', port: 5900, authMode: 'ard', username: '' }), /username/i);
  assert.equal(validateSettings({ host: 'example.local', port: 5900 }), '');

  const existing = [createProfile({ id: '1', name: 'Office', settings: DEFAULT_SETTINGS })];
  assert.match(validateProfileName('Office', existing), /already exists/i);
  assert.equal(validateProfileName('Office', existing, '1'), '');
  assert.equal(validateProfileName('Home', existing), '');
});

test('profile settings exclude credentials and compare by value', () => {
  const profile = createProfile({
    id: '1',
    name: 'Office',
    settings: { ...DEFAULT_SETTINGS, host: 'example.local', displayMode: 'color-high' },
    credential: { ciphertext: 'secret' }
  });
  assert.deepEqual(profileSettings(profile), {
    ...DEFAULT_SETTINGS,
    host: 'example.local',
    displayMode: 'color-high'
  });
  assert.equal(settingsEqual(profileSettings(profile), profileSettings(profile)), true);
  assert.equal(settingsEqual(profileSettings(profile), { ...profileSettings(profile), port: 5901 }), false);
  assert.equal('credential' in profileSettings(profile), false);
});
