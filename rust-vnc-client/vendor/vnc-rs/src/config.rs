use crate::VncError;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// The registered extended-clipboard pseudo-encoding number, 0xc0a1e5ce,
/// interpreted as a signed S32 on the wire.
pub(crate) const EXTENDED_CLIPBOARD_ENCODING: i32 = 0xc0a1e5ce_u32 as i32;

/// All supported vnc encodings
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum VncEncoding {
    Raw = 0,
    CopyRect = 1,
    // Rre = 2,
    // Hextile = 5,
    Tight = 7,
    Trle = 15,
    Zrle = 16,
    Jpeg = 21,
    /// UltraVNC/TigerVNC extended clipboard (UTF-8). Servers supporting it
    /// answer every SetEncodings containing this value with a capabilities
    /// ServerCutText; see `Extended Clipboard Pseudo-Encoding` in rfbproto.
    /// The registered value 0xc0a1e5ce is negative as a signed S32 encoding.
    ExtendedClipboard = 0xc0a1e5ce_u32 as i32,
    QualityLevel0 = -32,
    QualityLevel1 = -31,
    QualityLevel2 = -30,
    QualityLevel3 = -29,
    QualityLevel4 = -28,
    QualityLevel5 = -27,
    QualityLevel6 = -26,
    QualityLevel7 = -25,
    QualityLevel8 = -24,
    QualityLevel9 = -23,
    CursorPseudo = -239,
    DesktopSizePseudo = -223,
    LastRectPseudo = -224,
    ExtendedDesktopSizePseudo = -308,
    Fence = -312,
}

impl From<u32> for VncEncoding {
    fn from(num: u32) -> Self {
        Self::from_wire(num).unwrap_or(Self::Raw)
    }
}

impl VncEncoding {
    pub fn quality_level(level: u8) -> Result<Self, VncError> {
        match level {
            0 => Ok(Self::QualityLevel0),
            1 => Ok(Self::QualityLevel1),
            2 => Ok(Self::QualityLevel2),
            3 => Ok(Self::QualityLevel3),
            4 => Ok(Self::QualityLevel4),
            5 => Ok(Self::QualityLevel5),
            6 => Ok(Self::QualityLevel6),
            7 => Ok(Self::QualityLevel7),
            8 => Ok(Self::QualityLevel8),
            9 => Ok(Self::QualityLevel9),
            _ => Err(VncError::InvalidImageData),
        }
    }

    pub(crate) fn is_quality_level(&self) -> bool {
        matches!(
            self,
            Self::QualityLevel0
                | Self::QualityLevel1
                | Self::QualityLevel2
                | Self::QualityLevel3
                | Self::QualityLevel4
                | Self::QualityLevel5
                | Self::QualityLevel6
                | Self::QualityLevel7
                | Self::QualityLevel8
                | Self::QualityLevel9
        )
    }

    pub fn with_quality_level(encodings: &[Self], level: u8) -> Result<Vec<Self>, VncError> {
        let quality = Self::quality_level(level)?;
        let mut updated = encodings.to_vec();
        updated.retain(|encoding| !encoding.is_quality_level());
        updated.push(quality);
        Ok(updated)
    }

    pub(crate) fn from_wire(num: u32) -> Result<Self, VncError> {
        match num as i32 {
            0 => Ok(Self::Raw),
            1 => Ok(Self::CopyRect),
            7 => Ok(Self::Tight),
            15 => Ok(Self::Trle),
            16 => Ok(Self::Zrle),
            21 => Ok(Self::Jpeg),
            // The registered extended-clipboard value 0xc0a1e5ce, negative
            // as a signed S32 encoding number.
            EXTENDED_CLIPBOARD_ENCODING => Ok(Self::ExtendedClipboard),
            -239 => Ok(Self::CursorPseudo),
            -223 => Ok(Self::DesktopSizePseudo),
            -224 => Ok(Self::LastRectPseudo),
            -308 => Ok(Self::ExtendedDesktopSizePseudo),
            -312 => Ok(Self::Fence),
            _ => Err(VncError::InvalidImageData),
        }
    }
}

impl From<VncEncoding> for u32 {
    fn from(e: VncEncoding) -> Self {
        e as u32
    }
}

/// All supported vnc versions
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Eq)]
#[repr(u8)]
pub enum VncVersion {
    RFB33,
    RFB37,
    RFB38,
}

impl From<[u8; 12]> for VncVersion {
    fn from(version: [u8; 12]) -> Self {
        match &version {
            b"RFB 003.003\n" => VncVersion::RFB33,
            b"RFB 003.007\n" => VncVersion::RFB37,
            b"RFB 003.008\n" => VncVersion::RFB38,
            // https://www.rfc-editor.org/rfc/rfc6143#section-7.1.1
            //  Other version numbers are reported by some servers and clients,
            //  but should be interpreted as 3.3 since they do not implement the
            //  different handshake in 3.7 or 3.8.
            _ => VncVersion::RFB33,
        }
    }
}

