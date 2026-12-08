import assert from 'node:assert/strict';
import test from 'node:test';
import {
  createMasterVerifier,
  decryptProfilePassword,
  encryptProfilePassword,
  verifyMasterPassword
} from '../v1/data/client/crypto.js';

test('master verifier accepts only the correct password', async () => {
  const verifier = await createMasterVerifier('correct horse battery staple');
  assert.equal(await verifyMasterPassword('correct horse battery staple', verifier), true);
  assert.equal(await verifyMasterPassword('wrong password', verifier), false);
  assert.equal(JSON.stringify(verifier).includes('correct horse battery staple'), false);
});

test('profile credentials encrypt, decrypt, and reject wrong masters', async () => {
  const credential = await encryptProfilePassword('vnc-secret', 'master-password-1', 'profile-1');
  assert.equal(JSON.stringify(credential).includes('vnc-secret'), false);
  assert.equal(
    await decryptProfilePassword(credential, 'master-password-1', 'profile-1'),
    'vnc-secret'
  );
  await assert.rejects(
    decryptProfilePassword(credential, 'wrong-master-password', 'profile-1')
  );
  await assert.rejects(
    decryptProfilePassword(credential, 'master-password-1', 'profile-2')
  );
});

test('AES-GCM detects credential tampering', async () => {
  const credential = await encryptProfilePassword('secret', 'master-password-1', 'profile-1');
  const ciphertext = atob(credential.ciphertext);
  credential.ciphertext = btoa(`${ciphertext.slice(0, -1)}${ciphertext.endsWith('A') ? 'B' : 'A'}`);
  await assert.rejects(
    decryptProfilePassword(credential, 'master-password-1', 'profile-1')
  );
});
