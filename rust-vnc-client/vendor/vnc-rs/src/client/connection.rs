use futures::TryStreamExt;
use tokio_stream::wrappers::ReceiverStream;

use std::{
    future::Future,
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc, Mutex as StdMutex,
    },
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::{
        mpsc::{channel, error::TryRecvError, Receiver, Sender},
        oneshot, Mutex,
    },
};
use tokio_util::compat::*;
use tracing::*;

use crate::{codec, PixelFormat, Rect, VncEncoding, VncError, VncEvent, X11Event};
const NETWORK_CHANNEL_SIZE: usize = 4096;
const INPUT_CHANNEL_SIZE: usize = 4096;
const OUTPUT_CHANNEL_SIZE: usize = 2;
const RECONFIGURE_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a spotlight arm may stay raised without a response before the
/// base quality is restored. Bounds the raised hint when the cursor sits
/// over damage-free screen regions.
const SPOTLIGHT_ARM_TIMEOUT: Duration = Duration::from_secs(2);

#[cfg(target_arch = "wasm32")]
async fn sleep(duration: Duration) {
    tokio_with_wasm::time::sleep(duration).await;
}

#[cfg(not(target_arch = "wasm32"))]
async fn sleep(duration: Duration) {
    tokio::time::sleep(duration).await;
}

fn queue_display_applied(
    output_tx: Arc<StdMutex<Option<Sender<VncEvent>>>>,
    pixel_format: PixelFormat,
) {
    let output = output_tx
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    if let Some(output) = output {
        let event = VncEvent::DisplayModeApplied(pixel_format);
        if output.try_send(event.clone()).is_err() {
            spawn(async move {
                let _ = output.send(event).await;
            });
        }
    }
}

fn spawn_fence_probe_timeout(
    runtime: Arc<RuntimeConfig>,
    output_tx: Arc<StdMutex<Option<Sender<VncEvent>>>>,
) {
    spawn(async move {
        sleep(RECONFIGURE_TIMEOUT).await;
        if runtime.expire_fence_probe() {
            let output = output_tx
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            if let Some(output) = output {
                let _ = output
                    .send(VncEvent::FenceSupport { sync_next: false })
                    .await;
            }
        }
    });
}

mod output;
mod runtime;

#[cfg(not(target_arch = "wasm32"))]
use tokio::spawn;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_futures::spawn_local as spawn;

use super::messages::{self, ClientMsg, ServerMsg};
use super::resize::DesktopState;
use runtime::RuntimeConfig;

struct ImageRect {
    rect: Rect,
    encoding: VncEncoding,
}

impl TryFrom<[u8; 12]> for ImageRect {
    type Error = VncError;
    fn try_from(buf: [u8; 12]) -> Result<Self, VncError> {
        Ok(Self {
            rect: Rect {
                x: ((buf[0] as u16) << 8) | buf[1] as u16,
                y: ((buf[2] as u16) << 8) | buf[3] as u16,
                width: ((buf[4] as u16) << 8) | buf[5] as u16,
                height: ((buf[6] as u16) << 8) | buf[7] as u16,
            },
            encoding: VncEncoding::from_wire(
                ((buf[8] as u32) << 24)
                    | ((buf[9] as u32) << 16)
                    | ((buf[10] as u32) << 8)
                    | (buf[11] as u32),
            )?,
        })
    }
}

impl ImageRect {
    async fn read<S>(reader: &mut S) -> Result<Self, VncError>
    where
        S: AsyncRead + Unpin,
    {
        let mut rect_buf = [0_u8; 12];
        reader.read_exact(&mut rect_buf).await?;
        rect_buf.try_into()
    }
}

/// The framebuffer size is shared between the decoder, which learns of resizes,
/// and the input path, which sizes refresh requests; pack it into one atomic.
fn pack_screen((width, height): (u16, u16)) -> u32 {
    (u32::from(width) << 16) | u32::from(height)
}

fn unpack_screen(packed: u32) -> (u16, u16) {
    ((packed >> 16) as u16, packed as u16)
}

struct VncInner {
    name: String,
    screen: Arc<AtomicU32>,
    desktop: Arc<DesktopState>,
    runtime: Arc<RuntimeConfig>,
    input_ch: Sender<ClientMsg>,
    output_ch: Receiver<VncEvent>,
    output_tx: Arc<StdMutex<Option<Sender<VncEvent>>>>,
    decoding_stop: Option<oneshot::Sender<()>>,
    net_conn_stop: Option<oneshot::Sender<()>>,
    closed: bool,
}

