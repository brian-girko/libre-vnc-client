use crate::{PixelFormat, Rect, VncEncoding, VncError};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub(super) const FENCE_BLOCK_BEFORE: u32 = 1 << 0;
pub(super) const FENCE_BLOCK_AFTER: u32 = 1 << 1;
pub(super) const FENCE_SYNC_NEXT: u32 = 1 << 2;
pub(super) const FENCE_REQUEST: u32 = 1 << 31;
pub(super) const MAX_FENCE_PAYLOAD: usize = 64;

// Extended clipboard format bits (lower 16 bits of the flags word).
pub(super) const EXT_CLIP_FORMAT_TEXT: u32 = 1 << 0;
// Extended clipboard action bits (upper 8 bits of the flags word).
pub(super) const EXT_CLIP_ACTION_CAPS: u32 = 1 << 24;
pub(super) const EXT_CLIP_ACTION_REQUEST: u32 = 1 << 25;
pub(super) const EXT_CLIP_ACTION_PEEK: u32 = 1 << 26;
pub(super) const EXT_CLIP_ACTION_NOTIFY: u32 = 1 << 27;
pub(super) const EXT_CLIP_ACTION_PROVIDE: u32 = 1 << 28;

#[derive(Debug)]
pub(super) struct ExtClipboard {
    pub(super) flags: u32,
    /// Total byte count declared by the message length field.
    pub(super) total: usize,
    /// Decoded UTF-8 text; only set for a provide message whose text could
    /// be inflated within the size limits.
    pub(super) text: Option<String>,
}

#[derive(Debug)]
pub(super) struct Fence {
    pub(super) flags: u32,
    pub(super) payload: Vec<u8>,
}

#[derive(Debug)]
pub(super) enum ClientMsg {
    Noop,
    SetPixelFormat(PixelFormat),
    SetEncodings(Vec<VncEncoding>),
    Fence {
        flags: u32,
        payload: Vec<u8>,
    },
    FenceProbe {
        payload: [u8; 8],
        encodings: Vec<VncEncoding>,
    },
    ApplyDisplayEncodings {
        pixel_format: PixelFormat,
        encodings: Vec<VncEncoding>,
        applied: Option<tokio::sync::oneshot::Sender<()>>,
    },
    Reconfigure {
        pixel_format: PixelFormat,
        encodings: Vec<VncEncoding>,
        payload: [u8; 8],
    },
    /// Spotlight arm: raise the quality hint and request one rectangle.
    /// Written as one network write so no other input can interleave between
    /// the two messages. The matching restore is sent separately, only after
    /// the update response arrives (or when the arm expires), so coalescing
    /// servers encode this pass sharply.
    SpotlightArm {
        high: Vec<VncEncoding>,
        rect: Rect,
    },
    FramebufferUpdateRequest(Rect, u8),
    KeyEvent(u32, bool),
    PointerEvent(u16, u16, u8),
    /// Plain Latin-1 clipboard text.
    ClientCutText(Vec<u8>),
    /// Extended clipboard message; `data` is the full payload (flags word
    /// plus any format data) sent with a negative length field.
    ClientCutTextExt(Vec<u8>),
    #[cfg(not(target_arch = "wasm32"))]
    SetDesktopSize(crate::DesktopLayout),
}

fn set_pixel_format_bytes(pixel_format: PixelFormat) -> Vec<u8> {
    let mut bytes = vec![0, 0, 0, 0];
    bytes.extend(<PixelFormat as Into<Vec<u8>>>::into(pixel_format));
    bytes
}

fn set_encodings_bytes(encodings: &[VncEncoding]) -> Vec<u8> {
    let mut bytes = vec![2, 0];
    bytes.extend_from_slice(&(encodings.len() as u16).to_be_bytes());
    for &encoding in encodings {
        bytes.extend_from_slice(&u32::from(encoding).to_be_bytes());
    }
    bytes
}

fn fence_bytes(flags: u32, payload: &[u8]) -> Result<Vec<u8>, VncError> {
    if payload.len() > MAX_FENCE_PAYLOAD {
        return Err(VncError::General(
            "Fence payload exceeds 64 bytes".to_owned(),
        ));
    }
    let mut bytes = vec![248, 0, 0, 0];
    bytes.extend_from_slice(&flags.to_be_bytes());
    bytes.push(payload.len() as u8);
    bytes.extend_from_slice(payload);
    Ok(bytes)
}