impl From<VncVersion> for &[u8; 12] {
    fn from(version: VncVersion) -> Self {
        match version {
            VncVersion::RFB33 => b"RFB 003.003\n",
            VncVersion::RFB37 => b"RFB 003.007\n",
            VncVersion::RFB38 => b"RFB 003.008\n",
        }
    }
}

impl VncVersion {
    /// Read the server's 12-byte version string, returning both the parsed
    /// version and the raw bytes (some servers report non-standard versions).
    pub(crate) async fn read<S>(reader: &mut S) -> Result<(Self, [u8; 12]), VncError>
    where
        S: AsyncRead + Unpin,
    {
        let mut buffer = [0_u8; 12];
        reader.read_exact(&mut buffer).await?;
        Ok((VncVersion::from(buffer), buffer))
    }

    pub(crate) async fn write<S>(self, writer: &mut S) -> Result<(), VncError>
    where
        S: AsyncWrite + Unpin,
    {
        writer
            .write_all(&<VncVersion as Into<&[u8; 12]>>::into(self)[..])
            .await?;
        Ok(())
    }
}

///  Pixel Format Data Structure according to [RFC6143](https://www.rfc-editor.org/rfc/rfc6143.html#section-7.4)
///
/// ```text
/// +--------------+--------------+-----------------+
/// | No. of bytes | Type [Value] | Description     |
/// +--------------+--------------+-----------------+
/// | 1            | U8           | bits-per-pixel  |
/// | 1            | U8           | depth           |
/// | 1            | U8           | big-endian-flag |
/// | 1            | U8           | true-color-flag |
/// | 2            | U16          | red-max         |
/// | 2            | U16          | green-max       |
/// | 2            | U16          | blue-max        |
/// | 1            | U8           | red-shift       |
/// | 1            | U8           | green-shift     |
/// | 1            | U8           | blue-shift      |
/// | 3            |              | padding         |
/// +--------------+--------------+-----------------+
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelFormat {
    /// the number of bits used for each pixel value on the wire
    ///
    /// 8, 16, 32(usually) only
    ///
    pub bits_per_pixel: u8,
    /// Although the depth should
    ///
    /// be consistent with the bits-per-pixel and the various -max values,
    ///
    /// clients do not use it when interpreting pixel data.
    ///
    pub depth: u8,
    /// true if multi-byte pixels are interpreted as big endian
    ///
    pub big_endian_flag: u8,
    /// true then the last six items specify how to extract the red, green and blue intensities from the pixel value
    ///
    pub true_color_flag: u8,
    /// the next three always in big-endian order
    /// no matter how the `big_endian_flag` is set
    ///
    pub red_max: u16,
    pub green_max: u16,
    pub blue_max: u16,
    /// the number of shifts needed to get the red value in a pixel to the least significant bit
    ///
    pub red_shift: u8,
    pub green_shift: u8,
    pub blue_shift: u8,
    _padding_1: u8,
    _padding_2: u8,
    _padding_3: u8,
}

impl From<PixelFormat> for Vec<u8> {
    fn from(pf: PixelFormat) -> Vec<u8> {
        vec![
            pf.bits_per_pixel,
            pf.depth,
            pf.big_endian_flag,
            pf.true_color_flag,
            (pf.red_max >> 8) as u8,
            pf.red_max as u8,
            (pf.green_max >> 8) as u8,
            pf.green_max as u8,
            (pf.blue_max >> 8) as u8,
            pf.blue_max as u8,
            pf.red_shift,
            pf.green_shift,
            pf.blue_shift,
            pf._padding_1,
            pf._padding_2,
            pf._padding_3,
        ]
    }
}

impl TryFrom<[u8; 16]> for PixelFormat {
    type Error = VncError;

    fn try_from(pf: [u8; 16]) -> Result<Self, Self::Error> {
        let bits_per_pixel = pf[0];
        if bits_per_pixel != 8 && bits_per_pixel != 16 && bits_per_pixel != 32 {
            return Err(VncError::WrongPixelFormat);
        }
        let depth = pf[1];
        let big_endian_flag = u8::from(pf[2] != 0);
        let true_color_flag = u8::from(pf[3] != 0);
        let red_max = u16::from_be_bytes(pf[4..6].try_into().unwrap());
        let green_max = u16::from_be_bytes(pf[6..8].try_into().unwrap());
        let blue_max = u16::from_be_bytes(pf[8..10].try_into().unwrap());
        let red_shift = pf[10];
        let green_shift = pf[11];
        let blue_shift = pf[12];
        let _padding_1 = pf[13];
        let _padding_2 = pf[14];
        let _padding_3 = pf[15];
        let format = PixelFormat {
            bits_per_pixel,
            depth,
            big_endian_flag,
            true_color_flag,
            red_max,
            green_max,
            blue_max,
            red_shift,
            green_shift,
            blue_shift,
            _padding_1,
            _padding_2,
            _padding_3,
        };
        format.validate()?;
        Ok(format)
    }
}