/// The instance of a connected vnc client
///
impl VncInner {
    async fn new<S>(
        mut stream: S,
        shared: bool,
        mut pixel_format: Option<PixelFormat>,
        encodings: Vec<VncEncoding>,
        display_status_probe: bool,
    ) -> Result<Self, VncError>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let (conn_ch_tx, conn_ch_rx) = channel(NETWORK_CHANNEL_SIZE);
        let (input_ch_tx, input_ch_rx) = channel(INPUT_CHANNEL_SIZE);
        let (output_ch_tx, output_ch_rx) = channel(OUTPUT_CHANNEL_SIZE);
        let timeout_output_tx = Arc::new(StdMutex::new(Some(output_ch_tx.clone())));
        let decoder_timeout_output_tx = Arc::clone(&timeout_output_tx);
        let (decoding_stop_tx, mut decoding_stop_rx) = oneshot::channel();
        let (net_conn_stop_tx, net_conn_stop_rx) = oneshot::channel();

        info!("client init msg");
        send_client_init(&mut stream, shared).await?;

        info!("server init msg");
        let (name, (width, height)) =
            read_server_init(&mut stream, &mut pixel_format, &|e| async {
                output_ch_tx.send(e).await?;
                Ok(())
            })
            .await?;

        let screen = Arc::new(AtomicU32::new(pack_screen((width, height))));
        let decoder_screen = Arc::clone(&screen);
        let desktop = Arc::new(DesktopState::default());
        let decoder_desktop = Arc::clone(&desktop);
        let network_desktop = Arc::clone(&desktop);
        let runtime = Arc::new(RuntimeConfig::new(
            *pixel_format.as_ref().unwrap(),
            encodings.clone(),
        ));
        let decoder_runtime = Arc::clone(&runtime);
        let retained_runtime = Arc::clone(&runtime);
        let decoder_input_ch = input_ch_tx.clone();
        info!("client encodings: {:?}", encodings);
        ClientMsg::SetEncodings(encodings.clone())
            .write(&mut stream)
            .await?;

        info!("Require the first frame");
        if display_status_probe {
            runtime.enable_status_probe();
        }
        input_ch_tx
            .send(runtime.request_update(
                Rect {
                    x: 0,
                    y: 0,
                    width,
                    height,
                },
                false,
            ))
            .await?;

        // start the decoding thread
        spawn(async move {
            trace!("Decoding thread starts");
            let mut conn_ch_rx = {
                let conn_ch_rx = ReceiverStream::new(conn_ch_rx).into_async_read();
                FuturesAsyncReadCompatExt::compat(conn_ch_rx)
            };

            let output_func = |e| async {
                output_ch_tx.send(e).await?;
                Ok(())
            };

            let result = decode_vnc_read_loop(
                &mut conn_ch_rx,
                &decoder_runtime,
                &output_func,
                &mut decoding_stop_rx,
                &decoder_input_ch,
                &decoder_screen,
                &decoder_desktop,
                Arc::clone(&decoder_timeout_output_tx),
            )
            .await;
            // Do not let timeout bookkeeping keep the event stream open after
            // the decoder exits.
            if let Ok(mut output) = decoder_timeout_output_tx.lock() {
                *output = None;
            }
            // Release the network worker and fail any pending resize before waiting
            // for output capacity.
            drop(conn_ch_rx);
            decoder_desktop.close();
            if let Err(error) = result {
                output::report_error(error, &output_ch_tx, &mut decoding_stop_rx).await;
            }
            trace!("Decoding thread stops");
        });

        // start the traffic process thread
        spawn(async move {
            trace!("Net Connection thread starts");
            let _ =
                async_connection_process_loop(stream, input_ch_rx, conn_ch_tx, net_conn_stop_rx)
                    .await;
            network_desktop.close();
            trace!("Net Connection thread stops");
        });

        if display_status_probe {
            let fence_timeout_runtime = Arc::clone(&retained_runtime);
            let fence_timeout_output = Arc::clone(&timeout_output_tx);
            spawn(async move {
                sleep(RECONFIGURE_TIMEOUT).await;
                if fence_timeout_runtime.expire_fence_announcement() {
                    let output = fence_timeout_output
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .clone();
                    if let Some(output) = output {
                        let _ = output
                            .send(VncEvent::FenceSupport { sync_next: false })
                            .await;
                    }
                }
            });
        }

