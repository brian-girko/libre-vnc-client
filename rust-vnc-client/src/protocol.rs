use vnc::{PixelFormat, VncEncoding};

pub(crate) const REFRESH_TICK_MS: u64 = 10;
pub(crate) const REFRESH_TICK_COUNT: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DisplayMode {
    ColorAuto,
    ColorVeryLow,
    ColorLow,
    ColorMedium,
    ColorHigh,
    ColorLossless,
    GrayscaleLossless,
}

impl DisplayMode {
    pub(crate) fn parse(value: &str) -> Result<Self, String> {
        match value {
            "color-auto" => Ok(Self::ColorAuto),
            "color-very-low" => Ok(Self::ColorVeryLow),
            "color-low" => Ok(Self::ColorLow),
            "color-medium" => Ok(Self::ColorMedium),
            "color-high" => Ok(Self::ColorHigh),
            "color-lossless" => Ok(Self::ColorLossless),
            "grayscale-lossless" => Ok(Self::GrayscaleLossless),
            _ => Err(format!("Invalid VNC display mode: {value}")),
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::ColorAuto => "color-auto",
            Self::ColorVeryLow => "color-very-low",
            Self::ColorLow => "color-low",
            Self::ColorMedium => "color-medium",
            Self::ColorHigh => "color-high",
            Self::ColorLossless => "color-lossless",
            Self::GrayscaleLossless => "grayscale-lossless",
        }
    }

    pub(crate) fn is_grayscale(self) -> bool {
        matches!(self, Self::GrayscaleLossless)
    }

    /// The Tight JPEG quality hint this mode negotiates, or `None` for the
    /// lossless modes. `ColorAuto` negotiates the same wire quality as
    /// `ColorMedium`; its live adaptation happens through `QualityLevel`
    /// updates without renegotiating the encoding list.
    pub(crate) fn quality(self) -> Option<u8> {
        match self {
            Self::ColorAuto | Self::ColorMedium => Some(6),
            Self::ColorVeryLow => Some(1),
            Self::ColorLow => Some(2),
            Self::ColorHigh => Some(9),
            Self::ColorLossless | Self::GrayscaleLossless => None,
        }
    }
}

pub(crate) struct DisplayConfig {
    pub(crate) pixel_format: PixelFormat,
    pub(crate) encodings: Vec<VncEncoding>,
}

