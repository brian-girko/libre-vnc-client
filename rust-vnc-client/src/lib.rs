//! Rust/WASM VNC client bindings for the Chrome extension UI.
#![cfg_attr(target_arch = "wasm32", deny(missing_docs))]

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
mod protocol;

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
mod pixels;

#[cfg(target_arch = "wasm32")]
mod canvas;
#[cfg(target_arch = "wasm32")]
mod transport;

#[cfg(target_arch = "wasm32")]
use std::cell::Cell;
#[cfg(target_arch = "wasm32")]
use std::time::Duration;

#[cfg(target_arch = "wasm32")]
use vnc::{VncClient, VncConnector, VncEvent, X11Event};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[cfg(target_arch = "wasm32")]
use std::cell::RefCell;

#[cfg(target_arch = "wasm32")]
use tokio::sync::mpsc;
#[cfg(target_arch = "wasm32")]
use tokio_with_wasm::time::{interval, sleep, timeout};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_futures::spawn_local;

#[cfg(target_arch = "wasm32")]
use protocol::DisplayMode;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = window, js_name = setConnectionState)]
    fn set_connection_state(state: &str);

    #[wasm_bindgen(js_namespace = window, js_name = setServerName)]
    fn set_server_name(name: &str);

    #[wasm_bindgen(js_namespace = window, js_name = notifyError)]
    fn notify_error(message: &str);

    #[wasm_bindgen(js_namespace = window, js_name = notifyClipboard)]
    fn notify_clipboard(text: &str);

    #[wasm_bindgen(js_namespace = window, js_name = notifyClipboardEncoding)]
    fn notify_clipboard_encoding(encoding: &str);

    #[wasm_bindgen(js_namespace = window, js_name = notifyBell)]
    fn notify_bell();

    #[wasm_bindgen(js_namespace = window, js_name = notifyDisplayMode)]
    fn notify_display_mode(mode: &str);

    #[wasm_bindgen(js_namespace = window, js_name = notifyDisplayCapabilities)]
    fn notify_display_capabilities(grayscale: bool, tight: bool, jpeg: bool, ready: bool);

    #[wasm_bindgen(js_namespace = window, js_name = notifyDisplayWarning)]
    fn notify_display_warning(message: &str);

    #[wasm_bindgen(js_namespace = window, js_name = notifyDisplayHint)]
    fn notify_display_hint(message: &str);

    #[wasm_bindgen(js_namespace = window, js_name = notifyDisplaySwitching)]
    fn notify_display_switching(switching: bool);

    #[wasm_bindgen(js_namespace = window, js_name = notifyQualityLevel)]
    fn notify_quality_level(level: u8);

    #[wasm_bindgen(js_namespace = console, js_name = log)]
    fn console_log(message: &str);

    #[wasm_bindgen(js_namespace = console, js_name = warn)]
    fn console_warn(message: &str);

    #[wasm_bindgen(js_namespace = console, js_name = error)]
    fn console_error(message: &str);
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static NEXT_ID: Cell<u32> = const { Cell::new(0) };
    static CURRENT_ID: Cell<u32> = const { Cell::new(0) };
    static CONNECTING: Cell<bool> = const { Cell::new(false) };
    static DISPLAY_MODE: Cell<DisplayMode> = const { Cell::new(DisplayMode::ColorMedium) };
    static REQUESTED_DISPLAY_MODE: Cell<DisplayMode> = const { Cell::new(DisplayMode::ColorMedium) };
    static DISPLAY_MODE_SWITCHING: Cell<bool> = const { Cell::new(false) };
    static TIGHT_CAPABILITY: Cell<Option<bool>> = const { Cell::new(None) };
    static JPEG_OBSERVED: Cell<bool> = const { Cell::new(false) };
    static SPOTLIGHT_HINT_QUEUED: Cell<bool> = const { Cell::new(false) };
    static SPOTLIGHT_HINT_SHOWN: Cell<bool> = const { Cell::new(false) };
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
    static DEBUG_LOGGING: Cell<bool> = const { Cell::new(false) };
    static LOG_START_MS: Cell<f64> = const { Cell::new(0.0) };
    static SWITCH_STARTED_MS: Cell<f64> = const { Cell::new(0.0) };
    static SPOTLIGHT: Cell<bool> = const { Cell::new(false) };
    /// True once the server announced extended-clipboard (UTF-8) support.
    static EXT_CLIPBOARD_UTF8: Cell<bool> = const { Cell::new(false) };
    /// Clipboard text waiting for the server's provide request.
    static PENDING_PASTE: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Clipboard text announced by the local-clipboard watcher, waiting for
    /// the server's provide request (no key events follow it).
    static PENDING_SYNC: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Milliseconds a display mode change may stay unconfirmed before the
/// watchdog releases the switch lock again.
#[cfg(target_arch = "wasm32")]
const SWITCH_TIMEOUT_MS: f64 = 10_000.0;

/// Grace period before the spotlight hint fires: servers that answer the
/// first full update losslessly but use JPEG right afterwards (x11vnc) must
/// not be flagged.
#[cfg(target_arch = "wasm32")]
const SPOTLIGHT_HINT_GRACE_SECS: u64 = 3;

