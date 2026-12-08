import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

const html = readFileSync(new URL('../v1/data/client/index.html', import.meta.url), 'utf8');
const app = readFileSync(new URL('../v1/data/client/app.js', import.meta.url), 'utf8');
const styles = readFileSync(new URL('../v1/data/client/styles.css', import.meta.url), 'utf8');

function statusBar() {
  const start = html.indexOf('<div id="status"');
  const end = html.indexOf('<dialog', start);
  assert.ok(start >= 0 && end > start, 'status bar block found');
  return html.slice(start, end);
}

test('master password status is a clickable link into the options page', () => {
  const bar = statusBar();
  assert.match(bar, /<button id="master-status" class="master-status" type="button"/);
  assert.doesNotMatch(html, /id="manage-master"/);
  assert.doesNotMatch(app, /manageMasterButton/);
  assert.ok(app.includes("masterStatus.addEventListener('click'"));
  assert.ok(app.includes('async function openMasterOptions()'));
  assert.match(styles, /\.master-status\s*\{[^}]*cursor:\s*pointer;/s);
});

test('status bar shows the connection details and live speed once connected', () => {
  const bar = statusBar();
  assert.match(bar, /id="status-message"/);
  assert.match(bar, /id="connection-info" class="connection-info" hidden/);
  assert.match(bar, /id="connection-speed" class="connection-speed" hidden/);
  assert.ok(app.includes('function renderConnectionInfo()'));
  assert.ok(app.includes('function handleBridgeStats(message)'));
  assert.ok(app.includes('function formatSpeed('));
  assert.ok(app.includes('connectionInfo.textContent = parts.join('));
  assert.match(styles, /\.status\s*\{[^}]*display:\s*flex;/s);
});

test('connection info is captured from the form at connect time', () => {
  const submit = app.match(/form\.addEventListener\('submit'[\s\S]*?\n\}\);/)?.[0];
  assert.ok(submit, 'submit handler found');
  assert.match(submit, /sessionEndpoint = \{/);
  assert.match(submit, /profileName: selected \? selected\.name : ''/);
  assert.match(submit, /message\.kind === 'stats'/);
  assert.ok(app.includes('renderConnectionInfo();'));
  assert.ok(app.includes("window.addEventListener('vnc-server-name'"));
});

test('the password field survives a successful connect', () => {
  const submit = app.match(/form\.addEventListener\('submit'[\s\S]*?\n\}\);/)?.[0];
  assert.ok(submit, 'submit handler found');
  assert.doesNotMatch(submit, /passwordInput\.value = ''/);
});

test('long status messages truncate instead of shifting the layout', () => {
  assert.match(styles, /\.status-message\s*\{[^}]*white-space:\s*nowrap;/s);
  assert.match(styles, /\.status-message\s*\{[^}]*overflow:\s*hidden;/s);
  assert.match(styles, /\.status-message\s*\{[^}]*text-overflow:\s*ellipsis;/s);
  // The hover title keeps the full truncated text reachable.
  assert.ok(app.includes('statusMessage.title = message;'));
});

test('clipboard write failures stay short and actionable', () => {
  // Chromium refuses writes from an unfocused document; one refocus retry
  // runs before the short guidance message replaces the raw exception text.
  assert.ok(app.includes('window.focus();'));
  assert.ok(app.includes('Remote clipboard changed but the page lost focus. Click the page, then use Copy remote clipboard.'));
  assert.ok(app.includes('Could not copy — click the page first, then try again.'));
  assert.doesNotMatch(app, /Could not copy the remote clipboard: \$\{error\}/);
  assert.ok(app.includes("debugLog('clipboard', `clipboard write failed: ${error}`);"));
});