impl ClientMsg {
    pub(super) async fn write<S>(self, writer: &mut S) -> Result<(), VncError>
    where
        S: AsyncWrite + Unpin,
    {
        match self {
            ClientMsg::Noop => Ok(()),
            ClientMsg::SetPixelFormat(pixel_format) => {
                writer
                    .write_all(&set_pixel_format_bytes(pixel_format))
                    .await?;
                Ok(())
            }
            ClientMsg::SetEncodings(encodings) => {
                //  +--------------+--------------+---------------------+
                // | No. of bytes | Type [Value] | Description         |
                // +--------------+--------------+---------------------+
                // | 1            | U8 [2]       | message-type        |
                // | 1            |              | padding             |
                // | 2            | U16          | number-of-encodings |
                // +--------------+--------------+---------------------+

                // This is followed by number-of-encodings repetitions of the following:
                // +--------------+--------------+---------------+
                // | No. of bytes | Type [Value] | Description   |
                // +--------------+--------------+---------------+
                // | 4            | S32          | encoding-type |
                // +--------------+--------------+---------------+
                writer.write_all(&set_encodings_bytes(&encodings)).await?;
                Ok(())
            }
            ClientMsg::Fence { flags, payload } => {
                writer.write_all(&fence_bytes(flags, &payload)?).await?;
                Ok(())
            }
            ClientMsg::FenceProbe { payload, encodings } => {
                let mut bytes = fence_bytes(FENCE_SYNC_NEXT | FENCE_REQUEST, &payload)?;
                bytes.extend(set_encodings_bytes(&encodings));
                writer.write_all(&bytes).await?;
                Ok(())
            }
            ClientMsg::ApplyDisplayEncodings { encodings, .. } => {
                writer.write_all(&set_encodings_bytes(&encodings)).await?;
                Ok(())
            }
            ClientMsg::Reconfigure {
                pixel_format,
                encodings,
                payload,
            } => {
                // SyncNext makes SetPixelFormat atomic with respect to the
                // fence response. Keep all three messages in one network write
                // so no other input can interleave with the reconfiguration.
                let mut bytes = fence_bytes(FENCE_SYNC_NEXT | FENCE_REQUEST, &payload)?;
                bytes.extend(set_pixel_format_bytes(pixel_format));
                bytes.extend(set_encodings_bytes(&encodings));
                writer.write_all(&bytes).await?;
                Ok(())
            }
            ClientMsg::SpotlightArm { high, rect } => {
                // Servers apply SetEncodings immediately and encode each
                // framebuffer update request with the hint they last
                // received. Raising the hint before the rectangle request
                // sharpens the next damage pass; the restore follows only
                // after the response, so it can never overtake the encode.
                let mut bytes = set_encodings_bytes(&high);
                bytes.push(3);
                bytes.push(1);
                bytes.extend_from_slice(&rect.x.to_be_bytes());
                bytes.extend_from_slice(&rect.y.to_be_bytes());
                bytes.extend_from_slice(&rect.width.to_be_bytes());
                bytes.extend_from_slice(&rect.height.to_be_bytes());
                writer.write_all(&bytes).await?;
                Ok(())
            }
            ClientMsg::FramebufferUpdateRequest(rect, incremental) => {
                // +--------------+--------------+--------------+
                // | No. of bytes | Type [Value] | Description  |
                // +--------------+--------------+--------------+
                // | 1            | U8 [3]       | message-type |
                // | 1            | U8           | incremental  |
                // | 2            | U16          | x-position   |
                // | 2            | U16          | y-position   |
                // | 2            | U16          | width        |
                // | 2            | U16          | height       |
                // +--------------+--------------+--------------+
                let mut payload = vec![3, incremental];
                payload.extend_from_slice(&rect.x.to_be_bytes());
                payload.extend_from_slice(&rect.y.to_be_bytes());
                payload.extend_from_slice(&rect.width.to_be_bytes());
                payload.extend_from_slice(&rect.height.to_be_bytes());
                writer.write_all(&payload).await?;
                Ok(())
            }
            ClientMsg::KeyEvent(keycode, down) => {
                // +--------------+--------------+--------------+
                // | No. of bytes | Type [Value] | Description  |
                // +--------------+--------------+--------------+
                // | 1            | U8 [4]       | message-type |
                // | 1            | U8           | down-flag    |
                // | 2            |              | padding      |
                // | 4            | U32          | key          |
                // +--------------+--------------+--------------+
                let mut payload = vec![4, down as u8, 0, 0];
                payload.write_u32(keycode).await?;
                writer.write_all(&payload).await?;
                Ok(())
            }
            ClientMsg::PointerEvent(x, y, mask) => {
                // +--------------+--------------+--------------+
                // | No. of bytes | Type [Value] | Description  |
                // +--------------+--------------+--------------+
                // | 1            | U8 [5]       | message-type |
                // | 1            | U8           | button-mask  |
                // | 2            | U16          | x-position   |
                // | 2            | U16          | y-position   |
                // +--------------+--------------+--------------+
                let mut payload = vec![5, mask];
                payload.write_u16(x).await?;
                payload.write_u16(y).await?;
                writer.write_all(&payload).await?;
                Ok(())
            }
            #[cfg(not(target_arch = "wasm32"))]
            ClientMsg::SetDesktopSize(layout) => {
                layout.validate()?;
                let mut payload = vec![251, 0];
                payload.extend_from_slice(&layout.width.to_be_bytes());
                payload.extend_from_slice(&layout.height.to_be_bytes());
                payload.extend_from_slice(&[layout.screens.len() as u8, 0]);
                for screen in layout.screens {
                    payload.extend_from_slice(&screen.id.to_be_bytes());
                    payload.extend_from_slice(&screen.x.to_be_bytes());
                    payload.extend_from_slice(&screen.y.to_be_bytes());
                    payload.extend_from_slice(&screen.width.to_be_bytes());
                    payload.extend_from_slice(&screen.height.to_be_bytes());
                    payload.extend_from_slice(&screen.flags.to_be_bytes());
                }
                // Some servers release resize confirmations only with an outstanding
                // update request. Keep it ordered with the resize and bounded to one pixel.
                payload.extend_from_slice(&[3, 1, 0, 0, 0, 0, 0, 1, 0, 1]);
                writer.write_all(&payload).await?;
                Ok(())
            }
            ClientMsg::ClientCutText(bytes) => {
                //   +--------------+--------------+--------------+
                //   | No. of bytes | Type [Value] | Description  |
                //   +--------------+--------------+--------------+
                //   | 1            | U8 [6]       | message-type |
                //   | 3            |              | padding      |
                //   | 4            | U32          | length       |
                //   | length       | U8 array     | text         |
                //   +--------------+--------------+--------------+
                //
                // `bytes` holds Latin-1 wire text: one byte per character.
                let mut payload = vec![6_u8, 0, 0, 0];
                payload.write_u32(bytes.len() as u32).await?;
                payload.extend_from_slice(&bytes);
                writer.write_all(&payload).await?;
                Ok(())
            }
            ClientMsg::ClientCutTextExt(data) => {
                // Extended clipboard message: the length field is signed and
                // negative, with abs(length) as the number of following bytes.
                let mut payload = vec![6_u8, 0, 0, 0];
                payload
                    .write_u32((data.len() as i32).wrapping_neg() as u32)
                    .await?;
                payload.extend_from_slice(&data);
                writer.write_all(&payload).await?;
                Ok(())
            }
        }
    }
}