/// Fires the spotlight hint only when the stream is still lossless after the
/// grace period. The check re-reads the live flags, so JPEG observation
/// during the wait, a spotlight toggle, or a disconnect all cancel it.
#[cfg(target_arch = "wasm32")]
async fn spotlight_hint_check() {
    sleep(Duration::from_secs(SPOTLIGHT_HINT_GRACE_SECS)).await;
    if !SPOTLIGHT_HINT_QUEUED.with(|value| value.get()) {
        // The session ended and reset the flags meanwhile.
        return;
    }
    if SESSION.with(|session| session.borrow().is_none())
        || !SPOTLIGHT.with(|value| value.get())
        || JPEG_OBSERVED.with(|value| value.get())
    {
        log::debug!(target: "vnc", "spotlight hint cancelled");
        return;
    }
    SPOTLIGHT_HINT_SHOWN.with(|value| value.set(true));
    log::info!(target: "vnc", "spotlight hint: the server stream stays lossless");
    notify_display_hint(
        "Spotlight is on, but this server has not used JPEG — the spotlight has no visible effect on lossless streams.",
    );
}

/// Console logger behind the Debug logging toggle. Every line carries a
/// `[vnc +<ms>]` stamp measured from the start of the current connect
/// attempt, and `vnc-rs` tracing events are surfaced through the same
/// implementation via its `log` fallback, so one stream shows the whole
/// handshake. All levels print at the default console level (never
/// `console.debug`), so the stream is complete without the DevTools
/// "Verbose" filter.
#[cfg(target_arch = "wasm32")]
struct ConsoleLogger;

#[cfg(target_arch = "wasm32")]
impl log::Log for ConsoleLogger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        DEBUG_LOGGING.with(|value| value.get()) && log::max_level() >= metadata.level()
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let elapsed = js_sys::Date::now() - LOG_START_MS.with(|value| value.get());
        let message = record.args().to_string();
        // The per-server-message trace is the only unbounded stream during a
        // live session (one line per Fence/FramebufferUpdate). Dropping it
        // keeps the timeline readable; every stage marker, capability
        // decision, spotlight arm, and per-second counter still prints.
        if message.starts_with("Server message got: ") {
            return;
        }
        let target = record.target();
        let line = if target == "vnc" {
            format!("[vnc +{elapsed:6.0}ms] {message}")
        } else {
            format!("[vnc +{elapsed:6.0}ms] {target}: {message}")
        };
        match record.level() {
            log::Level::Error => console_error(&line),
            log::Level::Warn => console_warn(&line),
            // Debug and Trace print at the default console level too: the
            // diagnostic stream must be complete without enabling the
            // DevTools "Verbose" filter, and the enabled lines are bounded
            // (stage markers, capability decisions, per-second tunnel counters).
            log::Level::Info | log::Level::Debug | log::Level::Trace => console_log(&line),
        }
    }

    fn flush(&self) {}
}

#[cfg(target_arch = "wasm32")]
struct Session {
    input: mpsc::Sender<X11Event>,
    _stop: mpsc::Sender<()>,
}

#[cfg(target_arch = "wasm32")]
fn next_id() -> u32 {
    NEXT_ID.with(|value| {
        let next = value.get().wrapping_add(1);
        value.set(next);
        next
    })
}

#[cfg(target_arch = "wasm32")]
fn ensure_active(id: u32) -> Result<(), String> {
    if CURRENT_ID.with(|value| value.get()) != id {
        Err("Connection cancelled".to_owned())
    } else {
        Ok(())
    }
}

#[cfg(target_arch = "wasm32")]
fn js_error(message: impl AsRef<str>) -> JsValue {
    JsValue::from_str(message.as_ref())
}

#[cfg(target_arch = "wasm32")]
fn active_display_mode() -> DisplayMode {
    DISPLAY_MODE.with(|value| value.get())
}

#[cfg(target_arch = "wasm32")]
fn set_display_switching(switching: bool) {
    DISPLAY_MODE_SWITCHING.with(|value| value.set(switching));
    SWITCH_STARTED_MS.with(|value| value.set(if switching { js_sys::Date::now() } else { 0.0 }));
    notify_display_switching(switching);
}

#[cfg(target_arch = "wasm32")]
fn reset_display_capabilities() {
    TIGHT_CAPABILITY.with(|value| value.set(None));
    JPEG_OBSERVED.with(|value| value.set(false));
    SPOTLIGHT_HINT_QUEUED.with(|value| value.set(false));
    SPOTLIGHT_HINT_SHOWN.with(|value| value.set(false));
}

#[cfg(target_arch = "wasm32")]
fn emit_display_capabilities(ready: bool) {
    let tight = TIGHT_CAPABILITY.with(|value| value.get()).unwrap_or(true);
    let jpeg = JPEG_OBSERVED.with(|value| value.get());
    // Grayscale is a client-side rendering filter, so it is always offered.
    notify_display_capabilities(true, tight, jpeg, ready);
}

/// Starts the WASM client and installs readable panic reporting.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(start)]
pub fn start() {
    console_error_panic_hook::set_once();
    // set_boxed_logger only succeeds once; repeated loads (module re-import)
    // keep the first logger, which is the same implementation.
    let _ = log::set_boxed_logger(Box::new(ConsoleLogger));
    log::set_max_level(log::LevelFilter::Off);
}

/// Enables or disables console debug logging for the VNC session.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = setDebugLogging)]
pub fn set_debug_logging(enabled: bool) {
    DEBUG_LOGGING.with(|value| value.set(enabled));
    log::set_max_level(if enabled {
        log::LevelFilter::Trace
    } else {
        log::LevelFilter::Off
    });
    if enabled {
        // A timeline starts when debug logging is turned on; connect()
        // re-stamps it for every new connection attempt.
        LOG_START_MS.with(|value| {
            if value.get() == 0.0 {
                value.set(js_sys::Date::now());
            }
        });
        log::info!(target: "vnc", "debug logging enabled");
    }
}