impl Default for PixelFormat {
    // by default the pixel transformed is (a << 24 | r << 16 || g << 8 | b) in le
    // which is [b, g, r, a] in network
    fn default() -> Self {
        Self {
            bits_per_pixel: 32,
            depth: 24,
            big_endian_flag: 0,
            true_color_flag: 1,
            red_max: 255,
            green_max: 255,
            blue_max: 255,
            red_shift: 16,
            green_shift: 8,
            blue_shift: 0,
            _padding_1: 0,
            _padding_2: 0,
            _padding_3: 0,
        }
    }
}

impl PixelFormat {
    pub(crate) fn validate(&self) -> Result<(), VncError> {
        if !matches!(self.bits_per_pixel, 8 | 16 | 32)
            || self.depth == 0
            || self.depth > self.bits_per_pixel
            || self.big_endian_flag > 1
            || self.true_color_flag > 1
        {
            return Err(VncError::WrongPixelFormat);
        }
        if self.true_color_flag == 1 {
            let mut mask = 0u64;
            for (max, shift) in [
                (self.red_max, self.red_shift),
                (self.green_max, self.green_shift),
                (self.blue_max, self.blue_shift),
            ] {
                let max = u64::from(max);
                if max == 0 || max & (max + 1) != 0 || shift >= self.bits_per_pixel {
                    return Err(VncError::WrongPixelFormat);
                }
                let component = max << shift;
                if component >= (1u64 << self.bits_per_pixel) || component & mask != 0 {
                    return Err(VncError::WrongPixelFormat);
                }
                mask |= component;
            }
        }
        Ok(())
    }

    // (a << 24 | r << 16 || g << 8 | b) in le
    // [b, g, r, a] in network
    pub fn bgra() -> PixelFormat {
        PixelFormat::default()
    }

    // (a << 24 | b << 16 | g << 8 | r) in le
    // which is [r, g, b, a] in network
    pub fn rgba() -> PixelFormat {
        Self {
            red_shift: 0,
            blue_shift: 16,
            ..Default::default()
        }
    }

    /// Indexed 8-bit pixel format. Pixel values are indices into a server-provided
    /// colour map rather than packed red, green, and blue components.
    pub fn indexed8() -> PixelFormat {
        Self {
            bits_per_pixel: 8,
            depth: 8,
            true_color_flag: 0,
            red_max: 0,
            green_max: 0,
            blue_max: 0,
            red_shift: 0,
            green_shift: 0,
            blue_shift: 0,
            ..Default::default()
        }
    }

    pub(crate) async fn read<S>(reader: &mut S) -> Result<Self, VncError>
    where
        S: AsyncRead + Unpin,
    {
        let mut pixel_buffer = [0_u8; 16];
        reader.read_exact(&mut pixel_buffer).await?;
        pixel_buffer.try_into()
    }
}

/// Server-provided mapping from 8-bit pixel indices to RGB colours.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColorMap {
    entries: [Option<[u8; 3]>; 256],
}

impl Default for ColorMap {
    fn default() -> Self {
        Self {
            entries: [None; 256],
        }
    }
}

impl ColorMap {
    pub fn clear(&mut self) {
        self.entries = [None; 256];
    }

    pub fn set_entries(&mut self, first: u16, entries: &[[u8; 3]]) -> Result<(), VncError> {
        let start = usize::from(first);
        let end = start.checked_add(entries.len()).ok_or(VncError::InvalidImageData)?;
        if end > self.entries.len() {
            return Err(VncError::InvalidImageData);
        }
        for (slot, color) in self.entries[start..end].iter_mut().zip(entries) {
            *slot = Some(*color);
        }
        Ok(())
    }

    pub fn get(&self, index: u8) -> Option<[u8; 3]> {
        self.entries[usize::from(index)]
    }

    pub fn is_empty(&self) -> bool {
        self.entries.iter().all(Option::is_none)
    }

    pub fn is_complete(&self) -> bool {
        self.entries.iter().all(Option::is_some)
    }

    pub fn is_grayscale(&self) -> bool {
        self.is_complete() && self.entries.iter().all(|entry| {
            entry.is_some_and(|[red, green, blue]| red == green && green == blue)
        })
    }