        info!("VNC Client {name} starts");
        Ok(Self {
            name,
            screen,
            desktop,
            runtime: retained_runtime,
            input_ch: input_ch_tx,
            output_ch: output_ch_rx,
            output_tx: timeout_output_tx,
            decoding_stop: Some(decoding_stop_tx),
            net_conn_stop: Some(net_conn_stop_tx),
            closed: false,
        })
    }

    fn input_message(&self, event: X11Event) -> Result<ClientMsg, VncError> {
        if self.closed {
            Err(VncError::ClientNotRunning)
        } else {
            let (width, height) = unpack_screen(self.screen.load(Ordering::Acquire));
            let msg = match event {
                X11Event::Refresh => self.runtime.request_update(
                    Rect {
                        x: 0,
                        y: 0,
                        width,
                        height,
                    },
                    true,
                ),
                X11Event::FullRefresh => self.runtime.request_update(
                    Rect {
                        x: 0,
                        y: 0,
                        width,
                        height,
                    },
                    false,
                ),
                X11Event::KeyEvent(key) => ClientMsg::KeyEvent(key.keycode, key.down),
                X11Event::PointerEvent(mouse) => {
                    ClientMsg::PointerEvent(mouse.position_x, mouse.position_y, mouse.bottons)
                }
                X11Event::CopyText(text) => {
                    if text.len() > crate::limits::MAX_TEXT {
                        return Err(VncError::InvalidImageData);
                    }
                    let bytes = crate::limits::encode_cut_text_latin1(&text)?;
                    ClientMsg::ClientCutText(bytes)
                }
                X11Event::ExtClipboardCaps => {
                    ClientMsg::ClientCutTextExt(messages::ext_clipboard_caps())
                }
                X11Event::ExtClipboardNotify => {
                    ClientMsg::ClientCutTextExt(messages::ext_clipboard_notify())
                }
                X11Event::ExtClipboardRequest => {
                    ClientMsg::ClientCutTextExt(messages::ext_clipboard_request())
                }
                X11Event::ExtClipboardProvide(text) => {
                    if text.len() > crate::limits::MAX_TEXT {
                        return Err(VncError::InvalidImageData);
                    }
                    let payload = messages::ext_clipboard_provide(&text)?;
                    ClientMsg::ClientCutTextExt(payload)
                }
                X11Event::QualityLevel(level) => self.runtime.quality_level(level)?,
                X11Event::SpotlightArm { rect, high_level } => {
                    self.runtime.arm_spotlight(rect, high_level)
                }
                X11Event::DisplayMode {
                    pixel_format,
                    encodings,
                } => self.runtime.reconfigure(pixel_format, encodings)?,
            };
            Ok(msg)
        }
    }

    async fn recv_event(&mut self) -> Result<VncEvent, VncError> {
        if self.closed {
            Err(VncError::ClientNotRunning)
        } else {
            match self.output_ch.recv().await {
                Some(e) => Ok(e),
                None => {
                    self.closed = true;
                    Err(VncError::ClientNotRunning)
                }
            }
        }
    }

    async fn poll_event(&mut self) -> Result<Option<VncEvent>, VncError> {
        if self.closed {
            Err(VncError::ClientNotRunning)
        } else {
            match self.output_ch.try_recv() {
                Err(TryRecvError::Disconnected) => {
                    self.closed = true;
                    Err(VncError::ClientNotRunning)
                }
                Err(TryRecvError::Empty) => Ok(None),
                Ok(e) => Ok(Some(e)),
            }
            // Ok(self.output_ch.recv().await)
        }
    }

    /// Stop the VNC engine and release resources
    ///
    fn close(&mut self) -> Result<(), VncError> {
        self.desktop.close();
        if self.net_conn_stop.is_some() {
            let net_conn_stop: oneshot::Sender<()> = self.net_conn_stop.take().unwrap();
            let _ = net_conn_stop.send(());
        }
        if self.decoding_stop.is_some() {
            let decoding_stop = self.decoding_stop.take().unwrap();
            let _ = decoding_stop.send(());
        }
        self.closed = true;
        Ok(())
    }
}

impl Drop for VncInner {
    fn drop(&mut self) {
        info!("VNC Client {} stops", self.name);
        let _ = self.close();
    }
}

pub struct VncClient {
    server_name: Arc<str>,
    inner: Arc<Mutex<VncInner>>,
    desktop: Arc<DesktopState>,
    input_ch: Sender<ClientMsg>,
}