/// Connects to a VNC server through the authenticated local bridge.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = connect)]
#[allow(clippy::too_many_arguments)]
pub async fn connect(
    bridge_url: String,
    host: String,
    port: u16,
    secure: bool,
    allow_self_signed: bool,
    display: String,
    ard: bool,
    username: String,
    password: String,
) -> Result<(), JsValue> {
    let already_connecting = CONNECTING.with(|value| value.get());
    let already_connected = SESSION.with(|session| session.borrow().is_some());
    if already_connecting || already_connected {
        return Err(js_error("A VNC connection is already active"));
    }
    let requested_mode = DisplayMode::parse(&display).map_err(js_error)?;
    // Each connect attempt starts a fresh `[vnc +ms]` timeline in the console.
    LOG_START_MS.with(|value| value.set(js_sys::Date::now()));
    log::info!(
        target: "vnc",
        "connecting to {}:{port} (TLS: {secure}, self-signed allowed: {allow_self_signed}, ARD: {ard}, mode: {})",
        host.trim(),
        requested_mode.as_str()
    );

    let id = next_id();
    CONNECTING.with(|value| value.set(true));
    CURRENT_ID.with(|value| value.set(id));
    REQUESTED_DISPLAY_MODE.with(|value| value.set(requested_mode));
    DISPLAY_MODE.with(|value| value.set(requested_mode));
    set_display_switching(false);
    reset_display_capabilities();
    set_connection_state("connecting");

    match connect_inner(
        id,
        bridge_url,
        host,
        port,
        secure,
        allow_self_signed,
        requested_mode,
        ard,
        username,
        password,
    )
    .await
    {
        Ok(()) => {
            CONNECTING.with(|value| value.set(false));
            Ok(())
        }
        Err(message) => {
            CONNECTING.with(|value| value.set(false));
            let was_current = CURRENT_ID.with(|value| value.get()) == id;
            if was_current {
                CURRENT_ID.with(|value| value.set(0));
                set_connection_state("disconnected");
            }
            Err(js_error(message))
        }
    }
}

#[cfg(target_arch = "wasm32")]
#[allow(clippy::too_many_arguments)]
async fn connect_inner(
    id: u32,
    bridge_url: String,
    host: String,
    port: u16,
    secure: bool,
    allow_self_signed: bool,
    initial_mode: DisplayMode,
    ard: bool,
    username: String,
    password: String,
) -> Result<(), String> {
    if ard && username.trim().is_empty() {
        return Err("Apple Remote Desktop authentication requires a username".to_owned());
    }

    ensure_active(id)?;
    let (meta, stream) = transport::open(bridge_url, host, port, secure, allow_self_signed).await?;
    ensure_active(id)?;

    let display = protocol::display_config(initial_mode)?;
    log::info!(
        target: "vnc",
        "RFB handshake starting: mode {} with {} encodings",
        initial_mode.as_str(),
        display.encodings.len()
    );
    let auth_password = password.clone();
    let mut connector = VncConnector::new(stream).set_auth_method(async move {
        if auth_password.is_empty() {
            Err(vnc::VncError::NoPassword)
        } else {
            Ok(auth_password)
        }
    });
    for encoding in display.encodings {
        connector = connector.add_encoding(encoding);
    }
    connector = connector
        .allow_shared(true)
        .set_pixel_format(display.pixel_format)
        .set_display_status_probe(true);

    if ard {
        connector = connector.set_ard_credentials(username, password);
    }

    let state = connector.build().map_err(|error| error.to_string())?;
    let state = timeout(Duration::from_secs(25), state.try_start())
        .await
        .map_err(|_| {
            "Timed out during the VNC handshake after 25 s — the server stopped responding during negotiation. Enable Debug logging to see how far it got."
                .to_owned()
        })?
        .map_err(|error| {
            log::error!(target: "vnc", "RFB handshake failed: {error}");
            error.to_string()
        })?;
    ensure_active(id)?;

    let client = state.finish().map_err(|error| error.to_string())?;
    if CURRENT_ID.with(|value| value.get()) != id {
        let _ = client.close().await;
        return Ok(());
    }
    log::info!(
        target: "vnc",
        "RFB handshake completed (server: {})",
        client.server_name()
    );

    let canvas = canvas::Canvas::new(initial_mode.is_grayscale()).map_err(|error| {
        error
            .as_string()
            .unwrap_or_else(|| "Could not initialize the VNC canvas".to_owned())
    })?;
    let (input_tx, input_rx) = mpsc::channel::<X11Event>(256);
    let (stop_tx, stop_rx) = mpsc::channel::<()>(1);

    SESSION.with(|session| {
        *session.borrow_mut() = Some(Session {
            input: input_tx,
            _stop: stop_tx,
        });
    });
    reset_extended_clipboard();

    let event_client = client.clone();
    spawn_local(run_session(
        id,
        event_client,
        canvas,
        meta,
        input_rx,
        stop_rx,
    ));
    set_server_name(client.server_name());
    set_connection_state("connected");
    notify_display_mode(initial_mode.as_str());
    emit_display_capabilities(false);
    log::info!(target: "vnc", "session started");
    Ok(())
}

#[cfg(target_arch = "wasm32")]
async fn request_display_mode(client: &VncClient, mode: DisplayMode) -> Result<(), String> {
    let display = protocol::display_config(mode)?;
    log::info!(
        target: "vnc",
        "requesting display mode {} (active: {})",
        mode.as_str(),
        active_display_mode().as_str()
    );
    REQUESTED_DISPLAY_MODE.with(|value| value.set(mode));
    set_display_switching(true);
    client
        .input(X11Event::DisplayMode {
            pixel_format: display.pixel_format,
            encodings: display.encodings,
        })
        .await
        .map_err(|error| error.to_string())?;
    Ok(())
}

