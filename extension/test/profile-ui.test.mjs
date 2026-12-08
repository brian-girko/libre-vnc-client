import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

const html = readFileSync(new URL('../v1/data/client/index.html', import.meta.url), 'utf8');
const app = readFileSync(new URL('../v1/data/client/app.js', import.meta.url), 'utf8');
const manifest = JSON.parse(readFileSync(new URL('../v1/manifest.json', import.meta.url), 'utf8'));
const options = readFileSync(new URL('../v1/data/options/options.html', import.meta.url), 'utf8');
const optionsScript = readFileSync(new URL('../v1/data/options/options.js', import.meta.url), 'utf8');

test('extension exposes an options page and profile controls', () => {
  assert.equal(manifest.options_page, 'data/options/options.html');
  for (const id of [
    'profile-select',
    'update-profile',
    'delete-profile',
    'profile-name',
    'save-profile',
    'forget-password',
    'advanced-toggle',
    'password-toggle',
    'profile-name-dialog',
    'master-status'
  ]) {
    assert.ok(html.includes(`id="${id}"`), `missing profile control: ${id}`);
  }
  assert.ok(options.includes('Set master password'));
  assert.ok(options.includes('Change master password'));
  assert.ok(options.includes('Remove master password'));
  assert.equal((options.match(/minlength="8"/g) ?? []).length, 4);
  assert.doesNotMatch(options, /minlength="12"/);
});

test('draft settings never include the password field', () => {
  const match = app.match(/function currentSettings\(\) \{([\s\S]*?)\n\}/);
  assert.ok(match);
  assert.doesNotMatch(match[1], /passwordInput/);
  assert.ok(app.includes('displayMode: displayModeSelect.value,'));
  assert.ok(app.includes('delete updated.quality;'));
  assert.ok(app.includes('delete updated.colorMode;'));
  assert.ok(app.includes('encryptProfilePassword'));
  assert.ok(app.includes('decryptProfilePassword'));
  assert.ok(app.includes('chrome.storage.session.set('));
  assert.ok(optionsScript.includes('chrome.storage.session.remove(SESSION_MASTER_PASSWORD_KEY)'));
  assert.ok(app.includes('chrome.runtime.openOptionsPage()'));
  assert.ok(app.includes("chrome.runtime.getURL('data/options/options.html')"));
});

test('saving or updating a profile keeps the password box', () => {
  const save = app.match(/async function saveAsNewProfile\(\) \{[\s\S]*?\n\}/)?.[0];
  const update = app.match(/async function updateActiveProfile\(\) \{[\s\S]*?\n\}/)?.[0];
  assert.ok(save, 'saveAsNewProfile found');
  assert.ok(update, 'updateActiveProfile found');
  assert.doesNotMatch(save, /passwordInput\.value = ''/);
  assert.doesNotMatch(update, /passwordInput\.value = ''/);
  assert.match(save, /baselinePassword = passwordInput\.value;/);
  assert.match(update, /baselinePassword = passwordInput\.value;/);
  // Background profile writes must not clear the password box either.
  assert.doesNotMatch(
    app,
    /if \(!activeProfile\(\)\?\.credential\) \{\s*passwordInput\.value = '';/
  );
});

test('a page load always resets the selector to Manual mode', () => {
  const restore = app.match(/async function restoreSettings\(\) \{[\s\S]*?\n\}/)?.[0];
  assert.ok(restore, 'restoreSettings found');
  assert.match(restore, /activeProfileId = '';/);
  // The stored active profile id is cleared, never restored or read back.
  assert.equal((restore.match(/STORAGE_KEYS\.activeProfileId\]: ''/g) ?? []).length, 1);
  assert.doesNotMatch(restore, /saved\[STORAGE_KEYS\.activeProfileId\]/);
  // The form keeps the persisted draft values as the manual baseline.
  assert.match(restore, /\[STORAGE_KEYS\.draftSettings\]: initialSettings/);
});