pub(crate) fn display_config(mode: DisplayMode) -> Result<DisplayConfig, String> {
    let quality_encoding = mode
        .quality()
        .map(|quality| {
            VncEncoding::quality_level(quality)
                .map_err(|error| format!("Invalid VNC quality level: {error}"))
        })
        .transpose()?;
    // Every display mode negotiates the same true-colour pixel format.
    // Grayscale is applied as a client-side rendering filter, so no indexed
    // format or server colour map is ever requested; a server without real
    // colour-map support cannot break grayscale switching.
    let mut encodings = Vec::with_capacity(10);
    encodings.push(VncEncoding::Tight);
    if quality_encoding.is_some() {
        encodings.push(VncEncoding::Jpeg);
    }
    encodings.push(VncEncoding::Zrle);
    encodings.extend([
        VncEncoding::CopyRect,
        VncEncoding::Raw,
        VncEncoding::DesktopSizePseudo,
        VncEncoding::ExtendedDesktopSizePseudo,
        VncEncoding::CursorPseudo,
        VncEncoding::ExtendedClipboard,
        VncEncoding::Fence,
    ]);
    if let Some(quality) = quality_encoding {
        encodings.push(quality);
    }
    Ok(DisplayConfig {
        pixel_format: PixelFormat::rgba(),
        encodings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_display_mode_negotiates_the_extended_clipboard() {
        for mode in [
            DisplayMode::ColorAuto,
            DisplayMode::ColorVeryLow,
            DisplayMode::ColorLow,
            DisplayMode::ColorMedium,
            DisplayMode::ColorHigh,
            DisplayMode::ColorLossless,
            DisplayMode::GrayscaleLossless,
        ] {
            let config = display_config(mode).unwrap();
            assert!(config
                .encodings
                .contains(&VncEncoding::ExtendedClipboard));
            assert_eq!(u32::from(VncEncoding::ExtendedClipboard), 0xc0a1e5ce);
        }
    }

    #[test]
    fn display_modes_parse_and_serialize() {
        for mode in [
            DisplayMode::ColorAuto,
            DisplayMode::ColorVeryLow,
            DisplayMode::ColorLow,
            DisplayMode::ColorMedium,
            DisplayMode::ColorHigh,
            DisplayMode::ColorLossless,
            DisplayMode::GrayscaleLossless,
        ] {
            assert_eq!(DisplayMode::parse(mode.as_str()).unwrap(), mode);
        }
        assert!(DisplayMode::parse("invalid").is_err());
    }

    #[test]
    fn color_quality_modes_use_rgba_tight_and_the_requested_quality() {
        for (mode, quality) in [
            (DisplayMode::ColorAuto, VncEncoding::QualityLevel6),
            (DisplayMode::ColorVeryLow, VncEncoding::QualityLevel1),
            (DisplayMode::ColorLow, VncEncoding::QualityLevel2),
            (DisplayMode::ColorMedium, VncEncoding::QualityLevel6),
            (DisplayMode::ColorHigh, VncEncoding::QualityLevel9),
        ] {
            let config = display_config(mode).unwrap();
            assert_eq!(
                Vec::<u8>::from(config.pixel_format),
                Vec::<u8>::from(PixelFormat::rgba())
            );
            assert_eq!(config.encodings[0], VncEncoding::Tight);
            assert_eq!(config.encodings[1], VncEncoding::Jpeg);
            assert_eq!(config.encodings[2], VncEncoding::Zrle);
            assert_eq!(config.encodings.last(), Some(&quality));
        }
    }

    #[test]
    fn color_lossless_uses_rgba_tight_without_a_quality_hint() {
        let config = display_config(DisplayMode::ColorLossless).unwrap();
        assert_eq!(config.encodings[0], VncEncoding::Tight);
        assert_eq!(config.encodings[1], VncEncoding::Zrle);
        assert!(!config.encodings.contains(&VncEncoding::Jpeg));
        assert!(!(0..=9).any(|level| {
            config
                .encodings
                .contains(&VncEncoding::quality_level(level).unwrap())
        }));
    }

    #[test]
    fn grayscale_negotiates_the_same_lossless_config_as_color_lossless() {
        let config = display_config(DisplayMode::GrayscaleLossless).unwrap();
        assert_eq!(
            Vec::<u8>::from(config.pixel_format),
            Vec::<u8>::from(PixelFormat::rgba())
        );
        assert_eq!(config.encodings[0], VncEncoding::Tight);
        assert_eq!(config.encodings[1], VncEncoding::Zrle);
        assert!(!config.encodings.contains(&VncEncoding::Jpeg));
        assert!(!(0..=9).any(|level| {
            config
                .encodings
                .contains(&VncEncoding::quality_level(level).unwrap())
        }));
        // Grayscale only differs from Color — Lossless in client-side
        // rendering, so both modes negotiate an identical wire config.
        let lossless = display_config(DisplayMode::ColorLossless).unwrap();
        assert_eq!(config.encodings, lossless.encodings);
    }

    #[tokio::test]
    async fn grayscale_sends_rgba_and_the_lossless_encodings_on_the_wire() {
        use tokio::io::{duplex, AsyncReadExt, AsyncWriteExt};
        use vnc::{VncConnector, VncError};

        let (client_stream, mut server_stream) = duplex(4096);
        let config = display_config(DisplayMode::GrayscaleLossless).unwrap();
        let expected_pixel_format = Vec::<u8>::from(config.pixel_format);
        let expected_encodings: Vec<i32> = config
            .encodings
            .iter()
            .copied()
            .map(|encoding| u32::from(encoding) as i32)
            .collect();
        let mut connector = VncConnector::new(client_stream)
            .set_auth_method(async { Err(VncError::NoPassword) })
            .allow_shared(true)
            .set_pixel_format(config.pixel_format);
        for encoding in config.encodings {
            connector = connector.add_encoding(encoding);
        }

        let server = tokio::spawn(async move {
            server_stream.write_all(b"RFB 003.008\n").await?;
            let mut version = [0; 12];
            server_stream.read_exact(&mut version).await?;
            assert_eq!(&version, b"RFB 003.008\n");

            server_stream.write_all(&[1, 1]).await?;
            assert_eq!(server_stream.read_u8().await?, 1);
            server_stream.write_u32(0).await?;
            assert_eq!(server_stream.read_u8().await?, 1);

            server_stream.write_u16(2).await?;
            server_stream.write_u16(2).await?;
            server_stream
                .write_all(&Vec::<u8>::from(PixelFormat::rgba()))
                .await?;
            server_stream.write_u32(4).await?;
            server_stream.write_all(b"test").await?;

            let mut pixel_format_message = [0; 20];
            server_stream.read_exact(&mut pixel_format_message).await?;
            assert_eq!(&pixel_format_message[..4], &[0, 0, 0, 0]);

            let mut encoding_header = [0; 4];
            server_stream.read_exact(&mut encoding_header).await?;
            assert_eq!(&encoding_header[..2], &[2, 0]);
            let encoding_count = u16::from_be_bytes([encoding_header[2], encoding_header[3]]);
            let mut encodings = Vec::with_capacity(encoding_count as usize);
            for _ in 0..encoding_count {
                encodings.push(server_stream.read_i32().await?);
            }
            Ok::<(Vec<u8>, Vec<i32>), std::io::Error>((
                pixel_format_message[4..].to_vec(),
                encodings,
            ))
        });

        let state = connector.build().unwrap().try_start().await.unwrap();
        let _client = state.finish().unwrap();
        let (pixel_format, encodings) = server.await.unwrap().unwrap();
        assert_eq!(pixel_format, expected_pixel_format);
        assert_eq!(encodings, expected_encodings);
    }
}
