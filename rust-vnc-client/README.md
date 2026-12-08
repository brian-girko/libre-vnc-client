# Libre VNC Client WASM Core

Rust/WASM source for the VNC protocol engine used by `/work/extension/v1`.

## Layout

- `src/`: WASM bindings, WebSocket bridge transport, and Canvas renderer.
- `vendor/vnc-rs/`: locally patched `vnc-rs` 0.6.1 with live Tight and RealVNC JPEG quality selection, live quality adaptation (`QualityLevel` updates), the response-driven spotlight arm (raise hint → rectangle request → restore after the response), RFB Fence synchronization for runtime pixel-format changes, indexed 8-bit server colormaps, and indexed cursor decoding.
- Closed update loop: the engine re-arms the single outstanding incremental `FramebufferUpdateRequest` inside `complete_update` for every framebuffer update that carried framebuffer rectangles, so the next damage pass is pushed immediately instead of waiting for the 30 ms polling timer. Updates without framebuffer rectangles (cursor, desktop size, empty acknowledgements) and updates while a display-mode reconfiguration is pending release the slot without re-arming — the polling timer remains as the fallback for those and as a stall watchdog. `closed_loop_tests.rs` proves both halves on the wire.
- `scripts/build.mjs`: copies generated WASM bindings into the extension.
- `Cargo.toml` and `Cargo.lock`: Rust build configuration.

Browser extension runtime code, manifest, service worker, and native bridge live in `/work/extension/v1`; its tests live in `/work/extension/test` and its documentation in `/work/extension/README.md`.

## Build

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --locked
cargo build --release --target wasm32-unknown-unknown
wasm-bindgen --target web --out-dir pkg \
  target/wasm32-unknown-unknown/release/rust_vnc_client.wasm
npm run build
```

The final command copies `pkg/` into `/work/extension/v1/pkg`. Load `/work/extension/v1` directly in Chrome after this step.

## Verify

```sh
cargo fmt --all -- --check
cargo clippy --target wasm32-unknown-unknown --all-targets -- -D warnings
cargo test
cargo test --manifest-path vendor/vnc-rs/Cargo.toml quality_ --lib
cargo test --manifest-path vendor/vnc-rs/Cargo.toml spotlight --lib
node --check scripts/build.mjs
```

Generated `target/` and `pkg/` directories are ignored and can be removed for a source-only checkout.
