import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

import {
  isLatin1Representable,
  preparePasteText,
  transliterateToLatin1
} from '../v1/data/client/clipboard-paste.js';

test('plain ASCII and Latin-1 text needs no preparation', () => {
  assert.ok(isLatin1Representable('Hello, world!'));
  assert.ok(isLatin1Representable('café, naïve «guillemets» °±©'));
  const prepared = preparePasteText('café «naïve»', false);
  assert.equal(prepared.text, 'café «naïve»');
  assert.equal(prepared.note, null);
});

test('extended clipboard support sends non-Latin-1 text untouched', () => {
  const text = 'it’s “quoted” ☃';
  const prepared = preparePasteText(text, true);
  assert.equal(prepared.text, text);
  assert.equal(prepared.note, null);
});

test('typographic punctuation is transliterated for Latin-1 servers', () => {
  assert.ok(!isLatin1Representable('it’s “quoted”'));
  const { text, replaced, removed } = transliterateToLatin1('it’s “quoted” — test…');
  assert.equal(text, "it's \"quoted\" - test...");
  assert.equal(replaced, 5);
  assert.equal(removed, 0);
});

test('unsupported characters are dropped and counted', () => {
  const { text, replaced, removed } = transliterateToLatin1('hi ☃ there 😀');
  assert.equal(text, 'hi  there ');
  assert.equal(replaced, 0);
  assert.equal(removed, 2);
});

test('invisible spacing characters collapse or vanish silently', () => {
  const { text } = transliterateToLatin1('a\u2009b\u2003c\u200bd\uFEFF');
  assert.equal(text, 'a b cd');
});