    pub fn has_non_grayscale_entries(&self) -> bool {
        self.entries.iter().flatten().any(|[red, green, blue]| {
            red != green || green != blue
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{ColorMap, PixelFormat, VncEncoding};

    #[test]
    fn realvnc_jpeg_encoding_round_trips_on_the_wire() {
        assert_eq!(VncEncoding::Jpeg as i32, 21);
        assert_eq!(VncEncoding::from_wire(21).unwrap(), VncEncoding::Jpeg);
    }

    #[test]
    fn fence_encoding_round_trips_on_the_wire() {
        assert_eq!(VncEncoding::Fence as i32, -312);
        assert!(matches!(
            VncEncoding::from_wire(u32::from(VncEncoding::Fence)),
            Ok(VncEncoding::Fence)
        ));
    }

    #[test]
    fn quality_levels_map_to_tight_pseudo_encodings() {
        for level in 0..=9 {
            let encoding = VncEncoding::quality_level(level).unwrap();
            assert_eq!(u32::from(encoding) as i32, -32 + level as i32);
            assert!(encoding.is_quality_level());
        }
        assert!(VncEncoding::quality_level(10).is_err());
    }

    #[test]
    fn changing_quality_replaces_the_previous_hint() {
        let encodings = [
            VncEncoding::Tight,
            VncEncoding::QualityLevel2,
            VncEncoding::Raw,
        ];
        let updated = VncEncoding::with_quality_level(&encodings, 9).unwrap();
        assert_eq!(updated.len(), encodings.len());
        assert_eq!(updated[0], VncEncoding::Tight);
        assert_eq!(updated[1], VncEncoding::Raw);
        assert_eq!(updated[2], VncEncoding::QualityLevel9);
        assert_eq!(
            updated
                .iter()
                .filter(|encoding| encoding.is_quality_level())
                .count(),
            1
        );
    }

    #[test]
    fn indexed8_serializes_as_an_eight_bit_colour_map_format() {
        let format = PixelFormat::indexed8();
        assert!(format.validate().is_ok());
        assert_eq!(
            Vec::<u8>::from(format),
            vec![8, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
        );
    }

    #[test]
    fn colour_map_tracks_partial_entries_and_grayscale_completeness() {
        let mut map = ColorMap::default();
        assert!(!map.is_complete());
        assert!(!map.is_grayscale());
        map.set_entries(0, &[[0, 0, 0], [128, 128, 128], [255, 255, 255]])
            .unwrap();
        assert_eq!(map.get(1), Some([128, 128, 128]));
        assert_eq!(map.get(3), None);
        assert!(!map.is_complete());
        assert!(map.set_entries(255, &[[1, 2, 3], [4, 5, 6]]).is_err());

        let mut entries = vec![[7, 7, 7]; 256];
        entries[42] = [7, 8, 7];
        map.set_entries(0, &entries).unwrap();
        assert!(map.is_complete());
        assert!(!map.is_grayscale());
        entries[42] = [7, 7, 7];
        map.set_entries(0, &entries).unwrap();
        assert!(map.is_grayscale());
        map.clear();
        assert_eq!(map.get(0), None);
    }

    #[test]
    fn x11vnc_nonzero_wire_flags_are_normalized() {
        let bytes = [32, 24, 0, 255, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0];
        let format = PixelFormat::try_from(bytes).unwrap();
        assert_eq!(format.true_color_flag, 1);
        assert_eq!(format.big_endian_flag, 0);
        assert_eq!(
            (format.red_shift, format.green_shift, format.blue_shift),
            (16, 8, 0)
        );
        let mut big_endian = bytes;
        big_endian[2] = 255;
        assert_eq!(
            PixelFormat::try_from(big_endian).unwrap().big_endian_flag,
            1
        );
        let mut invalid_shift = bytes;
        invalid_shift[10] = 32;
        assert!(PixelFormat::try_from(invalid_shift).is_err());
    }
}

#[cfg(test)]
mod validation_tests {
    use super::*;

    #[test]
    fn true_color_masks_fit_without_overlap() {
        let mut format = PixelFormat::rgba();
        for shift in [8, 32, 255] {
            format.red_shift = shift;
            assert!(format.validate().is_err());
        }
        format = PixelFormat::rgba();
        for max in [0, 254, u16::MAX] {
            format.red_max = max;
            assert!(format.validate().is_err());
        }
        format = PixelFormat::rgba();
        format.bits_per_pixel = 16;
        format.depth = 16;
        format.red_max = 31;
        format.green_max = 63;
        format.blue_max = 31;
        format.red_shift = 11;
        format.green_shift = 5;
        format.blue_shift = 0;
        assert!(format.validate().is_ok());
        format.bits_per_pixel = 8;
        format.depth = 8;
        format.red_max = 7;
        format.green_max = 7;
        format.blue_max = 3;
        format.red_shift = 5;
        format.green_shift = 2;
        assert!(format.validate().is_ok());
    }
}
