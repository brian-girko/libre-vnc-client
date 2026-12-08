import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

const app = readFileSync(new URL('../v1/data/client/app.js', import.meta.url), 'utf8');

test('input events are retried while the core reports a full queue', () => {
  assert.match(app, /function queueInput\(label, describe, send, queuedAt = 0, generation = inputGeneration\)/);
  assert.match(app, /function isRetryableInputError\(error\)/);
  // A full queue is retried for as long as the session is alive: there is no
  // attempt cap, because dropping an event could unpair a press from its
  // release and leave a key or button latched at the server.
  assert.match(app, /const retry = isRetryableInputError\(error\);/);
  assert.doesNotMatch(app, /INPUT_RETRY_MAX_ATTEMPTS/);
  assert.match(app, /setTimeout\(\(\) => attempt\(count \+ 1\), INPUT_RETRY_DELAY_MS\)/);
  // Long retries surface a non-error delay notice; a non-retryable failure
  // still ends the retry with an error status.
  assert.match(app, /const INPUT_DELAY_NOTICE_ATTEMPTS = 40;/);
  assert.match(app, /noteInputDelay\(true\)/);
  assert.match(app, /setStatus\(String\(error\), true\)/);
});

test('pointer and keyboard events share one ordered delivery chain', () => {
  // One ordered chain: a retried press can never be overtaken by its release,
  // and a later key event can never overtake an earlier pointer event.
  assert.match(app, /let inputChain = Promise\.resolve\(\);/);
  assert.match(app, /function enqueueInput\(step\)/);
  assert.match(app, /inputChain = inputChain\s*\.then\(\(\) => \(generation === inputGeneration \? step\(generation\) : false\)\)/);
  assert.doesNotMatch(app, /pointerChain|keyChain/);
  // Sequence-numbered debug entries make every event traceable.
  assert.match(app, /let inputSequence = 0;/);
  assert.match(app, /input #\$\{inputSequence\}/);
});

test('a press is always paired with a release on the wire', () => {
  // Press and release are distinct queued events; every input class carries
  // its DOM timestamp so the debug timeline can report delivery-queue delay
  // (blur-driven releases have no DOM event and stay unstamped).
  assert.match(app, /sendPointerEvent\(point, event\.buttons, 'press', now\)/);
  assert.match(app, /sendPointerEvent\(point, event\.buttons, 'release', lastClick\.at\)/);
  assert.match(app, /sendPointerEvent\(point, event\.buttons, '', performance\.now\(\)\)/);
  assert.match(app, /sendPointerEvent\(point, 0, 'cancel', performance\.now\(\)\)/);
  // The wheel click queues its release only after the press was accepted.
  assert.match(app, /\.then\(\(pressed\) => \{\s*if \(!pressed\) \{\s*return false;\s*\}/);
});

test('double-click pairs are kept free of interleaved pointer moves', () => {
  assert.match(app, /const DOUBLE_CLICK_WINDOW_MS = 500;/);
  assert.match(app, /let doubleClickGuard = null;/);
  assert.match(app, /doubleClickGuard = \{ buttons: event\.buttons \};/);
  assert.match(app, /if \(doubleClickGuard\) \{\s*\/\/ Hold the second click's press→release pair tight\.\s*return;\s*\}/);
  assert.match(app, /doubleClickGuard = null;\s*const point = remoteCoordinates\(event\);/);
});

test('identical consecutive pointer moves are not re-sent', () => {
  assert.match(app, /let lastSentPointer = null;/);
  assert.match(app, /lastSentPointer\.x === point\.x\s*&& lastSentPointer\.y === point\.y\s*&& lastSentPointer\.mask === mask/);
});

test('input delivery state resets when a session ends', () => {
  // The session generation is bumped so queued or retried events from the
  // old session drop instead of leaking into the next connection.
  assert.match(app, /function resetInputDelivery\(\) \{\s*inputGeneration \+= 1;\s*inputSequence = 0;/);
  assert.match(app, /doubleClickGuard = null;\s*pressedKeys\.clear\(\);\s*\}/);
  assert.match(app, /resetInputDelivery\(\);\s*updateControls\(\);/);
});

test('tracked keysyms are recorded before the press is accepted', () => {
  // The keyup handler must map to the same keysym even while the press is
  // still being retried on the ordered chain.
  assert.match(app, /pressedKeys\.set\(event\.code, keysym\);\s*queueKeyEvent\(keysym, true, performance\.now\(\)\);/);
});

test('multi-key sequences are queued on the input chain, never sent in bulk', () => {
  // Ctrl+Alt+Del and the Latin-1 paste pair travel the ordered chain one key
  // event at a time, so a full queue can never tear them and latch a modifier.
  assert.match(app, /const CTRL_ALT_DEL_KEY_EVENTS = \[/);
  assert.match(app, /const PASTE_KEY_EVENTS = \[/);
  assert.match(app, /for \(const \[keysym, down\] of CTRL_ALT_DEL_KEY_EVENTS\) \{\s*queueKeyEvent\(keysym, down\);\s*\}/);
  assert.match(app, /queueClipboardText\(prepared\.text\);\s*for \(const \[keysym, down\] of PASTE_KEY_EVENTS\) \{\s*queueKeyEvent\(keysym, down\);\s*\}/);
  // The UTF-8 paste stays on the core's request-driven clipboard path.
  assert.match(app, /if \(remoteClipboardUtf8\) \{\s*pasteClipboard\(prepared\.text\);/);
});

test('a queued event from an ended session never reaches the next one', () => {
  // The generation is captured at enqueue time and checked again on every
  // retry, so neither a backlogged step nor an in-flight retry survives a
  // reconnect.
  assert.match(app, /const generation = inputGeneration;\s*pendingInputs \+= 1;/);
  assert.match(app, /generation === inputGeneration \? step\(generation\) : false/);
  assert.match(app, /if \(generation !== inputGeneration \|\| !canSendRemoteInput\(\)\) \{/);
});

test('the WASM core distinguishes a full input queue from a closed session', () => {
  const lib = readFileSync(
    new URL('../../rust-vnc-client/src/lib.rs', import.meta.url),
    'utf8'
  );
  assert.match(lib, /TrySendError::Full\(_\) => "The VNC input queue is full"/);
  assert.match(lib, /TrySendError::Closed\(_\) => "The VNC input queue is closed"/);
});

test('the session loop drains pending input before framebuffer work', () => {
  const lib = readFileSync(
    new URL('../../rust-vnc-client/src/lib.rs', import.meta.url),
    'utf8'
  );
  assert.match(lib, /async fn drain_pending_input\(/);
  assert.match(lib, /while let Ok\(event\) = input_rx\.try_recv\(\) \{/);
  assert.match(lib, /if drain_pending_input\(&mut input_rx, &client\)\.await \{\s*break;\s*\}/);
});

test('the engine re-arms the framebuffer request when a damage update completes', () => {
  // Closed update loop: the re-arm happens inside complete_update for
  // updates that carried framebuffer rectangles, guarded by the
  // single-outstanding gate and by the absence of a pending display-mode
  // reconfiguration. The session loop no longer polls a flag for this.
  const runtime = readFileSync(
    new URL(
      '../../rust-vnc-client/vendor/vnc-rs/src/client/connection/runtime.rs',
      import.meta.url
    ),
    'utf8'
  );
  const lib = readFileSync(
    new URL('../../rust-vnc-client/src/lib.rs', import.meta.url),
    'utf8'
  );
  assert.match(runtime, /pub\(super\) fn complete_update\(/);
  assert.match(runtime, /framebuffer_changed: bool/);
  assert.match(
    runtime,
    /else if framebuffer_changed && state\.pending\.is_none\(\) \{/
  );
  assert.match(runtime, /state\.update_outstanding = true;/);
  // The session loop no longer carries the re-arm.
  assert.doesNotMatch(lib, /update_outstanding/);
});
