import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

const manifest = JSON.parse(readFileSync(new URL('../v1/manifest.json', import.meta.url), 'utf8'));

test('manifest declares the permissions required by clipboard sync and VNC', () => {
  assert.equal(manifest.manifest_version, 3);
  for (const permission of ['clipboardRead', 'clipboardWrite', 'nativeMessaging', 'storage']) {
    assert.ok(manifest.permissions.includes(permission), `missing permission: ${permission}`);
  }
});

test('manifest allows a remote bridge with a runtime host permission', () => {
  assert.ok(
    manifest.optional_host_permissions?.includes('<all_urls>'),
    'remote bridge origins need optional_host_permissions'
  );
  const csp = manifest.content_security_policy?.extension_pages || '';
  assert.match(csp, /connect-src[^;]*ws:\/\/127\.0\.0\.1:\*/, 'the local bridge must stay allowed');
  assert.match(csp, /connect-src[^;]*(?:^|[\s;])ws:(?:\s|;|$)/, 'remote ws:// bridges need a CSP allowance');
  assert.match(csp, /connect-src[^;]*(?:^|[\s;])wss:(?:\s|;|$)/, 'remote wss:// bridges need a CSP allowance');
});
