use super::super::messages::{
    ClientMsg, FENCE_BLOCK_AFTER, FENCE_BLOCK_BEFORE, FENCE_REQUEST, FENCE_SYNC_NEXT,
};
use crate::{ColorMap, PixelFormat, Rect, VncEncoding, VncError, VncEvent};
use tracing::debug;
#[cfg(target_arch = "wasm32")]
use std::sync::atomic::{AtomicU32, Ordering};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

#[cfg(not(target_arch = "wasm32"))]
static NEXT_FENCE_PAYLOAD: AtomicU64 = AtomicU64::new(1);
#[cfg(target_arch = "wasm32")]
static NEXT_FENCE_PAYLOAD: AtomicU32 = AtomicU32::new(1);

pub(super) struct RuntimeConfig {
    state: Mutex<State>,
}

struct State {
    pixel_format: PixelFormat,
    encodings: Vec<VncEncoding>,
    decodable_encodings: Vec<VncEncoding>,
    fence_supported: bool,
    fence_support_pending: bool,
    fence_probe_attempted: bool,
    fence_sync_next: bool,
    fence_probe: Option<[u8; 8]>,
    pending: Option<PendingReconfiguration>,
    color_map: Arc<ColorMap>,
    status_probe_enabled: bool,
    update_outstanding: bool,
    spotlight_armed: bool,
    deferred_full_update: bool,
    full_update_pending: bool,
    tight_observed: bool,
    jpeg_observed: bool,
    framebuffer_observed: bool,
    raw_observed: bool,
}

pub(super) struct RuntimeSnapshot {
    pub(super) pixel_format: PixelFormat,
    pub(super) encodings: Vec<VncEncoding>,
    pub(super) decodable_encodings: Vec<VncEncoding>,
    pub(super) color_map: Arc<ColorMap>,
}

struct PendingReconfiguration {
    payload: [u8; 8],
    pixel_format: PixelFormat,
    encodings: Vec<VncEncoding>,
}

pub(super) struct FenceObservation {
    pub(super) response: Option<ClientMsg>,
    pub(super) applied: Option<PixelFormat>,
    pub(super) sync_next: Option<bool>,
}

