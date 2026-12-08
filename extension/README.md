# Libre VNC Client Extension v1

A Manifest V3 Chrome extension that runs a Rust VNC protocol engine compiled to WebAssembly and renders the remote desktop on a Canvas element.

## Requirements

- Chrome or Chromium with Manifest V3 support.
- Either the `com.add0n.node` native messaging host installed and allowed for this extension ID, or a reachable remote ws-to-tls bridge.
- Node.js for extension tests.

A bridge is required because browser extensions cannot open arbitrary TCP sockets. It runs the WebSocket-to-TCP/TLS bridge in `v1/core/`; the VNC engine itself runs in WASM. The bridge can be local (through the native host) or remote (a `ws(s)://` URL); see [Bridge setup](#bridge-setup).

## Build WASM and install it into the extension

The Rust/WASM source lives in `/work/rust-vnc-client`.

```sh
cd /work/rust-vnc-client
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --locked
cargo build --release --target wasm32-unknown-unknown
wasm-bindgen --target web --out-dir pkg \
  target/wasm32-unknown-unknown/release/rust_vnc_client.wasm
npm run build
```

`npm run build` copies the generated WASM package into `/work/extension/v1/pkg`. This directory is generated and ignored by Git.

## Install unpacked

After building the WASM package:

1. Open `chrome://extensions`.
2. Enable Developer mode.
3. Choose **Load unpacked** and select `/work/extension/v1`.
4. Add `chrome-extension://<extension-id>` to the `allowed_origins` list in the native host manifest for `com.add0n.node`.
5. Click the extension toolbar action to open the full-page client.

The native messaging host manifest is external to this repository and must point to the installed `com.add0n.node` executable. Extension IDs can differ between unpacked development and store distribution.

## Bridge setup

The client needs a WebSocket-to-TCP bridge. The header **Bridge** button opens the setup dialog, which offers two methods:

- **Local native client** (default): the `com.add0n.node` host runs `v1/core/ws-to-tls/ws-to-tls.js` on this machine. When the host is missing, the dialog shows the install guide: download the package for your OS from [andy-portmen/native-client](https://github.com/andy-portmen/native-client/releases), extract it, run `install.sh` (Linux/macOS) or `install.bat` (Windows), and make sure this extension ID is allowed in the host manifest.
- **Remote bridge**: a `ws://` or `wss://` URL of a bridge running on another machine. The extension requests the origin host permission before using it (`<all_urls>` is declared as an optional host permission). Prefer `wss://` off-machine: the token in the URL is the bridge's access control, and the bridge must allow this extension's origin.

The setup dialog is blocking until one method is usable: it opens automatically on startup when the native host is unavailable (native mode) or the saved remote URL's permission is missing (remote mode), and cannot be dismissed until the local probe succeeds or the remote URL is verified. The choice is stored globally in `chrome.storage.local`, not per profile. Remote connections carry no bridge tunnel statistics, so the Color — Auto bandwidth policy has no samples to react to in that mode.

## Profiles and saved credentials

The header holds the profile controls: the Profile selector (defaults to Manual mode, with unsaved changes shown as `(Unsaved)` inside it), Save as new, Update, and Delete. The connection form below keeps only the connection fields and loads from the selected profile. TLS, certificate, and debug logging options are grouped under Advanced. Profiles include host, port, authentication mode, username, TLS options, display mode, clipboard auto-sync, and auto-fullscreen. Existing profiles and drafts that stored color mode and quality separately are migrated to the combined display setting.

The status bar shows transient messages on the left. On the right it shows the active connection (host, port, TLS state, profile or manual source, and the server name), the live tunnel speed, and the master password status — clicking it opens the extension options.

Passwords are optional and are never stored as plaintext:

- Set a master password by clicking the master password status in the status bar or from `chrome://extensions` → Extension options.
- Only a PBKDF2-SHA-256 verifier is stored in persistent local storage for the master password.
- After a successful unlock, the master password is cached in `chrome.storage.session` and reused until the browser session ends or the master password changes/is removed.
- Saved profile passwords are encrypted with AES-256-GCM using a key derived from the master password.
- If no master password exists, saving a profile with a password offers to open options or continue without saving the password.
- Changing the master password re-encrypts all saved credentials.
- Removing it deletes all saved credentials but keeps the profiles.

Encryption protects local storage from casual inspection; it cannot protect against malicious extension code or a compromised browser profile.

## Connection modes

- **Plain VNC:** `secure` is off. This sends credentials and screen contents without transport encryption.
- **TLS-wrapped VNC:** `secure` is on. The native bridge performs TLS certificate verification before the RFB handshake.
- **Self-signed TLS:** available only when TLS is enabled and explicitly selected by the user.
- **VNC password:** RFB security type 2.
- **Apple Remote Desktop:** RFB security type 30, with fallback behavior implemented by `vnc-rs`.

The bridge uses a random per-boot token and an exact extension-origin allowlist. Missing or unexpected WebSocket origins are rejected before the upgrade.

### Bridge sandbox constraints

The `com.add0n.node` host runs `v1/core/ws-to-tls/ws-to-tls.js` inside a bare `vm` context whose only globals are `push`, `close`, `setTimeout`, `args`, a permission-gated `require`, and `connect`. There is no `setInterval`, `console`, or `process` in embedded mode; code that reaches for them throws inside the host, the session is dropped, and the tunnel hangs silently. The bridge therefore uses a self-rescheduling `setTimeout` ticker for its stats, and `ws-bridge-client.mjs` surfaces host exception reports instead of swallowing them. `test/sandbox.test.mjs` boots the bridge script under the exact same recipe to guard against regressions.

The host passes its own real `net` module through to the sandbox (name-gated `require`), so socket behavior matches plain Node — including `TCP_NODELAY`. The bridge applies `setNoDelay()` (the method, not the `noDelay` connect option: `tls.connect()` silently drops that option on most Node versions per nodejs/node#62003, and the option only exists since v16.15/v17.7) inside the connect callbacks and on every accepted browser socket, so interactive VNC traffic is never held for Nagle coalescing. A sandbox probe in `test/sandbox.test.mjs` asserts the passthrough provides callable `setNoDelay` on dialed and accepted sockets.

## Features

- RFB 3.3, 3.7, and 3.8 through a locally patched `vnc-rs` 0.6.1.
- Raw, CopyRect, Tight, RealVNC JPEG, ZRLE, and TRLE decoding.
- One shared Display selector in the normal toolbar and fullscreen overlay: Color — Auto, Color — Very Low, Color — Low, Color — Medium (default), Color — High, Color — Lossless, and Grayscale — Lossless.
- Adaptive quality in Color — Auto: the connection starts on the Medium wire quality, and the bridge's per-second tunnel statistics drive the live Tight JPEG quality hint between levels 0 and 9. Sustained throughput below ~750 Kbps steps the level down by two, sustained throughput above ~2.5 Mbps steps it back up; adjustments are rate-limited to one per four seconds and never trigger a full refresh. Color — Very Low pins quality level 1 for extreme links. The policy stays frozen until the server has demonstrated JPEG compression (any rect, incremental updates included), because ZRLE-only servers such as TigerVNC answer every quality level losslessly; the first JPEG rect unfreezes it.
- Live display switching using RFB encoding renegotiation. Every display mode negotiates the same 32-bit true-colour pixel format, so switches only re-send the encoding list and never require fence-synchronized pixel-format changes. Grayscale — Lossless is a client-side rendering filter: true-colour framebuffer updates are converted to Rec. 601 luminance locally, so grayscale works on any server without colour-map support. Server observations disable unsupported compressed Color choices, while Color — Lossless and Grayscale — Lossless remain available. RFB has no quality acknowledgement, so lossy JPEG support is inferred from actual full-update use of Tight or RealVNC JPEG; ZRLE-only updates leave the quality levels selectable (the server keeps answering with its preferred lossless encoding), and only uncompressed Raw updates treat quality as unavailable.
- Canvas rectangle updates, CopyRect, asynchronous JPEG decoding, remote cursor, and desktop resize events.
- Optional sticky spotlight (toolbar toggle, persisted per browser): while it is on, the Tight JPEG quality hint is pinned at maximum (level 9 / Q100) for the whole connection, so every damage pass renders sharp — including under a stationary cursor, which the RFB protocol cannot serve with per-region quality. Turning it off, changing the display mode, or disconnecting restores the mode's base quality (Color — Auto restores its last adapted level and the policy resumes). The Color — Auto bandwidth stepper pauses while the spotlight owns the hint. The trade-off is explicit: while enabled, a busy screen costs full High-quality bandwidth. On lossless modes the controls disable, and the tooltip notes when a session has not used JPEG yet.
- Pointer scaling, mouse buttons, wheel scrolling, keyboard input, fullscreen, full refresh, and Ctrl+Alt+Delete.
- Right/middle/left pointer button mapping and remote context menus.
- Clipboard send/receive: UTF-8 when the server supports the extended clipboard protocol (TigerVNC 1.10+, RealVNC 6+, UltraVNC), Latin-1 otherwise, with typographic quotes, dashes and ellipsis transliterated to Latin-1 equivalents and unsupported characters (emoji, CJK) dropped with a status note. The Paste button announces the text over the extended clipboard and presses Ctrl+V only after the server has taken it (with an unsolicited-send fallback for servers that never ask).
- Optional bidirectional clipboard auto-sync (toggle in the toolbar), with manual Copy and Paste buttons as fallbacks. Remote changes are written to the local clipboard; local changes observed while the extension tab is focused are pushed to the remote desktop (on extended-clipboard servers the text is delivered when the remote side reads the clipboard, on Latin-1 servers it is sent immediately). The server's first push of a session is treated as a stale baseline — and skipped — only while no pointer or keyboard input has been sent to the remote yet; duplicate pushes in either direction are skipped, and every transfer appears in the debug timeline with its size.
- Debug logging toggle under Advanced: it enables one `[vnc +ms]` console timeline covering the bridge dial, the RFB handshake stages (surfaced from `vnc-rs` tracing), connect timeouts, display-capability decisions and fallbacks, and the bridge's own dial logs. A watchdog also releases the quality-switch lock when a server never confirms a display mode change, so a stalled switch can no longer permanently disable quality selection.
- Persistent auto-fullscreen on Connect, with a tiny top-center reveal handle for the mini toolbar.
- Zoom out, zoom level, zoom in, and Fit controls in both normal and fullscreen views.
- Scrollbar and trackpad panning when zoomed above fit; Ctrl+wheel, Ctrl+plus/minus, and Ctrl+0 shortcuts.
- Connection profiles with optional encrypted saved credentials.

## Local vnc-rs patch

The Rust source at `/work/rust-vnc-client/vendor/vnc-rs` is a copy of upstream `vnc-rs` 0.6.1 with local extensions for combined display modes, Tight and RealVNC JPEG quality support, lossless fallback behavior, live `SetEncodings` renegotiation and quality adaptation, a response-driven spotlight arm mechanism, RFB Fence synchronization for safe runtime `SetPixelFormat` changes, indexed 8-bit server colormaps, indexed cursor decoding, and the extended clipboard pseudo-encoding (0xc0a1e5ce) for UTF-8 clipboard transfer plus single-byte Latin-1 CutText encoding and decoding. The extended clipboard receiver tolerates known server deviations: raw-deflate payloads, format bits without data pairs, and QEMU's undercounted compressed size that truncates the zlib stream after the text pair is already complete. The original MIT/Apache-2.0 licenses are preserved.

## Security notes

- Do not use plain VNC across untrusted networks.
- The bridge token and VNC password are kept out of logs. Profile passwords are stored only as AES-GCM ciphertext. The master password is never stored in persistent local storage; it is cached only in extension session storage after unlock.
- Debug logging stays off by default and, when enabled, only writes protocol diagnostics (host, port, TLS mode, negotiated RFB stages) to the DevTools console — never passwords, saved credentials, or the bridge token.
- The extension requests clipboard read/write, native messaging, and local storage permissions, plus an optional host permission for a remote bridge origin (requested at runtime, never granted by default).
- Remote desktop names and clipboard text are untrusted server data and are displayed as text, never HTML.

## Tests

```sh
cd /work/extension
node --test test/*.test.mjs
```

Rust formatting, Clippy, and tests run from `/work/rust-vnc-client`.

A live VNC server is still required for end-to-end browser testing. Load `/work/extension/v1` unpacked and test against TigerVNC, x11vnc, RealVNC-compatible servers, or macOS Screen Sharing.