#[cfg(target_arch = "wasm32")]
async fn fallback_to_color_lossless(client: &VncClient, warning: &str) {
    if DISPLAY_MODE_SWITCHING.with(|value| value.get()) {
        return;
    }
    log::warn!(target: "vnc", "falling back to Color — Lossless: {warning}");
    notify_display_warning(warning);
    if let Err(error) = request_display_mode(client, DisplayMode::ColorLossless).await {
        set_display_switching(false);
        REQUESTED_DISPLAY_MODE.with(|value| value.set(active_display_mode()));
        notify_display_warning(&format!("Could not switch to Color — Lossless: {error}"));
        notify_display_mode(active_display_mode().as_str());
    }
}

/// Watchdog for quality switching: if the server never acknowledges a display
/// mode change, the switching flag would stay set forever and lock the
/// quality selectors. Release the lock, log the stall, and tell the user.
#[cfg(target_arch = "wasm32")]
async fn release_stuck_display_switch() {
    let started = SWITCH_STARTED_MS.with(|value| value.get());
    if started <= 0.0 || js_sys::Date::now() - started < SWITCH_TIMEOUT_MS {
        return;
    }
    log::warn!(
        target: "vnc",
        "display mode change was not confirmed within 10 s; releasing the switch lock"
    );
    REQUESTED_DISPLAY_MODE.with(|value| value.set(active_display_mode()));
    set_display_switching(false);
    notify_display_warning(
        "The server did not confirm the display mode change in time. Quality switching is available again.",
    );
    notify_display_mode(active_display_mode().as_str());
}

#[cfg(target_arch = "wasm32")]
async fn handle_display_status(client: &VncClient, ready: bool) -> bool {
    let mode = active_display_mode();
    let mut fallback_started = false;
    if ready && !mode.is_grayscale() && mode != DisplayMode::ColorLossless {
        let tight = TIGHT_CAPABILITY.with(|value| value.get());
        if tight == Some(false)
            && REQUESTED_DISPLAY_MODE.with(|value| value.get()) == active_display_mode()
        {
            fallback_to_color_lossless(
                client,
                "The server sent the full update uncompressed, so lossy quality levels are unavailable. Switched to Color — Lossless.",
            )
            .await;
            fallback_started = true;
        }
    }
    emit_display_capabilities(ready);
    fallback_started
}

/// Marks JPEG compression as observed for the session and reports it to the
/// UI once. Incremental updates count too, unlike the per-full-update
/// DisplayStatus observation, so ZRLE-preferred servers stay distinguishable
/// from servers that simply have not sent photographic damage yet.
#[cfg(target_arch = "wasm32")]
fn observe_jpeg() {
    if !JPEG_OBSERVED.with(|value| value.get()) {
        JPEG_OBSERVED.with(|value| value.set(true));
        log::info!(target: "vnc", "jpeg compression observed");
        emit_display_capabilities(false);
    }
}

/// Clipboard input events never end the session when delivery fails: the
/// paste button reports its own status and a retried paste can follow later.
#[cfg(target_arch = "wasm32")]
fn is_clipboard_event(event: &X11Event) -> bool {
    matches!(
        event,
        X11Event::CopyText(_)
            | X11Event::ExtClipboardCaps
            | X11Event::ExtClipboardNotify
            | X11Event::ExtClipboardRequest
            | X11Event::ExtClipboardProvide(_)
    )
}

/// Gives buffered pointer/key events priority over the next framebuffer
/// update: every event already accepted by the input queue is flushed to the
/// wire before rendering work (such as a JPEG decode) can delay it. Mirrors
/// the main loop's failure handling: display-mode and adaptive-quality
/// events are best effort, anything else is fatal. Returns true when a fatal
/// input error ends the session.
#[cfg(target_arch = "wasm32")]
async fn drain_pending_input(
    input_rx: &mut mpsc::Receiver<X11Event>,
    client: &VncClient,
) -> bool {
    while let Ok(event) = input_rx.try_recv() {
        let is_display_mode = matches!(&event, X11Event::DisplayMode { .. });
        let is_adaptive = matches!(
            &event,
            X11Event::QualityLevel(_) | X11Event::SpotlightArm { .. }
        );
        // Clipboard messages are best effort too: a failed or dropped
        // clipboard update must never end the session.
        let is_clipboard = is_clipboard_event(&event);
        let applied_quality = if let X11Event::QualityLevel(level) = &event {
            Some(*level)
        } else {
            None
        };
        if let Err(error) = client.input(event).await {
            if is_display_mode {
                log::warn!(target: "vnc", "display mode change failed: {error}");
                notify_error(&error.to_string());
                set_display_switching(false);
                REQUESTED_DISPLAY_MODE.with(|value| value.set(active_display_mode()));
                continue;
            }
            if is_adaptive {
                log::warn!(target: "vnc", "adaptive quality update failed: {error}");
                continue;
            }
            if is_clipboard {
                log::warn!(target: "vnc", "clipboard update failed: {error}");
                continue;
            }
            log::error!(target: "vnc", "input delivery failed: {error}");
            notify_error(&error.to_string());
            return true;
        }
        if let Some(level) = applied_quality {
            log::info!(target: "vnc", "quality level {level} applied");
            notify_quality_level(level);
        }
    }
    false
}