#[derive(Debug)]
pub(super) enum ServerMsg {
    FramebufferUpdate(u16),
    SetColorMapEntries {
        first: u16,
        colors: Vec<[u8; 3]>,
    },
    Bell,
    ServerCutText(String),
    ServerCutTextExt(ExtClipboard),
    Fence(Fence),
}

impl ServerMsg {
    pub(super) async fn read<S>(reader: &mut S) -> Result<Self, VncError>
    where
        S: AsyncRead + Unpin,
    {
        let server_msg = reader.read_u8().await?;

        match server_msg {
            0 => {
                // FramebufferUpdate
                //   +--------------+--------------+----------------------+
                //   | No. of bytes | Type [Value] | Description          |
                //   +--------------+--------------+----------------------+
                //   | 1            | U8 [0]       | message-type         |
                //   | 1            |              | padding              |
                //   | 2            | U16          | number-of-rectangles |
                //   +--------------+--------------+----------------------+
                let _padding = reader.read_u8().await?;
                let rects = reader.read_u16().await?;
                Ok(ServerMsg::FramebufferUpdate(rects))
            }
            1 => {
                // SetColorMapEntries
                // +--------------+--------------+------------------+
                // | No. of bytes | Type [Value] | Description      |
                // +--------------+--------------+------------------+
                // | 1            | U8 [1]       | message-type     |
                // | 1            |              | padding          |
                // | 2            | U16          | first-color      |
                // | 2            | U16          | number-of-colors |
                // +--------------+--------------+------------------+
                let mut padding = [0; 1];
                reader.read_exact(&mut padding).await?;
                let first = reader.read_u16().await?;
                let count = reader.read_u16().await? as usize;
                if count > 256 || usize::from(first).saturating_add(count) > 256 {
                    return Err(VncError::InvalidImageData);
                }
                let mut colors = Vec::with_capacity(count);
                for _ in 0..count {
                    let red = reader.read_u16().await?;
                    let green = reader.read_u16().await?;
                    let blue = reader.read_u16().await?;
                    colors.push([
                        ((u32::from(red) * 255 + 32767) / 65535) as u8,
                        ((u32::from(green) * 255 + 32767) / 65535) as u8,
                        ((u32::from(blue) * 255 + 32767) / 65535) as u8,
                    ]);
                }
                Ok(Self::SetColorMapEntries { first, colors })
            }
            2 => {
                // Bell
                //   +--------------+--------------+--------------+
                //   | No. of bytes | Type [Value] | Description  |
                //   +--------------+--------------+--------------+
                //   | 1            | U8 [2]       | message-type |
                //   +--------------+--------------+--------------+
                Ok(ServerMsg::Bell)
            }
            3 => {
                // ServerCutText
                // +--------------+--------------+--------------+
                // | No. of bytes | Type [Value] | Description  |
                // +--------------+--------------+--------------+
                // | 1            | U8 [3]       | message-type |
                // | 3            |              | padding      |
                // | 4            | S32          | length       |
                // | length       | U8 array     | text         |
                // +--------------+--------------+--------------+
                //
                // A negative length switches to the extended clipboard
                // format: abs(length) bytes follow, starting with a flags
                // word (see the Extended Clipboard Pseudo-Encoding).
                let mut padding = [0; 3];
                reader.read_exact(&mut padding).await?;
                let length = reader.read_i32().await?;
                if length >= 0 {
                    if length as usize > crate::limits::MAX_TEXT {
                        return Err(VncError::InvalidImageData);
                    }
                    let mut bytes = vec![0; length as usize];
                    reader.read_exact(&mut bytes).await?;
                    Ok(Self::ServerCutText(crate::limits::decode_cut_text(&bytes)))
                } else {
                    let total = length.unsigned_abs() as usize;
                    if total < 4 {
                        // The flags word cannot be read, so the stream
                        // position is unrecoverable: fail like TigerVNC's
                        // protocol error does.
                        return Err(VncError::InvalidImageData);
                    }
                    if total > crate::limits::MAX_COMPRESSED {
                        // No legitimate server sends this; draining it could
                        // block forever on a stalled peer, so fail instead.
                        return Err(VncError::InvalidImageData);
                    }
                    let mut bytes = vec![0; total];
                    reader.read_exact(&mut bytes).await?;
                    let flags = u32::from_be_bytes(bytes[0..4].try_into().unwrap());
                    tracing::debug!(
                        target: "vnc",
                        "extended clipboard message: {total} bytes, flags {flags:#010x}, head {}",
                        hex_head(&bytes[..total.min(24)])
                    );
                    let payload = &bytes[4..];
                    let text = if flags & EXT_CLIP_ACTION_CAPS != 0 {
                        // Capabilities carry one maximum-size U32 per format
                        // bit; this client never sends unsolicited data, so
                        // the sizes are informational only.
                        None
                    } else if flags & EXT_CLIP_ACTION_PROVIDE != 0 {
                        inflate_ext_text(payload, flags)
                    } else {
                        // Notify, request and peek carry no data.
                        None
                    };
                    Ok(Self::ServerCutTextExt(ExtClipboard {
                        flags,
                        total,
                        text,
                    }))
                }
            }
            248 => {
                // ClientFence and ServerFence have the same wire layout.
                let mut padding = [0; 3];
                reader.read_exact(&mut padding).await?;
                let flags = reader.read_u32().await?;
                let length = reader.read_u8().await? as usize;
                if length > MAX_FENCE_PAYLOAD {
                    return Err(VncError::InvalidImageData);
                }
                let mut payload = vec![0; length];
                reader.read_exact(&mut payload).await?;
                Ok(ServerMsg::Fence(Fence { flags, payload }))
            }
            _ => Err(VncError::WrongServerMessage),
        }
    }
}

