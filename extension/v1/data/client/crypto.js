const PBKDF2_ITERATIONS = 600_000;
const VERIFIER_CONTEXT = 'libre-vnc:master-verifier:v1';
const ENCRYPTION_CONTEXT = 'libre-vnc:profile-encryption:v1';
const encoder = new TextEncoder();
const decoder = new TextDecoder();

function concatBytes(...parts) {
  const length = parts.reduce((total, part) => total + part.length, 0);
  const result = new Uint8Array(length);
  let offset = 0;
  for (const part of parts) {
    result.set(part, offset);
    offset += part.length;
  }
  return result;
}

function randomBytes(length) {
  const bytes = new Uint8Array(length);
  globalThis.crypto.getRandomValues(bytes);
  return bytes;
}

function bytesToBase64(bytes) {
  let binary = '';
  const chunkSize = 0x8000;
  for (let offset = 0; offset < bytes.length; offset += chunkSize) {
    binary += String.fromCharCode(...bytes.subarray(offset, offset + chunkSize));
  }
  return btoa(binary);
}

function base64ToBytes(value) {
  const binary = atob(value);
  const bytes = new Uint8Array(binary.length);
  for (let index = 0; index < binary.length; index += 1) {
    bytes[index] = binary.charCodeAt(index);
  }
  return bytes;
}

function safeIterations(value) {
  return Number.isInteger(value) && value >= 100_000 && value <= 2_000_000
    ? value
    : PBKDF2_ITERATIONS;
}

async function importPassword(password, usages) {
  return globalThis.crypto.subtle.importKey(
    'raw',
    encoder.encode(password),
    'PBKDF2',
    false,
    usages
  );
}

async function deriveBits(password, salt, iterations) {
  const material = await importPassword(password, ['deriveBits']);
  return globalThis.crypto.subtle.deriveBits(
    {
      name: 'PBKDF2',
      hash: 'SHA-256',
      salt,
      iterations
    },
    material,
    256
  );
}

async function deriveAesKey(password, salt, iterations) {
  const material = await importPassword(password, ['deriveKey']);
  return globalThis.crypto.subtle.deriveKey(
    {
      name: 'PBKDF2',
      hash: 'SHA-256',
      salt,
      iterations
    },
    material,
    { name: 'AES-GCM', length: 256 },
    false,
    ['encrypt', 'decrypt']
  );
}

function constantTimeEqual(left, right) {
  if (left.length !== right.length) {
    return false;
  }
  let difference = 0;
  for (let index = 0; index < left.length; index += 1) {
    difference |= left[index] ^ right[index];
  }
  return difference === 0;
}

export async function createMasterVerifier(password) {
  const salt = randomBytes(16);
  const derived = await deriveBits(
    password,
    concatBytes(salt, encoder.encode(VERIFIER_CONTEXT)),
    PBKDF2_ITERATIONS
  );
  return {
    version: 1,
    algorithm: 'PBKDF2-SHA-256',
    iterations: PBKDF2_ITERATIONS,
    salt: bytesToBase64(salt),
    hash: bytesToBase64(new Uint8Array(derived))
  };
}

export async function verifyMasterPassword(password, verifier) {
  if (!verifier || verifier.version !== 1 || verifier.algorithm !== 'PBKDF2-SHA-256') {
    return false;
  }
  try {
    const salt = base64ToBytes(verifier.salt);
    const expected = base64ToBytes(verifier.hash);
    const derived = new Uint8Array(await deriveBits(
      password,
      concatBytes(salt, encoder.encode(VERIFIER_CONTEXT)),
      safeIterations(verifier.iterations)
    ));
    return constantTimeEqual(derived, expected);
  } catch {
    return false;
  }
}

function credentialAad(profileId) {
  return encoder.encode(`libre-vnc:credential:v1:${profileId}`);
}

export async function encryptProfilePassword(password, masterPassword, profileId) {
  const salt = randomBytes(16);
  const iv = randomBytes(12);
  const iterations = PBKDF2_ITERATIONS;
  const key = await deriveAesKey(
    masterPassword,
    concatBytes(salt, encoder.encode(ENCRYPTION_CONTEXT), encoder.encode(profileId)),
    iterations
  );
  const encrypted = await globalThis.crypto.subtle.encrypt(
    {
      name: 'AES-GCM',
      iv,
      additionalData: credentialAad(profileId)
    },
    key,
    encoder.encode(password)
  );
  return {
    version: 1,
    algorithm: 'PBKDF2-SHA-256',
    cipher: 'AES-256-GCM',
    iterations,
    salt: bytesToBase64(salt),
    iv: bytesToBase64(iv),
    ciphertext: bytesToBase64(new Uint8Array(encrypted))
  };
}

export async function decryptProfilePassword(credential, masterPassword, profileId) {
  if (!credential
      || credential.version !== 1
      || credential.algorithm !== 'PBKDF2-SHA-256'
      || credential.cipher !== 'AES-256-GCM') {
    throw new Error('Unsupported saved credential format.');
  }
  const salt = base64ToBytes(credential.salt);
  const iv = base64ToBytes(credential.iv);
  const ciphertext = base64ToBytes(credential.ciphertext);
  if (salt.length !== 16 || iv.length !== 12 || ciphertext.length === 0) {
    throw new Error('Saved credential is incomplete.');
  }
  const key = await deriveAesKey(
    masterPassword,
    concatBytes(salt, encoder.encode(ENCRYPTION_CONTEXT), encoder.encode(profileId)),
    safeIterations(credential.iterations)
  );
  const decrypted = await globalThis.crypto.subtle.decrypt(
    {
      name: 'AES-GCM',
      iv,
      additionalData: credentialAad(profileId)
    },
    key,
    ciphertext
  );
  return decoder.decode(decrypted);
}
