use crate::{Rect, VncError};
use tokio::io::{AsyncRead, AsyncReadExt};

pub(crate) const MAX_PIXELS: usize = 8_294_400;
pub(crate) const MAX_DIMENSION: u16 = 8192;
pub(crate) const MAX_COMPRESSED: usize = 64 * 1024 * 1024;
pub(crate) const MAX_TEXT: usize = 1024 * 1024;
pub(crate) const MAX_NAME: usize = 4096;

pub(crate) fn dimensions(width: u16, height: u16) -> Result<(), VncError> {
    if width == 0
        || height == 0
        || width > MAX_DIMENSION
        || height > MAX_DIMENSION
        || usize::from(width) * usize::from(height) > MAX_PIXELS
    {
        return Err(VncError::InvalidImageData);
    }
    Ok(())
}

pub(crate) fn rectangle(rect: &Rect, screen: (u16, u16)) -> Result<(), VncError> {
    dimensions(rect.width, rect.height)?;
    if u32::from(rect.x) + u32::from(rect.width) > u32::from(screen.0)
        || u32::from(rect.y) + u32::from(rect.height) > u32::from(screen.1)
    {
        return Err(VncError::InvalidImageData);
    }
    Ok(())
}

pub(crate) async fn string<S: AsyncRead + Unpin>(
    reader: &mut S,
    limit: usize,
) -> Result<String, VncError> {
    let length = reader.read_u32().await? as usize;
    if length > limit {
        return Err(VncError::General("VNC string exceeds size limit".into()));
    }
    let mut bytes = vec![0; length];
    reader.read_exact(&mut bytes).await?;
    Ok(decode_cut_text(&bytes))
}

/// Decodes clipboard text that arrived as raw bytes.
///
/// RFB CutText is documented as ISO 8859-1, but several servers (x11vnc
/// among them) forward the X selection bytes as-is, which on modern desktops
/// is UTF-8. Strict UTF-8 is tried first so UTF-8 servers decode exactly;
/// otherwise the bytes are decoded as Latin-1, which always succeeds.
pub(crate) fn decode_cut_text(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|&byte| byte as char).collect(),
    }
}

/// Encodes clipboard text as Latin-1 wire bytes.
///
/// Every character must fit in one byte; anything above U+00FF cannot be
/// represented in the plain CutText message and is rejected so the caller
/// can use the extended clipboard instead.
pub(crate) fn encode_cut_text_latin1(text: &str) -> Result<Vec<u8>, VncError> {
    let mut bytes = Vec::with_capacity(text.len());
    for character in text.chars() {
        let code = character as u32;
        if code > 0xff {
            return Err(VncError::General(format!(
                "Character U+{code:04X} is outside the Latin-1 clipboard range"
            )));
        }
        bytes.push(code as u8);
    }
    Ok(bytes)
}