/// Builds the 4-byte flags word for an extended clipboard message.
fn ext_clipboard_flags(actions: u32, formats: u32) -> Vec<u8> {
    (actions | formats).to_be_bytes().to_vec()
}

/// Capabilities reply: this client can receive UTF-8 text through the
/// notify/request/provide actions but never unsolicited data (zero maximum
/// size), so servers must announce clipboard changes before sending.
pub(super) fn ext_clipboard_caps() -> Vec<u8> {
    let actions = EXT_CLIP_ACTION_CAPS
        | EXT_CLIP_ACTION_REQUEST
        | EXT_CLIP_ACTION_PEEK
        | EXT_CLIP_ACTION_NOTIFY
        | EXT_CLIP_ACTION_PROVIDE;
    let mut bytes = ext_clipboard_flags(actions, EXT_CLIP_FORMAT_TEXT);
    bytes.extend_from_slice(&0_u32.to_be_bytes());
    bytes
}

/// Announces that this client's clipboard holds UTF-8 text.
pub(super) fn ext_clipboard_notify() -> Vec<u8> {
    ext_clipboard_flags(EXT_CLIP_ACTION_NOTIFY, EXT_CLIP_FORMAT_TEXT)
}

/// Asks the server to provide its clipboard as UTF-8 text.
pub(super) fn ext_clipboard_request() -> Vec<u8> {
    ext_clipboard_flags(EXT_CLIP_ACTION_REQUEST, EXT_CLIP_FORMAT_TEXT)
}

