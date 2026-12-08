use futures::{SinkExt, StreamExt};
use serde_json::json;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio_with_wasm::time::{interval, timeout};
use wasm_bindgen_futures::spawn_local;
use ws_stream_wasm::{WsMessage, WsMeta, WsStream, WsStreamIo};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(12);
const READY_TIMEOUT: Duration = Duration::from_secs(15);
/// One tick past the 25 s handshake timeout: the tunnel monitor only needs to
/// cover the handshake window and must never outlive a failed connect.
const TUNNEL_MONITOR_TICKS: u32 = 26;

pub type BridgeIo = async_io_stream::IoStream<WsStreamIo, Vec<u8>>;

/// Byte counters shared between the tunnel wrapper and its monitor task.
struct TunnelStats {
    bytes_in: AtomicUsize,
    bytes_out: AtomicUsize,
    first_in_logged: AtomicBool,
    first_out_logged: AtomicBool,
}

impl TunnelStats {
    fn new() -> Self {
        Self {
            bytes_in: AtomicUsize::new(0),
            bytes_out: AtomicUsize::new(0),
            first_in_logged: AtomicBool::new(false),
            first_out_logged: AtomicBool::new(false),
        }
    }
}

/// Pass-through stream wrapper that logs tunnel traffic. This is ground truth
/// measured on the browser side of the WebSocket, independent of the bridge's
/// own (push-based) reporting: if these counters stay at zero, no server byte
/// crossed the tunnel, no matter what the bridge believes.
pub struct LoggedTunnel {
    inner: BridgeIo,
    stats: Arc<TunnelStats>,
}

impl AsyncRead for LoggedTunnel {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        let before = buf.filled().len();
        let poll = Pin::new(&mut this.inner).poll_read(cx, buf);
        if let Poll::Ready(Ok(())) = &poll {
            let read = buf.filled().len() - before;
            if read > 0 {
                let total = this.stats.bytes_in.fetch_add(read, Ordering::Relaxed) + read;
                if !this.stats.first_in_logged.swap(true, Ordering::Relaxed) {
                    log::info!(target: "vnc", "first {read} bytes read from the tunnel (total {total})");
                }
            }
        }
        poll
    }
}

impl AsyncWrite for LoggedTunnel {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let this = self.get_mut();
        let poll = Pin::new(&mut this.inner).poll_write(cx, buf);
        if let Poll::Ready(Ok(written)) = &poll {
            if *written > 0 {
                let total = this.stats.bytes_out.fetch_add(*written, Ordering::Relaxed) + *written;
                if !this.stats.first_out_logged.swap(true, Ordering::Relaxed) {
                    log::info!(target: "vnc", "first {written} bytes written to the tunnel (total {total})");
                }
            }
        }
        poll
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}

/// Watches the tunnel counters for the handshake window and reports total
/// silence once per second. If the server's banner had reached the browser,
/// `bytes_in` would be non-zero and this monitor goes quiet on its own.
async fn monitor_tunnel(stats: Arc<TunnelStats>) {
    let mut ticker = interval(Duration::from_secs(1));
    let mut ticks = 0_u32;
    while ticks < TUNNEL_MONITOR_TICKS {
        ticker.tick().await;
        ticks += 1;
        let down = stats.bytes_in.load(Ordering::Relaxed);
        if down == 0 {
            let up = stats.bytes_out.load(Ordering::Relaxed);
            if up == 0 {
                log::warn!(target: "vnc", "tunnel has carried no bytes for {ticks} s (neither direction)");
            } else {
                log::warn!(target: "vnc", "tunnel: sent {up} bytes to the server but received none for {ticks} s");
            }
        }
    }
}

pub async fn open(
    bridge_url: String,
    host: String,
    port: u16,
    secure: bool,
    allow_self_signed: bool,
) -> Result<(WsMeta, LoggedTunnel), String> {
    // The bridge URL carries the per-boot token, so it is never logged.
    log::info!(target: "vnc", "opening the native bridge websocket");
    let url = web_sys::Url::new(&bridge_url).map_err(|_| "Invalid bridge URL".to_owned())?;
    if url.protocol() != "ws:" || url.hostname() != "127.0.0.1" {
        return Err("The native bridge must use ws://127.0.0.1".to_owned());
    }

    let host = host.trim().to_owned();
    if host.is_empty() || host.len() > 253 || host.chars().any(char::is_control) {
        return Err("Enter a valid VNC host".to_owned());
    }
    if port == 0 {
        return Err("Enter a VNC port between 1 and 65535".to_owned());
    }

    let bridge_started = js_sys::Date::now();
    let (meta, mut stream) = timeout(CONNECT_TIMEOUT, WsMeta::connect(&bridge_url, None))
        .await
        .map_err(|_| {
            format!(
                "Timed out connecting to the native bridge after {} s",
                CONNECT_TIMEOUT.as_secs()
            )
        })?
        .map_err(|error| {
            log::error!(target: "vnc", "native bridge websocket failed: {error}");
            format!("Could not connect to the native bridge: {error}")
        })?;
    log::debug!(
        target: "vnc",
        "native bridge websocket connected in {:.0} ms",
        js_sys::Date::now() - bridge_started
    );

    log::info!(
        target: "vnc",
        "dialling {host}:{port} (TLS: {secure}, self-signed allowed: {allow_self_signed}) through the bridge"
    );
    let dial_started = js_sys::Date::now();
    let control = json!({
        "op": "open",
        "host": host,
        "port": port,
        "secure": secure,
        "allowSelfSigned": allow_self_signed
    });
    stream
        .send(WsMessage::Text(control.to_string()))
        .await
        .map_err(|error| format!("Could not send the bridge open request: {error}"))?;

    wait_until_ready(&mut stream, &host, port, secure, dial_started).await?;

    let stats = Arc::new(TunnelStats::new());
    spawn_local(monitor_tunnel(Arc::clone(&stats)));
    Ok((
        meta,
        LoggedTunnel {
            inner: stream.into_io(),
            stats,
        },
    ))
}

async fn wait_until_ready(
    stream: &mut WsStream,
    host: &str,
    port: u16,
    secure: bool,
    dial_started: f64,
) -> Result<(), String> {
    let message = timeout(READY_TIMEOUT, stream.next())
        .await
        .map_err(|_| {
            format!(
                "Timed out waiting for the VNC connection after {} s — the bridge could not reach {}:{} ({})",
                READY_TIMEOUT.as_secs(),
                host,
                port,
                if secure { "TLS" } else { "plaintext" }
            )
        })?
        .ok_or_else(|| "The native bridge closed before the VNC connection was ready".to_owned())?;

    match message {
        WsMessage::Text(text) => {
            let response: serde_json::Value = serde_json::from_str(&text)
                .map_err(|_| "The native bridge returned an invalid control response".to_owned())?;
            match response.get("op").and_then(|value| value.as_str()) {
                Some("ready") => {
                    log::info!(
                        target: "vnc",
                        "bridge reached {host}:{port} in {:.0} ms",
                        js_sys::Date::now() - dial_started
                    );
                    Ok(())
                }
                Some("error") => {
                    let message = response
                        .get("message")
                        .and_then(|value| value.as_str())
                        .unwrap_or("Unknown bridge error");
                    log::error!(target: "vnc", "bridge dial failed: {message}");
                    Err(message.to_owned())
                }
                _ => {
                    log::error!(target: "vnc", "unexpected bridge control response: {text}");
                    Err("Unexpected native bridge control response".to_owned())
                }
            }
        }
        WsMessage::Binary(_) => {
            Err("The native bridge sent VNC data before acknowledging the connection".to_owned())
        }
    }
}