#[cfg(target_arch = "wasm32")]
async fn run_session(
    id: u32,
    client: VncClient,
    canvas: canvas::Canvas,
    meta: ws_stream_wasm::WsMeta,
    mut input_rx: mpsc::Receiver<X11Event>,
    mut stop_rx: mpsc::Receiver<()>,
) {
    let mut refresh = interval(Duration::from_millis(protocol::REFRESH_TICK_MS));
    let mut refresh_ticks = 0_u32;

    loop {
        // Input first: flush everything the queue already holds before the
        // select below can spend time on framebuffer work.
        if drain_pending_input(&mut input_rx, &client).await {
            break;
        }
        tokio::select! {
            _ = stop_rx.recv() => break,
            input = input_rx.recv() => {
                let Some(event) = input else { break };
                let is_display_mode = matches!(&event, X11Event::DisplayMode { .. });
                // Adaptive-quality inputs are best effort: a rejected or
                // skipped adjustment must never end the session.
                let is_adaptive = matches!(
                    &event,
                    X11Event::QualityLevel(_) | X11Event::SpotlightArm { .. }
                );
                // Clipboard messages share the best-effort treatment.
                let is_clipboard = is_clipboard_event(&event);
                let mut applied_quality = None;
                if let X11Event::QualityLevel(level) = &event {
                    applied_quality = Some(*level);
                }
                if let Err(error) = client.input(event).await {
                    if is_display_mode {
                        log::warn!(target: "vnc", "display mode change failed: {error}");
                        notify_error(&error.to_string());
                        set_display_switching(false);
                        REQUESTED_DISPLAY_MODE.with(|value| value.set(active_display_mode()));
                        continue;
                    }
                    if is_adaptive {
                        log::warn!(target: "vnc", "adaptive quality update failed: {error}");
                        if applied_quality.is_some() {
                            notify_display_warning(&format!("The quality adjustment was rejected: {error}"));
                        }
                        continue;
                    }
                    if is_clipboard {
                        log::warn!(target: "vnc", "clipboard update failed: {error}");
                        continue;
                    }
                    log::error!(target: "vnc", "input delivery failed: {error}");
                    notify_error(&error.to_string());
                    break;
                }
                if let Some(level) = applied_quality {
                    log::info!(target: "vnc", "quality level {level} applied");
                    notify_quality_level(level);
                }
            }
            event = client.recv_event() => {
                match event {
                    Ok(VncEvent::ColorMapUpdated(_)) => {
                        // Colour maps only accompany indexed pixel formats,
                        // which are never requested now that grayscale is a
                        // client-side rendering filter.
                        continue;
                    }
                    Ok(VncEvent::FenceSupport { sync_next }) => {
                        log::debug!(target: "vnc", "server fence support received (sync_next: {sync_next})");
                        continue;
                    }
                    Ok(VncEvent::DisplayStatus {
                        grayscale_supported: _,
                        tight_observed,
                        jpeg_observed,
                        framebuffer_observed: _,
                        raw_observed,
                        full_update,
                    }) => {
                        log::debug!(
                            target: "vnc",
                            "display status: mode {} full_update={full_update} tight={tight_observed} raw={raw_observed} jpeg={jpeg_observed}",
                            active_display_mode().as_str()
                        );
                        if tight_observed {
                            TIGHT_CAPABILITY.with(|value| value.set(Some(true)));
                        } else if raw_observed {
                            TIGHT_CAPABILITY.with(|value| value.set(Some(false)));
                        }
                        if jpeg_observed {
                            JPEG_OBSERVED.with(|value| value.set(true));
                        }
                        if full_update
                            && !JPEG_OBSERVED.with(|value| value.get())
                            && SPOTLIGHT.with(|value| value.get())
                            && !SPOTLIGHT_HINT_QUEUED.with(|value| value.get())
                            && !SPOTLIGHT_HINT_SHOWN.with(|value| value.get())
                        {
                            // Do not warn on the spot: servers such as x11vnc
                            // answer the first full update with ZRLE and use
                            // JPEG milliseconds later. The grace-period check
                            // below only fires when the stream stays lossless.
                            SPOTLIGHT_HINT_QUEUED.with(|value| value.set(true));
                            log::debug!(target: "vnc", "spotlight hint check scheduled: the first full update used no JPEG");
                            spawn_local(spotlight_hint_check());
                        }
                        // ZRLE-only updates do not prove whether the server
                        // would use lossy JPEG under another quality level, so
                        // the capability stays unknown: the quality levels
                        // remain selectable and the server simply keeps
                        // answering with the encoding it prefers. Only
                        // uncompressed Raw updates rule lossy out.
                        let status_ready = full_update && (tight_observed || raw_observed);
                        if full_update && !status_ready {
                            log::debug!(
                                target: "vnc",
                                "full update without Tight/JPEG/Raw rects; lossy support stays unknown and quality levels remain available"
                            );
                        }
                        let quality_fallback =
                            handle_display_status(&client, status_ready).await;
                        if full_update
                            && !quality_fallback
                            && REQUESTED_DISPLAY_MODE.with(|value| value.get())
                                == active_display_mode()
                        {
                            set_display_switching(false);
                        }
                        continue;
                    }
                    Ok(VncEvent::DisplayWarning(message)) => {
                        notify_display_warning(&message);
                        continue;
                    }
                    Ok(VncEvent::ExtClipboardCaps { actions, formats }) => {
                        EXT_CLIPBOARD_UTF8.with(|value| value.set(true));
                        log::info!(
                            target: "vnc",
                            "extended clipboard supported (actions {actions:#010x}, formats {formats:#010x})"
                        );
                        notify_clipboard_encoding("utf8");
                        // Answer with this client's capabilities so the
                        // server knows the zero unsolicited-size contract.
                        if let Err(error) = client.input(X11Event::ExtClipboardCaps).await {
                            log::warn!(target: "vnc", "extended clipboard caps reply failed: {error}");
                        }
                        continue;
                    }
                    Ok(VncEvent::ExtClipboardNotify { formats }) => {
                        // The server's clipboard changed; fetch the UTF-8 text.
                        if formats & 0x1 != 0 {
                            if let Err(error) = client.input(X11Event::ExtClipboardRequest).await {
                                log::warn!(target: "vnc", "extended clipboard request failed: {error}");
                            }
                        }
                        continue;
                    }
                    Ok(VncEvent::ExtClipboardRequest { formats }) => {
                        // The server wants clipboard data: a pending paste is
                        // followed by the Ctrl+V pair, a watcher sync only
                        // delivers the text.
                        if formats & 0x1 == 0 {
                            continue;
                        }
                        let pending = PENDING_PASTE.with(|slot| slot.borrow_mut().take());
                        if let Some(text) = pending {
                            log::debug!(target: "vnc", "paste: providing {} bytes on request", text.len());
                            if let Err(error) =
                                client.input(X11Event::ExtClipboardProvide(text)).await
                            {
                                log::warn!(target: "vnc", "extended clipboard provide failed: {error}");
                                continue;
                            }
                            for (keysym, down) in PASTE_KEY_EVENTS {
                                if let Err(error) = client
                                    .input(X11Event::KeyEvent((keysym, down).into()))
                                    .await
                                {
                                    log::warn!(target: "vnc", "paste key delivery failed: {error}");
                                    break;
                                }
                            }
                            continue;
                        }
                        let pending = PENDING_SYNC.with(|slot| slot.borrow_mut().take());
                        if let Some(text) = pending {
                            log::debug!(target: "vnc", "clipboard sync: providing {} bytes on request", text.len());
                            if let Err(error) =
                                client.input(X11Event::ExtClipboardProvide(text)).await
                            {
                                log::warn!(target: "vnc", "extended clipboard provide failed: {error}");
                            }
                            continue;
                        }
                        log::debug!(target: "vnc", "extended clipboard request without pending clipboard data");
                        continue;
                    }
                    Ok(VncEvent::ExtClipboardProvide { text }) => {
                        // The wire format uses CRLF pairs; normalize so the
                        // local clipboard matches what plain CutText delivers.
                        log::debug!(target: "vnc", "clipboard received: {} bytes over the extended clipboard", text.len());
                        notify_clipboard(&text.replace("\r\n", "\n"));
                        continue;
                    }
                    Ok(event) if matches!(&event, VncEvent::DisplayModeApplied(_)) => {
                        if let Err(error) = handle_event(event, &canvas).await {
                            notify_error(&error.into_js().as_string().unwrap_or_default());
                            break;
                        }
                        if let Err(error) = client.input(X11Event::FullRefresh).await {
                            notify_error(&error.to_string());
                            break;
                        }
                        continue;
                    }
                    Ok(event) => {
                        if let Err(error) = handle_event(event, &canvas).await {
                            let message = error
                                .into_js()
                                .as_string()
                                .unwrap_or_else(|| "VNC rendering failed".to_owned());
                            log::error!(target: "vnc", "render failed: {message}");
                            notify_error(&message);
                            break;
                        }
                    }
                    Err(error) => {
                        log::error!(target: "vnc", "connection error: {error}");
                        notify_error(&error.to_string());
                        break;
                    }
                }
            }
            _ = refresh.tick() => {
                if DISPLAY_MODE_SWITCHING.with(|value| value.get()) {
                    release_stuck_display_switch().await;
                    continue;
                }
                refresh_ticks += 1;
                if refresh_ticks < protocol::REFRESH_TICK_COUNT {
                    continue;
                }
                refresh_ticks = 0;
                if let Err(error) = client.input(X11Event::Refresh).await {
                    notify_error(&error.to_string());
                    break;
                }
            }
        }
    }

    let _ = client.close().await;
    let _ = timeout(Duration::from_secs(2), meta.close()).await;
    log::info!(target: "vnc", "session ended; connection closed");
    let is_current = CURRENT_ID.with(|value| value.get()) == id;
    if is_current {
        SESSION.with(|session| *session.borrow_mut() = None);
        CURRENT_ID.with(|value| value.set(0));
        set_display_switching(false);
        reset_extended_clipboard();
        reset_display_capabilities();
        set_server_name("");
        set_connection_state("disconnected");
    }
}