/// Builds a provide message carrying UTF-8 text inside a zlib stream: a U32
/// size followed by the data for the text format, the text itself terminated
/// with a null byte as the format requires.
pub(super) fn ext_clipboard_provide(text: &str) -> Result<Vec<u8>, VncError> {
    // Lone carriage returns and bare newlines become CRLF pairs, as the
    // extended clipboard format defines.
    let normalized = text
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\n', "\r\n");
    let mut encoded = normalized.into_bytes();
    encoded.push(0);
    let mut stream = Vec::with_capacity(4 + encoded.len());
    stream.extend_from_slice(&(encoded.len() as u32).to_be_bytes());
    stream.extend_from_slice(&encoded);
    let compressed = zlib_compress(&stream)?;
    let mut payload = ext_clipboard_flags(EXT_CLIP_ACTION_PROVIDE, EXT_CLIP_FORMAT_TEXT);
    payload.extend_from_slice(&compressed);
    Ok(payload)
}

/// Inflates a provide payload and extracts the UTF-8 text format.
///
/// Tolerates three known server deviations: a payload compressed with raw
/// deflate instead of a zlib stream, a stream truncated by an undercounted
/// compressed size (QEMU cuts the stream short while the text pair is already
/// complete), and advertised format bits whose data pairs are missing.
/// Returns `None` when the text could not be recovered; the diagnostics then
/// logged make the deviation identifiable.
fn inflate_ext_text(payload: &[u8], flags: u32) -> Option<String> {
    let mut failed = Vec::new();
    for (label, zlib_header) in [("zlib", true), ("raw deflate", false)] {
        let (inflated, stream_end) = match inflate_partial(payload, zlib_header) {
            Ok(result) => result,
            Err(error) => {
                failed.push(format!("{label}: {error}"));
                continue;
            }
        };
        let text = parse_ext_pairs(&inflated, flags, label);
        if text.is_some() {
            if !stream_end {
                tracing::warn!(
                    target: "vnc",
                    "ext clipboard provide: the {label} stream ended prematurely after {} inflated bytes, but the text was already complete; the server likely undercounts the compressed size",
                    inflated.len()
                );
            }
            return text;
        }
        tracing::warn!(
            target: "vnc",
            "ext clipboard provide: no complete text pair after {label} inflate: {} inflated bytes, flags {flags:#010x}, inflated head {}",
            inflated.len(),
            hex_head(&inflated[..inflated.len().min(24)])
        );
        failed.push(format!(
            "{label}: inflated {} bytes without a complete text pair",
            inflated.len()
        ));
    }
    tracing::warn!(
        target: "vnc",
        "ext clipboard provide could not be decoded: payload {} bytes, flags {flags:#010x}, head {}; attempts: {}",
        payload.len(),
        hex_head(payload),
        failed.join("; ")
    );
    None
}