test('the status note describes both replacement and removal', () => {
  const prepared = preparePasteText('it’s ☃', false);
  assert.match(prepared.text, /^it's /);
  assert.match(prepared.note, /replaced 1 with Latin-1 equivalents \(’→'\)/);
  assert.match(prepared.note, /removed 1 unsupported character\(s\) \(☃\)/);
  assert.match(prepared.note, /server's clipboard only supports Latin-1/);
});

test('the status note omits the removal clause when nothing was removed', () => {
  const prepared = preparePasteText('it’s — fine', false);
  assert.equal(prepared.text, "it's - fine");
  assert.ok(!prepared.note.includes('removed'));
});

test('an empty clipboard still pastes without a note', () => {
  const prepared = preparePasteText('', false);
  assert.equal(prepared.text, '');
  assert.equal(prepared.note, null);
});

const app = readFileSync(new URL('../v1/data/client/app.js', import.meta.url), 'utf8');
const callbacks = readFileSync(new URL('../v1/data/client/callbacks.js', import.meta.url), 'utf8');
const core = readFileSync(new URL('../../rust-vnc-client/src/lib.rs', import.meta.url), 'utf8');

test('paste reports clipboard reads and sends separately', () => {
  // The read failure keeps its own message.
  assert.match(app, /Could not read the local clipboard: \$\{error\}/);
  // A failed send or WASM rejection is no longer reported as a read failure.
  assert.match(app, /Could not paste the clipboard: \$\{error\}/);
  // The paste path runs through the Latin-1 preparation helper.
  assert.match(app, /preparePasteText\(text, remoteClipboardUtf8\)/);
  assert.match(app, /setStatus\(prepared\.note \?\? 'Clipboard sent and Ctrl\+V pressed on the remote desktop\.'\)/);
});

test('extended-clipboard support is tracked per session', () => {
  assert.match(callbacks, /window\.notifyClipboardEncoding = \(encoding\) => emit\('vnc-clipboard-encoding', String\(encoding\)\);/);
  assert.match(app, /let remoteClipboardUtf8 = false;/);
  assert.match(app, /window\.addEventListener\('vnc-clipboard-encoding'/);
  assert.match(app, /remoteClipboardUtf8 = event\.detail === 'utf8';/);
  // The flag resets with the rest of the session UI.
  assert.match(app, /remoteClipboardUtf8 = false;\s+lastSyncedClipboard = '';\s+clipboardBaselineText = null;\s+clipboardBaselineReceived = false;/);
});

test('auto-sync stores an uninteracted first push as a baseline without writing', () => {
  // The first server push of a session must not clobber the local clipboard
  // while the user has not touched the remote yet.
  assert.match(app, /if \(!clipboardBaselineReceived\) \{\s+clipboardBaselineReceived = true;\s+if \(!remoteInputSent\) \{\s+clipboardBaselineText = remoteClipboard;\s+lastSyncedClipboard = remoteClipboard;/);
  assert.match(app, /auto-sync: baseline of \$\{remoteClipboard\.length\} characters stored/);
  assert.match(app, /Remote clipboard received\. Auto-sync will write further changes to it\./);
  // Interaction flips the first push into a real sync.
  assert.match(app, /remoteInputSent = true;/);
  assert.match(app, /let remoteInputSent = false;/);
  assert.match(app, /remoteInputSent = false;\s+localClipboardBaseline = null;/);
});

test('auto-sync skips duplicate pushes instead of rewriting stale text', () => {
  assert.match(app, /remoteClipboard === lastSyncedClipboard \|\| remoteClipboard === clipboardBaselineText/);
  assert.match(app, /auto-sync: text already synced; write skipped/);
});

test('successful syncs and manual copies keep the bookkeeping consistent', () => {
  // copyRemoteClipboard reports success so callers can record the text.
  assert.match(app, /async function copyRemoteClipboard\(text, automatic = false\) \{[\s\S]*?return true;[\s\S]*?return false;\s+\}/);
  assert.match(app, /if \(await copyRemoteClipboard\(remoteClipboard, true\)\) \{\s+lastSyncedClipboard = remoteClipboard;\s+\}/);
  assert.match(app, /copyButton\.addEventListener\('click', async \(\) => \{\s+if \(await copyRemoteClipboard\(remoteClipboard\)\) \{\s+lastSyncedClipboard = remoteClipboard;\s+clipboardBaselineReceived = true;/);
  // Enabling sync pushes the visible remote clipboard and marks it synced.
  assert.match(app, /if \(await copyRemoteClipboard\(remoteClipboard, true\)\) \{\s+lastSyncedClipboard = remoteClipboard;\s+clipboardBaselineReceived = true;\s+\}/);
  // Every incoming update is logged with its size for diagnosis.
  assert.match(app, /debugLog\('clipboard', `remote clipboard update: \$\{remoteClipboard\.length\} characters`\);/);
});

test('local clipboard changes are pushed to the remote desktop while sync is on', () => {
  // The sync primitive is part of the wasm import surface.
  assert.match(app, /sendClipboard,\s+sendKey,/);
  assert.match(app, /sendClipboard\(prepared\.text\);/);
  // The watcher only runs while connected with sync enabled.
  assert.match(app, /if \(!clipboardSyncEnabled \|\| !canSendRemoteInput\(\)\) \{/);
  assert.match(app, /setInterval\(pollLocalClipboard, CLIPBOARD_POLL_MS\);/);
  assert.match(app, /window\.addEventListener\('focus', pollLocalClipboard\);/);
  // The first observation of a session is a baseline, not a push.
  assert.match(app, /if \(localClipboardBaseline === null\) \{/);
  assert.match(app, /local clipboard baseline: \$\{text\.length\} characters/);
  // Only observed changes push; identical reads are ignored.
  assert.match(app, /if \(text === localClipboardBaseline\) \{/);
  assert.match(app, /localClipboardBaseline = text;\s+\/\/ An empty read/);
  // Non-text (empty) clipboard entries never clear the remote text.
  assert.match(app, /if \(!text\) \{\s+return;\s+\}/);
  // Content that came from the remote is not bounced back.
  assert.match(app, /if \(text === lastSyncedClipboard\) \{\s+debugLog\('clipboard', 'local clipboard push skipped: content already synced'\);/);
  assert.match(app, /local clipboard pushed: \$\{prepared\.text\.length\} characters/);
  assert.match(app, /setStatus\(prepared\.note \?\? 'Clipboard synced to the remote desktop\.'\)/);
});

test('the core serves watcher syncs without key events', () => {
  // The sync slot is separate from the paste slot and reset with the session.
  assert.match(core, /static PENDING_SYNC: RefCell<Option<String>> = const \{ RefCell::new\(None\) \};/);
  assert.match(core, /PENDING_SYNC\.with\(\|slot\| \*slot\.borrow_mut\(\) = None\);/);
  // sendClipboard announces UTF-8 text on extended-clipboard servers.
  assert.match(core, /clipboard sync: announced \{\} bytes over the extended clipboard/);
  // A pending paste delivers the text and presses Ctrl+V; a pending sync
  // delivers the text only.
  assert.match(core, /clipboard sync: providing \{\} bytes on request/);
});