impl VncClient {
    #[cfg(test)]
    pub(super) async fn new<S>(
        stream: S,
        shared: bool,
        pixel_format: Option<PixelFormat>,
        encodings: Vec<VncEncoding>,
    ) -> Result<Self, VncError>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        Self::new_with_display_probe(stream, shared, pixel_format, encodings, false).await
    }

    pub(super) async fn new_with_display_probe<S>(
        stream: S,
        shared: bool,
        pixel_format: Option<PixelFormat>,
        encodings: Vec<VncEncoding>,
        display_status_probe: bool,
    ) -> Result<Self, VncError>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let inner = VncInner::new(
            stream,
            shared,
            pixel_format,
            encodings,
            display_status_probe,
        )
        .await?;
        Ok(Self {
            server_name: Arc::from(inner.name.as_str()),
            desktop: Arc::clone(&inner.desktop),
            input_ch: inner.input_ch.clone(),
            inner: Arc::new(Mutex::new(inner)),
        })
    }

    /// Desktop name advertised during the initial server handshake.
    /// This is a server-supplied label, not an authenticated machine identity.
    pub fn server_name(&self) -> &str {
        &self.server_name
    }

    /// Last validated ExtendedDesktopSize layout; None means support is unconfirmed.
    pub fn desktop_layout(&self) -> Option<crate::DesktopLayout> {
        self.desktop.layout()
    }

    /// Request a negotiated single-screen resize and wait for the server result.
    /// Available on native targets with a Tokio time driver; wasm supports observation only.
    /// Continue draining events concurrently. Each queue/confirmation wait is bounded
    /// to five seconds. Cancellation after dispatch makes later requests uncertain;
    /// reconnect and observe before retrying. Dispatch includes one incremental one-pixel
    /// update request so servers can deliver the confirmation.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn resize_desktop(
        &self,
        width: u16,
        height: u16,
    ) -> Result<crate::DesktopLayout, crate::ResizeError> {
        self.desktop.request(&self.input_ch, width, height).await
    }

    /// Input a `X11Event` from the frontend
    ///
    pub async fn input(&self, event: X11Event) -> Result<(), VncError> {
        let sender = {
            let inner = self.inner.lock().await;
            if inner.closed {
                return Err(VncError::ClientNotRunning);
            }
            inner.input_ch.clone()
        };
        // Do not hold the client mutex while backpressure waits: close needs it.
        let permit = sender.reserve().await?;
        let inner = self.inner.lock().await;
        let mut message = inner.input_message(event)?;
        let reconfiguration_payload = match &message {
            ClientMsg::Reconfigure { payload, .. } => Some(*payload),
            _ => None,
        };
        let applied_receiver = match &mut message {
            ClientMsg::ApplyDisplayEncodings {
                pixel_format,
                applied,
                ..
            } => {
                let (sender, receiver) = oneshot::channel();
                *applied = Some(sender);
                Some((*pixel_format, receiver))
            }
            _ => None,
        };
        let output_tx = Arc::clone(&inner.output_tx);
        let spotlight_arm = matches!(&message, ClientMsg::SpotlightArm { .. });
        let spotlight_arm_runtime = spotlight_arm.then(|| Arc::clone(&inner.runtime));
        let spotlight_arm_sender = spotlight_arm.then(|| sender.clone());
        permit.send(message);
        let timeout = reconfiguration_payload.map(|payload| {
            (
                Arc::clone(&inner.runtime),
                Arc::clone(&inner.output_tx),
                payload,
            )
        });
        drop(inner);

        if let Some((pixel_format, receiver)) = applied_receiver {
            spawn(async move {
                if receiver.await.is_ok() {
                    queue_display_applied(output_tx, pixel_format);
                }
            });
        }

        if let Some((runtime, output, payload)) = timeout {
            // A separate timer avoids cancelling a partially-read server message.
            // Expiry only rolls back the pending mode; decoding continues normally.
            spawn(async move {
                sleep(RECONFIGURE_TIMEOUT).await;
                if let Some(error) = runtime.expire_reconfiguration(&payload) {
                    let output = output
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .clone();
                    if let Some(output) = output {
                        let _ = output.send(VncEvent::Error(error.to_string())).await;
                    }
                }
            });
        }

        if let Some((runtime, sender)) = spotlight_arm_runtime.zip(spotlight_arm_sender) {
            // The arm expires without a response (damage elsewhere stayed
            // silent), restoring the base quality for later passes. Idempotent:
            // end_spotlight does nothing once the response already ended it.
            spawn(async move {
                sleep(SPOTLIGHT_ARM_TIMEOUT).await;
                if let Some(restore) = runtime.end_spotlight() {
                    let _ = sender.send(restore).await;
                }
            });
        }
        Ok(())
    }

    /// Receive a `VncEvent` from the engine
    /// This function will block until a `VncEvent` is received
    ///
    pub async fn recv_event(&self) -> Result<VncEvent, VncError> {
        self.inner.lock().await.recv_event().await
    }

    /// polling `VncEvent` from the engine and give it to the client
    ///
    pub async fn poll_event(&self) -> Result<Option<VncEvent>, VncError> {
        self.inner.lock().await.poll_event().await
    }

    /// Stop the VNC engine and release resources
    ///
    pub async fn close(&self) -> Result<(), VncError> {
        self.inner.lock().await.close()
    }
}