#[cfg(target_arch = "wasm32")]
async fn handle_event(event: VncEvent, canvas: &canvas::Canvas) -> Result<(), canvas::CanvasError> {
    match event {
        VncEvent::SetResolution(screen) => {
            canvas.resize(screen.width as u32, screen.height as u32)?;
            Ok(())
        }
        VncEvent::DesktopUpdate(update) => {
            if let Some(layout) = update.layout {
                canvas.resize(layout.width as u32, layout.height as u32)?;
            }
            Ok(())
        }
        VncEvent::SetPixelFormat(_) => Ok(()),
        VncEvent::ColorMapUpdated(_) => Ok(()),
        VncEvent::DisplayModeApplied(pixel_format) => {
            let mode = REQUESTED_DISPLAY_MODE.with(|value| value.get());
            log::info!(
                target: "vnc",
                "display mode applied: {}",
                mode.as_str()
            );
            // Every mode negotiates the same true-colour pixel format, so a
            // display-mode switch is always an encoding-only change and the
            // applied format is never indexed.
            debug_assert_ne!(pixel_format.true_color_flag, 0);
            canvas.set_grayscale(mode.is_grayscale());
            DISPLAY_MODE.with(|value| value.set(mode));
            set_display_switching(false);
            notify_display_mode(mode.as_str());
            emit_display_capabilities(true);
            Ok(())
        }
        VncEvent::RawImage(rect, data) => canvas.draw(rect, data),
        VncEvent::Copy(dst, src) => canvas.copy(dst, src).map_err(Into::into),
        VncEvent::JpegImage(rect, data) => {
            observe_jpeg();
            canvas::decode_jpeg_with_deadline(canvas, rect, data).await?;
            Ok(())
        }
        VncEvent::SetCursor(rect, data) => canvas.cursor(rect, data).map_err(Into::into),
        VncEvent::Bell => {
            notify_bell();
            Ok(())
        }
        VncEvent::Text(text) => {
            log::debug!(target: "vnc", "clipboard received: {} bytes via plain CutText", text.len());
            notify_clipboard(&text);
            Ok(())
        }
        VncEvent::DisplayModeFailed(message) => {
            log::warn!(target: "vnc", "display mode change rejected: {message}");
            set_display_switching(false);
            REQUESTED_DISPLAY_MODE.with(|value| value.set(active_display_mode()));
            notify_display_warning(&message);
            notify_display_mode(active_display_mode().as_str());
            Ok(())
        }
        VncEvent::FenceSupport { .. }
        | VncEvent::DisplayStatus { .. }
        | VncEvent::DisplayWarning(_) => Ok(()),
        VncEvent::Error(message) => Err(canvas::CanvasError::Js(js_error(message))),
        _ => Ok(()),
    }
}