/// Parses the size/data pairs of a provide payload for the advertised
/// format bits. A pair that runs past the inflated data only stops the
/// walk; formats decoded before it are kept.
fn parse_ext_pairs(inflated: &[u8], flags: u32, label: &str) -> Option<String> {
    let mut cursor = 0;
    let mut text = None;
    for bit in 0..16_u32 {
        let format = 1 << bit;
        if flags & format == 0 {
            continue;
        }
        if cursor + 4 > inflated.len() {
            tracing::warn!(
                target: "vnc",
                "ext clipboard provide ({label}) has no data pair for format bit {bit}: {} inflated bytes; keeping earlier formats",
                inflated.len()
            );
            break;
        }
        let size = u32::from_be_bytes(inflated[cursor..cursor + 4].try_into().ok()?) as usize;
        cursor += 4;
        if cursor + size > inflated.len() {
            tracing::warn!(
                target: "vnc",
                "ext clipboard provide ({label}) format bit {bit} declares {size} bytes beyond the {} inflated; keeping earlier formats",
                inflated.len()
            );
            break;
        }
        let data = &inflated[cursor..cursor + size];
        cursor += size;
        if format == EXT_CLIP_FORMAT_TEXT {
            text = decode_ext_text(data);
        }
    }
    text
}

/// First bytes as hex, for one-line diagnostics.
fn hex_head(bytes: &[u8]) -> String {
    bytes
        .iter()
        .take(24)
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Strips the terminating null and decodes UTF-8, tolerating invalid
/// sequences from third-party servers.
fn decode_ext_text(data: &[u8]) -> Option<String> {
    let bytes = data.strip_suffix(&[0]).unwrap_or(data);
    Some(String::from_utf8_lossy(bytes).into_owned())
}

fn zlib_compress(data: &[u8]) -> Result<Vec<u8>, VncError> {
    use flate2::write::ZlibEncoder;
    use std::io::Write;
    let mut encoder = ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder
        .write_all(data)
        .map_err(|_| VncError::InvalidImageData)?;
    encoder.finish().map_err(|_| VncError::InvalidImageData)
}

/// Decompresses a clipboard payload leniently: the produced bytes are kept
/// even when the stream turns out to be truncated (a server-declared size
/// below the real compressed length), so a complete text pair inside the
/// partial output stays usable. Returns the inflated bytes and whether the
/// stream ended cleanly.
fn inflate_partial(payload: &[u8], zlib_header: bool) -> Result<(Vec<u8>, bool), String> {
    let limit = crate::limits::MAX_TEXT;
    let mut decompressor = flate2::Decompress::new(zlib_header);
    let mut out = Vec::new();
    let mut scratch = [0_u8; 8192];
    let mut in_pos = 0_usize;
    loop {
        if out.len() > limit {
            return Err(format!("inflated size exceeds the {limit} byte limit"));
        }
        let in_before = decompressor.total_in();
        let out_before = decompressor.total_out();
        let result = decompressor.decompress(
            &payload[in_pos..],
            &mut scratch,
            flate2::FlushDecompress::None,
        );
        let consumed = (decompressor.total_in() - in_before) as usize;
        let produced = (decompressor.total_out() - out_before) as usize;
        in_pos += consumed;
        out.extend_from_slice(&scratch[..produced]);
        match result {
            Ok(flate2::Status::StreamEnd) => return Ok((out, true)),
            Ok(flate2::Status::BufError) => {
                // Needs more input than the message holds: a truncated
                // stream. Whatever was produced stays usable.
                return Ok((out, false));
            }
            Ok(flate2::Status::Ok) => {
                if consumed == 0 && produced == 0 {
                    return Ok((out, false));
                }
                if in_pos >= payload.len() {
                    return Ok((out, false));
                }
            }
            Err(error) => return Err(format!("decompress failed: {error}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::encode_cut_text_latin1;

    async fn read_message(bytes: &[u8]) -> Result<ServerMsg, VncError> {
        ServerMsg::read(&mut &bytes[..]).await
    }

    #[test]
    fn plain_cut_text_decodes_latin1() {
        // é as a single Latin-1 byte decodes exactly; UTF-8 bytes decode as
        // UTF-8 when the server sends them that way.
        let mut message = vec![3, 0, 0, 0];
        message.extend_from_slice(&1_u32.to_be_bytes());
        message.push(0xe9);
        let text = futures::executor::block_on(read_message(&message)).unwrap();
        assert!(matches!(text, ServerMsg::ServerCutText(ref s) if s == "é"));

        let mut message = vec![3, 0, 0, 0];
        let bytes = "héllo ☃\n".as_bytes();
        message.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
        message.extend_from_slice(bytes);
        let text = futures::executor::block_on(read_message(&message)).unwrap();
        assert!(matches!(text, ServerMsg::ServerCutText(ref s) if s == "héllo ☃\n"));
    }

    #[test]
    fn caps_message_is_parsed_without_data() {
        // ServerCutText with caps | notify | request | provide actions and
        // the text format, followed by one zero size entry.
        let mut message = vec![3, 0, 0, 0];
        message.extend_from_slice(&(-8_i32).to_be_bytes());
        message.extend_from_slice(
            &(EXT_CLIP_ACTION_CAPS
                | EXT_CLIP_ACTION_REQUEST
                | EXT_CLIP_ACTION_NOTIFY
                | EXT_CLIP_ACTION_PROVIDE
                | EXT_CLIP_FORMAT_TEXT)
                .to_be_bytes(),
        );
        message.extend_from_slice(&0_u32.to_be_bytes());
        let message = futures::executor::block_on(read_message(&message)).unwrap();
        match message {
            ServerMsg::ServerCutTextExt(ext) => {
                assert_eq!(ext.text, None);
                assert!(ext.flags & EXT_CLIP_ACTION_CAPS != 0);
            }
            other => panic!("unexpected message: {other:?}"),
        }
    }

    #[test]
    fn provide_round_trips_utf8() {
        let payload = ext_clipboard_provide("héllo ☃").unwrap();
        let mut message = vec![3, 0, 0, 0];
        let length = payload.len() as i32;
        message.extend_from_slice(&(-length).to_be_bytes());
        message.extend_from_slice(&payload);
        let message = futures::executor::block_on(read_message(&message)).unwrap();
        match message {
            ServerMsg::ServerCutTextExt(ext) => {
                assert_eq!(ext.text.as_deref(), Some("héllo ☃"));
            }
            other => panic!("unexpected message: {other:?}"),
        }
    }

    #[test]
    fn provide_normalizes_line_endings() {
        let payload = ext_clipboard_provide("a\nb\rc\r\nd").unwrap();
        let mut message = vec![3, 0, 0, 0];
        let length = payload.len() as i32;
        message.extend_from_slice(&(-length).to_be_bytes());
        message.extend_from_slice(&payload);
        let message = futures::executor::block_on(read_message(&message)).unwrap();
        match message {
            ServerMsg::ServerCutTextExt(ext) => {
                assert_eq!(ext.text.as_deref(), Some("a\r\nb\r\nc\r\nd"));
            }
            other => panic!("unexpected message: {other:?}"),
        }
    }

    #[test]
    fn malformed_extended_message_is_rejected() {
        // A negative length shorter than the flags word cannot be parsed and
        // leaves the stream position unrecoverable: fatal, as TigerVNC does.
        let mut message = vec![3, 0, 0, 0];
        message.extend_from_slice(&(-2_i32).to_be_bytes());
        message.extend_from_slice(&[0, 0]);
        let result = futures::executor::block_on(read_message(&message));
        assert!(result.is_err());
    }

    #[test]
    fn oversized_pair_header_yields_no_text() {
        use flate2::write::ZlibEncoder;
        use std::io::Write;
        // A provide whose pair header announces a byte count the stream does
        // not hold must not decode into text.
        let mut stream = Vec::new();
        stream.extend_from_slice(&5_u32.to_be_bytes());
        stream.extend_from_slice(b"word");
        let mut encoder = ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(&stream).unwrap();
        let compressed = encoder.finish().unwrap();

        let mut message = vec![3, 0, 0, 0];
        let length = (4 + compressed.len()) as i32;
        message.extend_from_slice(&(-length).to_be_bytes());
        message.extend_from_slice(&(EXT_CLIP_ACTION_PROVIDE | EXT_CLIP_FORMAT_TEXT).to_be_bytes());
        message.extend_from_slice(&compressed);
        let message = futures::executor::block_on(read_message(&message)).unwrap();
        match message {
            ServerMsg::ServerCutTextExt(ext) => {
                assert_eq!(ext.text, None);
            }
            other => panic!("unexpected message: {other:?}"),
        }
    }

    #[test]
    fn qemu_truncated_stream_still_yields_the_text() {
        // Captured from a QEMU server (virt-manager): the declared compressed
        // size is below the real stream length, so the zlib stream ends
        // prematurely right after the text pair. The lenient inflate keeps
        // the partial output and the text must still decode.
        let payload: Vec<u8> = [
            0x78, 0x9c, 0x62, 0x60, 0x60, 0x60, 0x4f, 0x4c, 0x29, 0x06, 0x42, 0x06, 0x00, 0x00,
            0x00, 0x00, 0xff, 0xff,
        ]
        .to_vec();
        let mut message = vec![3, 0, 0, 0];
        let length = (4 + payload.len()) as i32;
        message.extend_from_slice(&(-length).to_be_bytes());
        message.extend_from_slice(&(EXT_CLIP_ACTION_PROVIDE | EXT_CLIP_FORMAT_TEXT).to_be_bytes());
        message.extend_from_slice(&payload);
        let message = futures::executor::block_on(read_message(&message)).unwrap();
        match message {
            ServerMsg::ServerCutTextExt(ext) => {
                assert_eq!(ext.text.as_deref(), Some("adsdsd"));
            }
            other => panic!("unexpected message: {other:?}"),
        }
    }

    #[test]
    fn raw_deflate_payload_falls_back() {
        use flate2::write::DeflateEncoder;
        use std::io::Write;
        // A server that skips the zlib header: raw deflate of the size/data
        // pair must still decode.
        let mut stream = Vec::new();
        stream.extend_from_slice(&4_u32.to_be_bytes());
        stream.extend_from_slice(b"word");
        let mut encoder = DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(&stream).unwrap();
        let compressed = encoder.finish().unwrap();

        let mut message = vec![3, 0, 0, 0];
        let length = 4 + compressed.len() as i32;
        message.extend_from_slice(&(-length).to_be_bytes());
        message.extend_from_slice(&(EXT_CLIP_ACTION_PROVIDE | EXT_CLIP_FORMAT_TEXT).to_be_bytes());
        message.extend_from_slice(&compressed);
        let message = futures::executor::block_on(read_message(&message)).unwrap();
        match message {
            ServerMsg::ServerCutTextExt(ext) => {
                assert_eq!(ext.text.as_deref(), Some("word"));
            }
            other => panic!("unexpected message: {other:?}"),
        }
    }

    #[test]
    fn missing_pair_keeps_the_text_decoded_so_far() {
        // A server advertising two formats but only sending the text pair
        // must still yield the text instead of dropping the message.
        let payload = ext_clipboard_provide("word").unwrap();
        // Add the HTML format bit without providing its data pair.
        let flags = EXT_CLIP_ACTION_PROVIDE | EXT_CLIP_FORMAT_TEXT | (1 << 2);
        let mut message = vec![3, 0, 0, 0];
        let length = payload.len() as i32;
        message.extend_from_slice(&(-length).to_be_bytes());
        message.extend_from_slice(&payload);
        // Overwrite the flags word inside the message body.
        message[8..12].copy_from_slice(&flags.to_be_bytes());
        let message = futures::executor::block_on(read_message(&message)).unwrap();
        match message {
            ServerMsg::ServerCutTextExt(ext) => {
                assert_eq!(ext.text.as_deref(), Some("word"));
            }
            other => panic!("unexpected message: {other:?}"),
        }
    }

    #[test]
    fn latin1_encoding_rejects_out_of_range_characters() {
        assert_eq!(encode_cut_text_latin1("héllo").unwrap(), b"h\xe9llo");
        assert!(encode_cut_text_latin1("snowman ☃").is_err());
    }
}