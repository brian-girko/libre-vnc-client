import {
  createMasterVerifier,
  decryptProfilePassword,
  encryptProfilePassword,
  verifyMasterPassword
} from '../client/crypto.js';
import { SESSION_MASTER_PASSWORD_KEY, STORAGE_KEYS } from '../client/profiles.js';

const setForm = document.querySelector('#set-master-form');
const changeForm = document.querySelector('#change-master-form');
const removeForm = document.querySelector('#remove-master-form');
const setSection = document.querySelector('#set-master-section');
const manageSection = document.querySelector('#manage-master-section');
const removeSection = document.querySelector('#remove-master-section');
const masterStatus = document.querySelector('#master-status');
const status = document.querySelector('#options-status');

let verifier = null;

async function cacheMasterPassword(password, nextVerifier) {
  await chrome.storage.session.setAccessLevel({ accessLevel: 'TRUSTED_CONTEXTS' }).catch(() => {});
  await chrome.storage.session.set({
    [SESSION_MASTER_PASSWORD_KEY]: {
      password,
      verifierSignature: `${nextVerifier.salt}:${nextVerifier.hash}`
    }
  });
}

function setStatus(message, error = false) {
  status.textContent = message;
  status.classList.toggle('error', error);
}

function updateVisibility() {
  const configured = Boolean(verifier);
  setSection.hidden = configured;
  manageSection.hidden = !configured;
  removeSection.hidden = !configured;
  masterStatus.textContent = configured
    ? 'A master password is configured.'
    : 'No master password is configured. Profiles can still be saved without passwords.';
}

async function loadState() {
  const saved = await chrome.storage.local.get({
    [STORAGE_KEYS.masterPasswordVerifier]: null
  });
  verifier = saved[STORAGE_KEYS.masterPasswordVerifier];
  updateVisibility();
}

setForm.addEventListener('submit', async (event) => {
  event.preventDefault();
  const password = document.querySelector('#new-master').value;
  const confirmation = document.querySelector('#confirm-master').value;
  if (password !== confirmation) {
    setStatus('Master passwords do not match.', true);
    return;
  }
  try {
    const nextVerifier = await createMasterVerifier(password);
    await chrome.storage.local.set({
      [STORAGE_KEYS.masterPasswordVerifier]: nextVerifier
    });
    await cacheMasterPassword(password, nextVerifier);
    verifier = nextVerifier;
    setForm.reset();
    updateVisibility();
    setStatus('Master password saved.');
  } catch (error) {
    setStatus(`Could not set the master password: ${error}`, true);
  }
});

changeForm.addEventListener('submit', async (event) => {
  event.preventDefault();
  const currentPassword = document.querySelector('#current-master').value;
  const nextPassword = document.querySelector('#replacement-master').value;
  const confirmation = document.querySelector('#replacement-confirm').value;
  if (nextPassword !== confirmation) {
    setStatus('New master passwords do not match.', true);
    return;
  }
  if (!await verifyMasterPassword(currentPassword, verifier)) {
    setStatus('Current master password is incorrect.', true);
    return;
  }

  setStatus('Re-encrypting saved profile passwords…');
  try {
    const saved = await chrome.storage.local.get({
      [STORAGE_KEYS.profiles]: []
    });
    const profiles = Array.isArray(saved[STORAGE_KEYS.profiles])
      ? saved[STORAGE_KEYS.profiles]
      : [];
    const updatedProfiles = [];
    for (const profile of profiles) {
      if (!profile.credential) {
        updatedProfiles.push(profile);
        continue;
      }
      const password = await decryptProfilePassword(
        profile.credential,
        currentPassword,
        profile.id
      );
      const credential = await encryptProfilePassword(
        password,
        nextPassword,
        profile.id
      );
      updatedProfiles.push({ ...profile, credential });
    }
    const nextVerifier = await createMasterVerifier(nextPassword);
    await chrome.storage.local.set({
      [STORAGE_KEYS.profiles]: updatedProfiles,
      [STORAGE_KEYS.masterPasswordVerifier]: nextVerifier
    });
    await cacheMasterPassword(nextPassword, nextVerifier);
    verifier = nextVerifier;
    changeForm.reset();
    setStatus('Master password changed and saved credentials re-encrypted.');
  } catch (error) {
    setStatus(`Could not change the master password: ${error}`, true);
  }
});

removeForm.addEventListener('submit', async (event) => {
  event.preventDefault();
  const currentPassword = document.querySelector('#remove-current-master').value;
  if (!await verifyMasterPassword(currentPassword, verifier)) {
    setStatus('Current master password is incorrect.', true);
    return;
  }
  try {
    const saved = await chrome.storage.local.get({
      [STORAGE_KEYS.profiles]: []
    });
    const profiles = Array.isArray(saved[STORAGE_KEYS.profiles])
      ? saved[STORAGE_KEYS.profiles]
      : [];
    const updatedProfiles = profiles.map(profile => ({ ...profile, credential: null }));
    await chrome.storage.local.set({
      [STORAGE_KEYS.profiles]: updatedProfiles,
      [STORAGE_KEYS.masterPasswordVerifier]: null
    });
    await chrome.storage.session.remove(SESSION_MASTER_PASSWORD_KEY);
    verifier = null;
    removeForm.reset();
    updateVisibility();
    setStatus('Master password and all saved profile passwords removed.');
  } catch (error) {
    setStatus(`Could not remove the master password: ${error}`, true);
  }
});

document.querySelector('#back-to-client').addEventListener('click', () => {
  window.location.href = chrome.runtime.getURL('data/client/index.html');
});

await loadState();