impl RuntimeConfig {
    pub(super) fn new(pixel_format: PixelFormat, encodings: Vec<VncEncoding>) -> Self {
        Self {
            state: Mutex::new(State {
                pixel_format,
                encodings: encodings.clone(),
                decodable_encodings: encodings,
                fence_supported: false,
                fence_support_pending: true,
                fence_probe_attempted: false,
                fence_sync_next: false,
                fence_probe: None,
                pending: None,
                color_map: Arc::new(ColorMap::default()),
                status_probe_enabled: false,
                update_outstanding: false,
                spotlight_armed: false,
                deferred_full_update: false,
                full_update_pending: false,
                tight_observed: false,
                jpeg_observed: false,
                framebuffer_observed: false,
                raw_observed: false,
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn snapshot(&self) -> RuntimeSnapshot {
        let state = self.lock();
        RuntimeSnapshot {
            pixel_format: state.pixel_format,
            encodings: state.encodings.clone(),
            decodable_encodings: state.decodable_encodings.clone(),
            color_map: Arc::clone(&state.color_map),
        }
    }

    pub(super) fn enable_status_probe(&self) {
        self.lock().status_probe_enabled = true;
    }

    pub(super) fn needs_fence_probe(&self) -> bool {
        let state = self.lock();
        state.fence_supported && !state.fence_probe_attempted
    }

    pub(super) fn begin_fence_probe(&self) -> [u8; 8] {
        let payload = next_fence_payload();
        let mut state = self.lock();
        state.fence_support_pending = false;
        state.fence_probe_attempted = true;
        state.fence_probe = Some(payload);
        payload
    }

    pub(super) fn expire_fence_announcement(&self) -> bool {
        let mut state = self.lock();
        std::mem::take(&mut state.fence_support_pending)
    }

    pub(super) fn expire_fence_probe(&self) -> bool {
        self.lock().fence_probe.take().is_some()
    }

    fn arm_full_update(state: &mut State) {
        state.full_update_pending = state.status_probe_enabled;
        state.tight_observed = false;
        state.jpeg_observed = false;
        state.framebuffer_observed = false;
        state.raw_observed = false;
    }

    pub(super) fn request_update(&self, rect: Rect, incremental: bool) -> ClientMsg {
        let mut state = self.lock();
        if state.update_outstanding {
            if !incremental {
                state.deferred_full_update = true;
            }
            return ClientMsg::Noop;
        }
        state.update_outstanding = true;
        if !incremental {
            Self::arm_full_update(&mut state);
        }
        ClientMsg::FramebufferUpdateRequest(rect, incremental as u8)
    }

    /// Whether a framebuffer update request is currently awaiting a response.
    /// The session loop uses this to keep exactly one incremental request
    /// outstanding between damage passes without waiting for its polling
    /// timer, which is the classic noVNC/RealVNC/TigerVNC update loop.
    pub(super) fn update_outstanding(&self) -> bool {
        self.lock().update_outstanding
    }

    pub(super) fn observe_encoding(&self, encoding: VncEncoding, jpeg: bool) {
        let mut state = self.lock();
        if matches!(encoding, VncEncoding::Tight | VncEncoding::Jpeg) {
            state.tight_observed = true;
        }
        if matches!(
            encoding,
            VncEncoding::Raw
                | VncEncoding::Tight
                | VncEncoding::Jpeg
                | VncEncoding::Trle
                | VncEncoding::Zrle
        ) {
            state.framebuffer_observed = true;
        }
        state.raw_observed |= encoding == VncEncoding::Raw;
        state.jpeg_observed |= jpeg;
    }

    pub(super) fn complete_update(
        &self,
        screen: (u16, u16),
        framebuffer_changed: bool,
    ) -> (Option<VncEvent>, Vec<ClientMsg>) {
        let mut state = self.lock();
        state.update_outstanding = false;
        let status = if state.full_update_pending {
            state.full_update_pending = false;
            Some(VncEvent::DisplayStatus {
                grayscale_supported: state.pixel_format.true_color_flag == 0
                    && !state.color_map.is_empty()
                    && !state.color_map.has_non_grayscale_entries(),
                tight_observed: state.tight_observed,
                jpeg_observed: state.jpeg_observed,
                framebuffer_observed: state.framebuffer_observed,
                raw_observed: state.raw_observed,
                full_update: true,
            })
        } else {
            None
        };
        let mut requests = Vec::new();
        // An armed spotlight ends with the response that just arrived: the
        // restore is queued before any deferred request, so the raised hint
        // never applies to later passes.
        if state.spotlight_armed {
            state.spotlight_armed = false;
            requests.push(ClientMsg::SetEncodings(state.encodings.clone()));
        }
        if state.deferred_full_update {
            state.deferred_full_update = false;
            state.update_outstanding = true;
            Self::arm_full_update(&mut state);
            requests.push(ClientMsg::FramebufferUpdateRequest(
                Rect {
                    x: 0,
                    y: 0,
                    width: screen.0,
                    height: screen.1,
                },
                0,
            ));
        } else if framebuffer_changed && state.pending.is_none() {
            // Closed update loop: an update that carried framebuffer
            // rectangles just completed, so the next incremental request is
            // armed in this same locked section and the server can push the
            // next damage pass without waiting for the client's polling timer
            // (noVNC, RealVNC and TigerVNC keep exactly one request
            // outstanding). Updates without framebuffer rectangles (cursor,
            // desktop size, empty acknowledgements) and updates while a
            // display-mode reconfiguration is pending release the slot
            // without re-arming; the client's polling timer covers those.
            state.update_outstanding = true;
            requests.push(ClientMsg::FramebufferUpdateRequest(
                Rect {
                    x: 0,
                    y: 0,
                    width: screen.0,
                    height: screen.1,
                },
                1,
            ));
        }
        (status, requests)
    }

    pub(super) fn set_color_map(
        &self,
        first: u16,
        colors: &[[u8; 3]],
    ) -> Result<Option<Arc<ColorMap>>, VncError> {
        let mut state = self.lock();
        Arc::make_mut(&mut state.color_map).set_entries(first, colors)?;
        Ok(Some(Arc::clone(&state.color_map)))
    }

    pub(super) fn reconfigure(
        &self,
        pixel_format: PixelFormat,
        encodings: Vec<VncEncoding>,
    ) -> Result<ClientMsg, VncError> {
        let mut state = self.lock();
        if state.pending.is_some() {
            return Err(VncError::General(
                "A display-mode reconfiguration is already pending".to_owned(),
            ));
        }
        pixel_format.validate()?;
        if encodings.len() > u16::MAX as usize {
            return Err(VncError::General(
                "Too many encodings for display-mode reconfiguration".to_owned(),
            ));
        }

        if pixel_format == state.pixel_format {
            state.encodings = encodings.clone();
            for encoding in &encodings {
                if !state.decodable_encodings.contains(encoding) {
                    state.decodable_encodings.push(*encoding);
                }
            }
            return Ok(ClientMsg::ApplyDisplayEncodings {
                pixel_format,
                encodings,
                applied: None,
            });
        }
        if !state.fence_sync_next {
            return Err(VncError::General(
                "The server has not confirmed Fence SyncNext support".to_owned(),
            ));
        }

        if pixel_format.true_color_flag == 0 {
            state.color_map = Arc::new(ColorMap::default());
        }
        let payload = next_fence_payload();
        state.pending = Some(PendingReconfiguration {
            payload,
            pixel_format,
            encodings,
        });
        Ok(ClientMsg::Reconfigure {
            pixel_format,
            encodings: state
                .pending
                .as_ref()
                .expect("pending reconfiguration")
                .encodings
                .clone(),
            payload,
        })
    }

    pub(super) fn expire_reconfiguration(&self, payload: &[u8]) -> Option<VncError> {
        let mut state = self.lock();
        let matches = state
            .pending
            .as_ref()
            .is_some_and(|pending| pending.payload == payload);
        if matches {
            state.pending = None;
            Some(VncError::General(
                "Display-mode reconfiguration timed out; reconnect required".to_owned(),
            ))
        } else {
            None
        }
    }

    pub(super) fn quality_level(&self, level: u8) -> Result<ClientMsg, VncError> {
        let mut state = self.lock();
        if state.pending.is_some() {
            return Err(VncError::General(
                "Cannot change quality while display-mode reconfiguration is pending".to_owned(),
            ));
        }
        let encodings = VncEncoding::with_quality_level(&state.encodings, level)?;
        state.encodings = encodings.clone();
        for encoding in &encodings {
            if !state.decodable_encodings.contains(encoding) {
                state.decodable_encodings.push(*encoding);
            }
        }
        Ok(ClientMsg::SetEncodings(encodings))
    }

    /// Spotlight arm, or `Noop` when it cannot run right now.
    ///
    /// The arm raises the quality hint and requests the rectangle in one
    /// atomic write; the hint stays raised until the update response arrives,
    /// so the restore is `end_spotlight`'s job. The arm deliberately bypasses
    /// the ordinary outstanding-update gate: a regular full-screen request
    /// may already be waiting for damage, and the raised hint then sharpens
    /// the next damage pass for both. It is still skipped while another arm
    /// is active, while a display-mode reconfiguration is pending, while a
    /// full-update probe is in flight (the initial frame must not be raised),
    /// and for lossless modes without a quality hint.
    pub(super) fn arm_spotlight(&self, rect: Rect, high_level: u8) -> ClientMsg {
        let mut state = self.lock();
        if state.pending.is_some() || state.spotlight_armed || state.full_update_pending {
            return ClientMsg::Noop;
        }
        let Ok(high_quality) = VncEncoding::quality_level(high_level) else {
            return ClientMsg::Noop;
        };
        if !state.encodings.iter().any(VncEncoding::is_quality_level) {
            return ClientMsg::Noop;
        }
        let mut high = state.encodings.clone();
        high.retain(|encoding| !encoding.is_quality_level());
        high.push(high_quality);
        state.spotlight_armed = true;
        state.update_outstanding = true;
        // Bounded diagnostic: one line per real spotlight arm, so the console
        // timeline proves the mechanism is flowing (skips stay silent, they
        // are the common busy-screen case).
        debug!(
            target: "vnc",
            "spotlight rect {},{} {}x{} armed at quality level {}",
            rect.x, rect.y, rect.width, rect.height, high_level
        );
        ClientMsg::SpotlightArm { high, rect }
    }

    /// Ends an active arm and returns the encoding restore to write, or
    /// `None` when no arm is active. Called when the armed update's response
    /// arrives and when the arm expires without one.
    pub(super) fn end_spotlight(&self) -> Option<ClientMsg> {
        let mut state = self.lock();
        if !state.spotlight_armed {
            return None;
        }
        state.spotlight_armed = false;
        // The current encoding list is always the truth to restore to: a
        // display-mode switch or quality change since the arm already
        // updated it.
        Some(ClientMsg::SetEncodings(state.encodings.clone()))
    }

    /// Whether a spotlight arm is awaiting its response. The decoder uses it
    /// to tag the rects of the armed pass with their actual encoding.
    pub(super) fn spotlight_armed(&self) -> bool {
        self.lock().spotlight_armed
    }

    pub(super) fn observe_fence(&self, flags: u32, payload: &[u8]) -> FenceObservation {
        let response = if flags & FENCE_REQUEST != 0 {
            Some(ClientMsg::Fence {
                flags: flags & (FENCE_BLOCK_BEFORE | FENCE_BLOCK_AFTER),
                payload: payload.to_vec(),
            })
        } else {
            None
        };

        let mut state = self.lock();
        state.fence_supported = true;
        state.fence_support_pending = false;
        let mut sync_next = None;
        if flags & FENCE_REQUEST == 0
            && state
                .fence_probe
                .as_ref()
                .is_some_and(|probe| probe.as_slice() == payload)
        {
            state.fence_probe = None;
            state.fence_sync_next = flags & FENCE_SYNC_NEXT != 0;
            sync_next = Some(state.fence_sync_next);
        }

        let applied = if flags & FENCE_REQUEST == 0 && flags & FENCE_SYNC_NEXT != 0 {
            state
                .pending
                .as_ref()
                .filter(|pending| pending.payload == payload)
                .map(|pending| pending.pixel_format)
        } else {
            None
        };
        if applied.is_some() {
            let pending = state.pending.take().expect("pending fence matched");
            state.pixel_format = pending.pixel_format;
            state.encodings = pending.encodings.clone();
            for encoding in pending.encodings {
                if !state.decodable_encodings.contains(&encoding) {
                    state.decodable_encodings.push(encoding);
                }
            }
        }

        FenceObservation {
            response,
            applied,
            sync_next,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn next_fence_payload() -> [u8; 8] {
    NEXT_FENCE_PAYLOAD
        .fetch_add(1, Ordering::Relaxed)
        .to_be_bytes()
}

#[cfg(target_arch = "wasm32")]
fn next_fence_payload() -> [u8; 8] {
    let id = NEXT_FENCE_PAYLOAD.fetch_add(1, Ordering::Relaxed);
    let mut payload = [0; 8];
    payload[..4].copy_from_slice(&id.to_be_bytes());
    payload[4..].copy_from_slice(&(!id).to_be_bytes());
    payload
}