impl Clone for VncClient {
    fn clone(&self) -> Self {
        Self {
            server_name: Arc::clone(&self.server_name),
            inner: self.inner.clone(),
            desktop: Arc::clone(&self.desktop),
            input_ch: self.input_ch.clone(),
        }
    }
}

async fn send_client_init<S>(stream: &mut S, shared: bool) -> Result<(), VncError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    trace!("Send shared flag: {}", shared);
    stream.write_u8(shared as u8).await?;
    Ok(())
}

async fn read_server_init<S, F, Fut>(
    stream: &mut S,
    pf: &mut Option<PixelFormat>,
    output_func: &F,
) -> Result<(String, (u16, u16)), VncError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    F: Fn(VncEvent) -> Fut,
    Fut: Future<Output = Result<(), VncError>>,
{
    // +--------------+--------------+------------------------------+
    // | No. of bytes | Type [Value] | Description                  |
    // +--------------+--------------+------------------------------+
    // | 2            | U16          | framebuffer-width in pixels  |
    // | 2            | U16          | framebuffer-height in pixels |
    // | 16           | PIXEL_FORMAT | server-pixel-format          |
    // | 4            | U32          | name-length                  |
    // | name-length  | U8 array     | name-string                  |
    // +--------------+--------------+------------------------------+

    let screen_width = stream.read_u16().await?;
    let screen_height = stream.read_u16().await?;
    crate::limits::dimensions(screen_width, screen_height)?;
    let mut send_our_pf = false;

    output_func(VncEvent::SetResolution(
        (screen_width, screen_height).into(),
    ))
    .await?;

    let pixel_format = PixelFormat::read(stream).await?;
    if pf.is_none() {
        output_func(VncEvent::SetPixelFormat(pixel_format)).await?;
        let _ = pf.insert(pixel_format);
    } else {
        send_our_pf = true;
    }

    let name = crate::limits::string(stream, crate::limits::MAX_NAME).await?;

    if send_our_pf {
        trace!("Send customized pixel format {:#?}", pf);
        ClientMsg::SetPixelFormat(*pf.as_ref().unwrap())
            .write(stream)
            .await?;
    }
    Ok((name, (screen_width, screen_height)))
}

#[allow(clippy::too_many_arguments)]
async fn decode_vnc_read_loop<S, F, Fut>(
    stream: &mut S,
    runtime: &Arc<RuntimeConfig>,
    output_func: &F,
    stop_ch: &mut oneshot::Receiver<()>,
    fence_ch: &Sender<ClientMsg>,
    screen: &AtomicU32,
    desktop: &DesktopState,
    display_output_tx: Arc<StdMutex<Option<Sender<VncEvent>>>>,
) -> Result<(), VncError>
where
    S: AsyncRead + Unpin,
    F: Fn(VncEvent) -> Fut,
    Fut: Future<Output = Result<(), VncError>>,
{
    tokio::select! {
        biased;
        _ = stop_ch => Ok(()),
        result = read_vnc_messages(
            stream,
            runtime,
            output_func,
            fence_ch,
            screen,
            desktop,
            display_output_tx,
        ) => result,
    }
}