/// Closes the current VNC session and releases the native bridge.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = disconnect)]
pub fn disconnect() {
    log::debug!(target: "vnc", "disconnect requested");
    CURRENT_ID.with(|value| value.set(0));
    CONNECTING.with(|value| value.set(false));
    set_display_switching(false);
    reset_extended_clipboard();
    SESSION.with(|session| *session.borrow_mut() = None);
    reset_display_capabilities();
    set_server_name("");
    set_connection_state("disconnected");
}

#[cfg(target_arch = "wasm32")]
fn send_input(event: X11Event) -> Result<(), JsValue> {
    SESSION.with(|session| {
        let borrowed = session.borrow();
        let active = borrowed
            .as_ref()
            .ok_or_else(|| js_error("Not connected to a VNC server"))?;
        match active.input.try_send(event) {
            Ok(()) => Ok(()),
            Err(error) => {
                // The frontend retries a full queue and gives up on a closed
                // one, so the two causes must be distinguishable by message.
                let message = match &error {
                    mpsc::error::TrySendError::Full(_) => "The VNC input queue is full",
                    mpsc::error::TrySendError::Closed(_) => "The VNC input queue is closed",
                };
                log::debug!(target: "vnc", "input rejected: {message}");
                Err(js_error(message))
            }
        }
    })
}

/// Sends a pointer event using remote framebuffer coordinates.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = sendPointer)]
pub fn send_pointer(x: u16, y: u16, buttons: u8) -> Result<(), JsValue> {
    send_input(X11Event::PointerEvent((x, y, buttons).into()))
}

/// Sends an X11 keysym press or release.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = sendKey)]
pub fn send_key(keycode: u32, down: bool) -> Result<(), JsValue> {
    send_input(X11Event::KeyEvent((keycode, down).into()))
}

#[cfg(target_arch = "wasm32")]
fn validate_clipboard(text: &str) -> Result<(), JsValue> {
    if text.len() > 1024 * 1024 {
        return Err(js_error(format!(
            "Clipboard text exceeds the VNC 1 MiB limit ({} bytes)",
            text.len()
        )));
    }
    if text.chars().any(|character| character as u32 > 0xff) {
        return Err(js_error("VNC clipboard text must use Latin-1 characters"));
    }
    Ok(())
}

/// Sends Latin-1 clipboard text to the VNC server without pasting it.
#[cfg(target_arch = "wasm32")]
/// Puts clipboard text on the remote desktop without pressing any keys.
///
/// On extended-clipboard servers the text is announced as UTF-8 and delivered
/// when the remote side actually reads the clipboard; on Latin-1-only servers
/// it is sent immediately as plain CutText. Characters outside Latin-1 must
/// have been transliterated by the caller.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = sendClipboard)]
pub fn send_clipboard(text: String) -> Result<(), JsValue> {
    if text.len() > 1024 * 1024 {
        return Err(js_error(format!(
            "Clipboard text exceeds the VNC 1 MiB limit ({} bytes)",
            text.len()
        )));
    }
    if EXT_CLIPBOARD_UTF8.with(|value| value.get()) {
        PENDING_SYNC.with(|slot| *slot.borrow_mut() = Some(text.clone()));
        send_input(X11Event::ExtClipboardNotify)?;
        log::debug!(target: "vnc", "clipboard sync: announced {} bytes over the extended clipboard", text.len());
        Ok(())
    } else {
        validate_clipboard(&text)?;
        log::debug!(target: "vnc", "clipboard sync: sending {} bytes through the Latin-1 clipboard", text.len());
        send_input(X11Event::CopyText(text))
    }
}

/// The Ctrl+V keysym sequence applied after the server's clipboard was set.
#[cfg(target_arch = "wasm32")]
const PASTE_KEY_EVENTS: [(u32, bool); 4] = [
    (0xffe3, true),
    (0x76, true),
    (0x76, false),
    (0xffe3, false),
];

