import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

const html = readFileSync(new URL('../v1/data/client/index.html', import.meta.url), 'utf8');
const app = readFileSync(new URL('../v1/data/client/app.js', import.meta.url), 'utf8');
const styles = readFileSync(new URL('../v1/data/client/styles.css', import.meta.url), 'utf8');

test('profile controls live in the header and the form holds only connection data', () => {
  const header = html.match(/<header class="app-header">([\s\S]*?)<\/header>/)?.[1];
  assert.ok(header, 'header block found');
  assert.match(header, /<option value="">Manual<\/option>/);
  for (const id of ['profile-select', 'save-profile', 'update-profile', 'delete-profile']) {
    assert.ok(header.includes(`id="${id}"`), `header is missing ${id}`);
  }
  assert.doesNotMatch(html, /id="load-profile"/);
  const form = html.match(/<form id="connection-form">([\s\S]*?)<\/form>/)?.[1];
  assert.ok(form, 'connection form found');
  for (const id of ['host', 'port', 'auth-mode', 'username', 'password', 'advanced-toggle']) {
    assert.ok(form.includes(`id="${id}"`), `form is missing ${id}`);
  }
  assert.doesNotMatch(form, /id="profile-select"|id="save-profile"|id="update-profile"|id="delete-profile"/);
  assert.match(styles, /\.connection-bar\s*\{[^}]*display:\s*flex;[^}]*flex-wrap:\s*wrap;/s);
});

test('profile selection loads immediately and Manual clears the active profile', () => {
  assert.ok(app.includes("profileSelect.addEventListener('change', async () =>"));
  assert.ok(app.includes('await loadSelectedProfile()'));
  assert.ok(app.includes("activeProfileId = '';\n  baselineSettings = currentSettings();"));
  assert.ok(app.includes("setStatus('Manual connection mode.')"));
});

test('dirty profiles expose Update and selected profiles expose Delete', () => {
  assert.ok(app.includes('updateProfileButton.hidden = !selectionIsActive || !dirty'));
  assert.ok(app.includes("passwordInput.value !== baselinePassword"));
  assert.ok(app.includes('deleteProfileButton.hidden = !selectionIsActive'));
  assert.ok(app.includes('profileOptionLabel(selected, dirty)'));
});

test('profile selector contains its dirty state and uses compact sizing', () => {
  const profileGroup = html.match(/<div class="profile-group">([\s\S]*?)<div class="profile-actions">/)?.[1];
  assert.ok(profileGroup, 'joined profile group found');
  assert.match(profileGroup, /<label for="profile-select" class="visually-hidden">Profile<\/label>/);
  assert.match(profileGroup, /<select id="profile-select" class="compact-input">/);
  assert.doesNotMatch(html, /id="profile-dirty"/);
  assert.ok(app.includes("return `${profile.name}${dirty ? ' (Unsaved)' : ''}`;"));
  assert.doesNotMatch(app, /const endpoint = profile\.host/);
  assert.doesNotMatch(styles, /\.profile-state/);
});

test('header keeps the profile controls on a single line beside the title', () => {
  const headerActions = styles.match(/\.header-actions\s*\{([^}]*)\}/)?.[1];
  assert.ok(headerActions);
  assert.match(headerActions, /align-items:\s*center;/);
  assert.doesNotMatch(styles, /\.header-actions\s*\{[^}]*align-items:\s*end;/s);
  // One .app-header rule: no media query stacks the title above the controls.
  assert.equal((styles.match(/\.app-header\s*\{/g) ?? []).length, 1);
  // The selector grows to fill the row and shrinks hard before wrapping.
  const profileGroup = styles.match(/\.profile-group\s*\{([^}]*)\}/)?.[1];
  assert.ok(profileGroup);
  assert.match(profileGroup, /flex:\s*1\s+1\s+9rem;/);
  assert.match(profileGroup, /overflow:\s*hidden;/);
  const headerButtons = styles.match(/#advanced-toggle\s*\{([^}]*)\}/)?.[1];
  assert.ok(headerButtons);
  assert.match(headerButtons, /white-space:\s*nowrap;/);
});

test('TLS and certificate controls are grouped in Advanced', () => {
  const advancedPanel = html.match(/<div id="advanced-panel"[\s\S]*?<\/div>/)?.[0];
  assert.ok(advancedPanel);
  assert.match(advancedPanel, /<input id="secure" name="secure" type="checkbox">/);
  assert.match(advancedPanel, /<input id="allow-self-signed" name="allowSelfSigned" type="checkbox">/);
  assert.ok(advancedPanel.indexOf('id="secure"') < advancedPanel.indexOf('id="allow-self-signed"'));
  assert.equal((html.match(/id="secure"/g) ?? []).length, 1);
  assert.ok(app.includes('selfSignedInput.disabled = !secure;'));
});

test('Save as new uses a named dialog and Advanced is a popover', () => {
  assert.ok(app.includes('await openProfileNamePrompt(defaultName)'));
  assert.ok(html.includes('id="profile-name-dialog"'));
  assert.ok(html.includes('popovertarget="advanced-panel"'));
  assert.ok(html.includes('id="advanced-panel" class="advanced-panel" popover'));
  assert.ok(app.includes("advancedPanel.addEventListener('toggle', positionAdvancedPanel)"));
});

test('password visibility is an accessible toggle', () => {
  assert.ok(app.includes("passwordInput.type = show ? 'text' : 'password'"));
  assert.ok(app.includes("passwordToggle.setAttribute('aria-pressed', String(show))"));
  assert.ok(app.includes("passwordToggle.setAttribute('aria-label', show ? 'Hide password' : 'Show password')"));
});