#[cfg(test)]
async fn asycn_vnc_read_loop<S, F, Fut>(
    stream: &mut S,
    pf: &PixelFormat,
    output_func: &F,
    stop_ch: &mut oneshot::Receiver<()>,
    encodings: &[VncEncoding],
    screen: &AtomicU32,
    desktop: &DesktopState,
) -> Result<(), VncError>
where
    S: AsyncRead + Unpin,
    F: Fn(VncEvent) -> Fut,
    Fut: Future<Output = Result<(), VncError>>,
{
    let runtime = Arc::new(RuntimeConfig::new(*pf, encodings.to_vec()));
    // The test helper has no network worker to drain fence/request traffic,
    // so the capacity must absorb the closed loop's re-arm request for every
    // decoded damage update instead of blocking the decoder.
    let (fence_ch, _fence_rx) = channel(INPUT_CHANNEL_SIZE);
    decode_vnc_read_loop(
        stream,
        &runtime,
        output_func,
        stop_ch,
        &fence_ch,
        screen,
        desktop,
        Arc::new(StdMutex::new(None)),
    )
    .await
}

async fn read_vnc_messages<S, F, Fut>(
    stream: &mut S,
    runtime: &Arc<RuntimeConfig>,
    output_func: &F,
    fence_ch: &Sender<ClientMsg>,
    shared_screen: &AtomicU32,
    desktop: &DesktopState,
    display_output_tx: Arc<StdMutex<Option<Sender<VncEvent>>>>,
) -> Result<(), VncError>
where
    S: AsyncRead + Unpin,
    F: Fn(VncEvent) -> Fut,
    Fut: Future<Output = Result<(), VncError>>,
{
    let mut raw_decoder = codec::RawDecoder::new();
    let mut zrle_decoder = codec::ZrleDecoder::new();
    let mut tight_decoder = codec::TightDecoder::new();
    let mut jpeg_decoder = codec::JpegDecoder::new();
    let mut trle_decoder = codec::TrleDecoder::new();
    let mut cursor = codec::CursorDecoder::new();
    let mut screen = unpack_screen(shared_screen.load(Ordering::Acquire));

    // main decoding loop
    loop {
        // Hold one immutable snapshot for the entire server message. A fence
        // response commits the next snapshot only after this message finishes.
        let config = runtime.snapshot();
        let pf = &config.pixel_format;
        let server_msg = ServerMsg::read(stream).await?;
        trace!("Server message got: {:?}", server_msg);
        match server_msg {
            ServerMsg::FramebufferUpdate(rect_num) => {
                let mut updates = crate::desktop::UpdateBatch::default();
                let mut framebuffer_changed = false;
                for _ in 0..rect_num {
                    let rect = ImageRect::read(stream).await?;
                    if rect.encoding != VncEncoding::Raw
                        && !config.decodable_encodings.contains(&rect.encoding)
                    {
                        return Err(VncError::InvalidImageData);
                    }
                    if !matches!(
                        rect.encoding,
                        VncEncoding::DesktopSizePseudo
                            | VncEncoding::ExtendedDesktopSizePseudo
                            | VncEncoding::LastRectPseudo
                            | VncEncoding::CursorPseudo
                    ) {
                        crate::limits::rectangle(&rect.rect, screen)?;
                    }
                    if !matches!(
                        rect.encoding,
                        VncEncoding::CursorPseudo
                            | VncEncoding::ExtendedDesktopSizePseudo
                            | VncEncoding::LastRectPseudo
                    ) {
                        if !updates.is_empty() {
                            return Err(VncError::InvalidImageData);
                        }
                        framebuffer_changed = true;
                    }
                    if runtime.spotlight_armed() {
                        // Bounded diagnostic: while a spotlight arm awaits
                        // its response, show how the server actually encoded
                        // the armed pass — JPEG means the raised hint took
                        // effect, ZRLE/Raw mean the server chose lossless.
                        debug!(
                            target: "vnc",
                            "spotlight armed pass rect {},{} {}x{} encoded as {:?}",
                            rect.rect.x,
                            rect.rect.y,
                            rect.rect.width,
                            rect.rect.height,
                            rect.encoding
                        );
                    }
                    runtime.observe_encoding(rect.encoding, false);

                    match rect.encoding {
                        VncEncoding::Raw => {
                            raw_decoder
                                .decode(pf, &rect.rect, stream, output_func)
                                .await?;
                        }
                        VncEncoding::CopyRect => {
                            let source_x = stream.read_u16().await?;
                            let source_y = stream.read_u16().await?;
                            let mut src_rect = rect.rect;
                            src_rect.x = source_x;
                            src_rect.y = source_y;
                            crate::limits::rectangle(&src_rect, screen)?;
                            output_func(VncEvent::Copy(rect.rect, src_rect)).await?;
                        }
                        VncEncoding::Tight => {
                            tight_decoder
                                .decode(pf, &rect.rect, stream, output_func)
                                .await?;
                            runtime.observe_encoding(
                                VncEncoding::Tight,
                                tight_decoder.used_jpeg(),
                            );
                        }
                        VncEncoding::Jpeg => {
                            jpeg_decoder
                                .decode(&rect.rect, stream, output_func)
                                .await?;
                            runtime.observe_encoding(VncEncoding::Jpeg, true);
                        }
                        VncEncoding::Trle => {
                            trle_decoder
                                .decode(pf, &rect.rect, stream, output_func)
                                .await?;
                        }
                        VncEncoding::Zrle => {
                            zrle_decoder
                                .decode(pf, &rect.rect, stream, output_func)
                                .await?;
                        }
                        VncEncoding::CursorPseudo => {
                            if let Err(error) = cursor
                                .decode(
                                    pf,
                                    &config.color_map,
                                    &rect.rect,
                                    stream,
                                    output_func,
                                )
                                .await
                            {
                                match error {
                                    VncError::MissingColorMapEntry(index) => {
                                        output_func(VncEvent::DisplayWarning(format!(
                                            "The server colour map has no cursor entry for pixel index {index}."
                                        )))
                                        .await?;
                                    }
                                    VncError::NonGrayscaleColorMap => {
                                        output_func(VncEvent::DisplayWarning(
                                            "The server provided a non-grayscale cursor palette."
                                                .to_owned(),
                                        ))
                                        .await?;
                                    }
                                    _ => return Err(error),
                                }
                            }
                        }
                        VncEncoding::ExtendedDesktopSizePseudo => {
                            let update = crate::DesktopUpdate::read(stream, rect.rect).await?;
                            if update.reason == crate::DesktopReason::ThisClient
                                || !updates.is_empty()
                            {
                                // Client resize acknowledgements remain atomic: a malformed
                                // or mixed batch must never confirm a pending mutation.
                                if framebuffer_changed {
                                    return Err(VncError::InvalidImageData);
                                }
                                updates.push(update)?;
                            } else {
                                // Servers such as wayvnc announce layout before pixels in
                                // the same message. Apply geometry before decoding them.
                                if let Some(layout) = &update.layout {
                                    screen = (layout.width, layout.height);
                                    shared_screen.store(pack_screen(screen), Ordering::Release);
                                }
                                desktop.observe(&update);
                                output_func(VncEvent::DesktopUpdate(update)).await?;
                            }
                        }
                        VncEncoding::DesktopSizePseudo => {
                            crate::limits::dimensions(rect.rect.width, rect.rect.height)?;
                            if rect.rect.x != 0 || rect.rect.y != 0 {
                                return Err(VncError::InvalidImageData);
                            }
                            screen = (rect.rect.width, rect.rect.height);
                            shared_screen.store(pack_screen(screen), Ordering::Release);
                            desktop.legacy_resize();
                            output_func(VncEvent::SetResolution(
                                (rect.rect.width, rect.rect.height).into(),
                            ))
                            .await?;
                        }
                        VncEncoding::LastRectPseudo => {
                            break;
                        }
                        VncEncoding::Fence
                        | VncEncoding::ExtendedClipboard
                        | VncEncoding::QualityLevel0
                        | VncEncoding::QualityLevel1
                        | VncEncoding::QualityLevel2
                        | VncEncoding::QualityLevel3
                        | VncEncoding::QualityLevel4
                        | VncEncoding::QualityLevel5
                        | VncEncoding::QualityLevel6
                        | VncEncoding::QualityLevel7
                        | VncEncoding::QualityLevel8
                        | VncEncoding::QualityLevel9 => {
                            return Err(VncError::InvalidImageData);
                        }
                    }
                }
                for update in updates.into_updates() {
                    if let Some(layout) = &update.layout {
                        screen = (layout.width, layout.height);
                        shared_screen.store(pack_screen(screen), Ordering::Release);
                    }
                    desktop.observe(&update);
                    output_func(VncEvent::DesktopUpdate(update)).await?;
                }
                let (status, requests) = runtime.complete_update(screen, framebuffer_changed);
                if let Some(status) = status {
                    output_func(status).await?;
                }
                for request in requests {
                    fence_ch.send(request).await?;
                }
            }
            // SetColorMapEntries,
            ServerMsg::Bell => {
                output_func(VncEvent::Bell).await?;
            }
            ServerMsg::ServerCutText(text) => {
                output_func(VncEvent::Text(text)).await?;
            }
            ServerMsg::ServerCutTextExt(ext) => {
                let actions = ext.flags & 0xFF00_0000;
                let formats = ext.flags & 0x0000_FFFF;
                if actions & messages::EXT_CLIP_ACTION_CAPS != 0 {
                    output_func(VncEvent::ExtClipboardCaps { actions, formats }).await?;
                } else if actions & messages::EXT_CLIP_ACTION_REQUEST != 0 {
                    output_func(VncEvent::ExtClipboardRequest { formats }).await?;
                } else if actions & messages::EXT_CLIP_ACTION_NOTIFY != 0 {
                    output_func(VncEvent::ExtClipboardNotify { formats }).await?;
                } else if actions & messages::EXT_CLIP_ACTION_PROVIDE != 0 {
                    if let Some(text) = ext.text {
                        output_func(VncEvent::ExtClipboardProvide { text }).await?;
                    } else {
                        // The text could not be recovered; the parser logged
                        // the cause. Keep the session alive but tell the user.
                        output_func(VncEvent::DisplayWarning(format!(
                            "The server's clipboard update (flags {:#010x}, {} bytes) could not be decoded, so the clipboard was not updated. Enable Debug logging for details.",
                            ext.flags, ext.total
                        )))
                        .await?;
                    }
                }
                // Peek and unknown actions carry no data and need no reply.
            }
            ServerMsg::SetColorMapEntries { first, colors } => {
                if let Some(color_map) = runtime.set_color_map(first, &colors)? {
                    output_func(VncEvent::ColorMapUpdated(color_map)).await?;
                }
                if runtime.snapshot().pixel_format.true_color_flag == 0 {
                    let color_map = runtime.snapshot().color_map;
                    if color_map.has_non_grayscale_entries() {
                        output_func(VncEvent::DisplayWarning(
                            "The server provided a non-grayscale palette.".to_owned(),
                        ))
                        .await?;
                    }
                }
            }
            ServerMsg::Fence(fence) => {
                let observation = runtime.observe_fence(fence.flags, &fence.payload);
                if let Some(sync_next) = observation.sync_next {
                    output_func(VncEvent::FenceSupport { sync_next }).await?;
                }
                if let Some(pixel_format) = observation.applied {
                    output_func(VncEvent::DisplayModeApplied(pixel_format)).await?;
                }
                if let Some(response) = observation.response {
                    fence_ch.send(response).await?;
                }
                if runtime.needs_fence_probe() {
                    let payload = runtime.begin_fence_probe();
                    spawn_fence_probe_timeout(
                        Arc::clone(runtime),
                        Arc::clone(&display_output_tx),
                    );
                    let encodings = runtime.snapshot().encodings;
                    fence_ch
                        .send(ClientMsg::FenceProbe { payload, encodings })
                        .await?;
                }
            }
        }
    }
}