/// Sends clipboard text and then presses Ctrl+V on the remote desktop.
///
/// When the server supports the extended clipboard protocol the text travels
/// as UTF-8: the flow announces the text, the server asks for it, and the
/// provide answer is followed by the Ctrl+V pair. A watchdog covers servers
/// that never send the request. Everything else goes through the plain
/// Latin-1 CutText path, which rejects characters Latin-1 cannot represent.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = pasteClipboard)]
pub fn paste_clipboard(text: String) -> Result<(), JsValue> {
    if text.len() > 1024 * 1024 {
        return Err(js_error(format!(
            "Clipboard text exceeds the VNC 1 MiB limit ({} bytes)",
            text.len()
        )));
    }
    if EXT_CLIPBOARD_UTF8.with(|value| value.get()) {
        PENDING_PASTE.with(|slot| *slot.borrow_mut() = Some(text.clone()));
        send_input(X11Event::ExtClipboardNotify)?;
        spawn_local(paste_provide_watchdog());
        log::debug!(target: "vnc", "paste: announced {} bytes over the extended clipboard", text.len());
        Ok(())
    } else {
        validate_clipboard(&text)?;
        log::debug!(target: "vnc", "paste: sending {} bytes through the Latin-1 clipboard", text.len());
        send_input(X11Event::CopyText(text))?;
        for (keysym, down) in PASTE_KEY_EVENTS {
            send_input(X11Event::KeyEvent((keysym, down).into()))?;
        }
        Ok(())
    }
}

/// Fallback for servers that answer the announce but never request the text:
/// after a short wait the text is sent unsolicited, still followed by Ctrl+V.
/// The pending slot makes the request-driven path and this watchdog mutually
/// exclusive, so the text and the key sequence are only delivered once.
#[cfg(target_arch = "wasm32")]
async fn paste_provide_watchdog() {
    sleep(Duration::from_millis(400)).await;
    let text = PENDING_PASTE.with(|slot| slot.borrow_mut().take());
    let Some(text) = text else {
        return;
    };
    log::debug!(target: "vnc", "paste: no provide request arrived, sending unsolicited");
    if send_input(X11Event::ExtClipboardProvide(text.clone())).is_err() {
        return;
    }
    for (keysym, down) in PASTE_KEY_EVENTS {
        if send_input(X11Event::KeyEvent((keysym, down).into())).is_err() {
            return;
        }
    }
}

/// Resets the extended-clipboard session state.
#[cfg(target_arch = "wasm32")]
fn reset_extended_clipboard() {
    EXT_CLIPBOARD_UTF8.with(|value| value.set(false));
    PENDING_PASTE.with(|slot| *slot.borrow_mut() = None);
    PENDING_SYNC.with(|slot| *slot.borrow_mut() = None);
}

/// Switches the live RFB pixel format and encoding set.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = setDisplayMode)]
pub fn set_display_mode(display: String) -> Result<(), JsValue> {
    let mode = DisplayMode::parse(&display).map_err(js_error)?;
    if DISPLAY_MODE_SWITCHING.with(|value| value.get()) {
        log::debug!(
            target: "vnc",
            "display mode change rejected: a switch to {} is still in progress",
            REQUESTED_DISPLAY_MODE.with(|value| value.get()).as_str()
        );
        return Err(js_error("A display mode change is already in progress"));
    }
    let config = protocol::display_config(mode).map_err(js_error)?;
    log::info!(
        target: "vnc",
        "display mode change queued: {} -> {}",
        active_display_mode().as_str(),
        mode.as_str()
    );
    REQUESTED_DISPLAY_MODE.with(|value| value.set(mode));
    set_display_switching(true);
    if let Err(error) = send_input(X11Event::DisplayMode {
        pixel_format: config.pixel_format,
        encodings: config.encodings,
    }) {
        log::error!(target: "vnc", "display mode change could not be queued");
        set_display_switching(false);
        REQUESTED_DISPLAY_MODE.with(|value| value.set(active_display_mode()));
        return Err(error);
    }
    Ok(())
}

/// Requests a complete framebuffer update.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = fullRefresh)]
pub fn full_refresh() -> Result<(), JsValue> {
    send_input(X11Event::FullRefresh)
}

/// Adapts the live Tight JPEG quality hint without renegotiating the display
/// mode. Used by the Color — Auto policy; only valid while a lossy display
/// mode is active and no display mode switch is in progress.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = setQualityLevel)]
pub fn set_quality_level(level: u8) -> Result<(), JsValue> {
    if level > 9 {
        return Err(js_error("The quality level must be between 0 and 9"));
    }
    if SESSION.with(|session| session.borrow().is_none()) {
        return Err(js_error("Not connected to a VNC server"));
    }
    if DISPLAY_MODE_SWITCHING.with(|value| value.get()) {
        return Err(js_error("A display mode change is already in progress"));
    }
    if active_display_mode().quality().is_none() {
        return Err(js_error(
            "Quality adaptation requires a lossy Color display mode",
        ));
    }
    send_input(X11Event::QualityLevel(level))
}

/// Enables or disables the cursor spotlight: a small box around the pointer
/// is refreshed at high quality between regular updates. Best effort — it
/// stays idle in lossless modes and on servers that coalesce update requests.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = setSpotlight)]
pub fn set_spotlight(enabled: bool) {
    SPOTLIGHT.with(|value| value.set(enabled));
    log::debug!(
        target: "vnc",
        "spotlight {}",
        if enabled { "enabled" } else { "disabled" }
    );
}

/// Sends the Ctrl+Alt+Delete key sequence.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = ctrlAltDelete)]
pub fn ctrl_alt_delete() -> Result<(), JsValue> {
    for (keycode, down) in [
        (0xffe3, true),
        (0xffe9, true),
        (0xffff, true),
        (0xffff, false),
        (0xffe9, false),
        (0xffe3, false),
    ] {
        send_key(keycode, down)?;
    }
    Ok(())
}
