import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import test from 'node:test';

const app = readFileSync(new URL('../v1/data/client/app.js', import.meta.url), 'utf8');

test('WASM initialization uses the supported object parameter', () => {
  assert.match(app, /init\(\{\s*module_or_path:\s*new URL\('\.\.\/\.\.\/pkg\/rust_vnc_client_bg\.wasm', import\.meta\.url\)\s*\}\)/);
  assert.doesNotMatch(app, /init\(new URL\(/);
});

test('the app uses the combined display connect and setDisplayMode ABI', () => {
  assert.match(app, /await connect\(\s*bridge\.url,\s*host,\s*port,\s*secure,\s*allowSelfSigned,\s*display,\s*ard,\s*username,\s*password\s*\)/);
  assert.ok(app.includes('setDisplayMode(mode);'));
  assert.doesNotMatch(app, /\bsetQuality\b/);
});

test('generated WASM binding uses the combined display and adaptive ABI', { skip: !existsSync(new URL('../v1/pkg/rust_vnc_client.js', import.meta.url)) }, () => {
  const binding = readFileSync(new URL('../v1/pkg/rust_vnc_client.js', import.meta.url), 'utf8');
  const types = readFileSync(new URL('../v1/pkg/rust_vnc_client.d.ts', import.meta.url), 'utf8');
  assert.match(binding, /export function connect\(bridge_url, host, port, secure, allow_self_signed, display, ard, username, password\)/);
  assert.match(binding, /export function setDisplayMode\(display\)/);
  assert.match(binding, /export function setQualityLevel\(level\)/);
  assert.match(binding, /export function setSpotlight\(enabled\)/);
  assert.doesNotMatch(binding, /export function setQuality\(/);
  assert.match(types, /export function connect\(bridge_url: string, host: string, port: number, secure: boolean, allow_self_signed: boolean, display: string, ard: boolean, username: string, password: string\): Promise<void>;/);
  assert.match(types, /export function setDisplayMode\(display: string\): void;/);
  assert.match(types, /export function setQualityLevel\(level: number\): void;/);
  assert.match(types, /export function setSpotlight\(enabled: boolean\): void;/);
  assert.doesNotMatch(types, /export function setQuality\(/);
});