async fn async_connection_process_loop<S>(
    mut stream: S,
    mut input_ch: Receiver<ClientMsg>,
    conn_ch: Sender<std::io::Result<Vec<u8>>>,
    mut stop_ch: oneshot::Receiver<()>,
) -> Result<(), VncError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let mut buffer = [0; 65535];
    let mut pending = 0;

    loop {
        tokio::select! {
            _ = &mut stop_ch => break,
            _ = conn_ch.closed() => break,
            permit = conn_ch.reserve(), if pending > 0 => {
                match permit {
                    Ok(permit) => {
                        permit.send(Ok(buffer[..pending].to_vec()));
                        pending = 0;
                    }
                    Err(_) => break,
                }
            }
            result = stream.read(&mut buffer), if pending == 0 => {
                match result {
                    Ok(0) | Err(_) => break,
                    Ok(length) => pending = length,
                }
            }
            message = input_ch.recv() => {
                let Some(mut message) = message else { break; };
                let applied = match &mut message {
                    ClientMsg::ApplyDisplayEncodings { applied, .. } => applied.take(),
                    _ => None,
                };
                let result = tokio::select! {
                    biased;
                    _ = &mut stop_ch => break,
                    result = message.write(&mut stream) => result,
                };
                result?;
                if let Some(applied) = applied {
                    let _ = applied.send(());
                }
            }
        }
    }
    // Dropping the bridge signals EOF without blocking shutdown on a full queue.
    Ok(())
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod queue_tests;

#[cfg(test)]
mod closed_loop_tests;

#[cfg(test)]
mod resize_tests;

#[cfg(test)]
mod layout_order_tests;

#[cfg(test)]
mod display_mode_tests;

#[cfg(test)]
mod spotlight_tests;
