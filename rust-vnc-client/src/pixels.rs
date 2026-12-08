/// Rec. 601 luma of one RGBA pixel, written back into every colour channel.
///
/// The coefficients sum to 256, so the result covers the full 0–255 range
/// with plain integer math.
fn luma(pixel: &[u8]) -> u8 {
    ((u32::from(pixel[0]) * 77 + u32::from(pixel[1]) * 150 + u32::from(pixel[2]) * 29) >> 8) as u8
}

/// Converts true-colour RGBA framebuffer data to grayscale RGBA by replacing
/// each pixel's colour channels with its luma. Grayscale is a client-side
/// rendering filter: the VNC session always negotiates true colour, so no
/// server colour map is involved.
pub(crate) fn rgba_to_grayscale_rgba(input: &[u8]) -> Vec<u8> {
    let (pixels, rest) = input.as_chunks::<4>();
    debug_assert!(rest.is_empty(), "RGBA input must be a multiple of 4 bytes");
    let mut output = Vec::with_capacity(pixels.len() * 4);
    for pixel in pixels {
        let gray = luma(pixel);
        output.extend_from_slice(&[gray, gray, gray, pixel[3]]);
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grayscale_pixels_pass_through_with_alpha_preserved() {
        let output = rgba_to_grayscale_rgba(&[
            0, 0, 0, 255, //
            128, 128, 128, 128, //
            255, 255, 255, 0, //
        ]);
        assert_eq!(
            output,
            vec![
                0, 0, 0, 255, //
                128, 128, 128, 128, //
                255, 255, 255, 0, //
            ]
        );
    }

    #[test]
    fn pure_colours_map_to_their_rec_601_luma() {
        let output = rgba_to_grayscale_rgba(&[
            255, 0, 0, 255, //
            0, 255, 0, 255, //
            0, 0, 255, 255, //
        ]);
        // 77 * 255 >> 8, 150 * 255 >> 8, and 29 * 255 >> 8.
        assert_eq!(
            output,
            vec![
                76, 76, 76, 255, //
                149, 149, 149, 255, //
                28, 28, 28, 255, //
            ]
        );
    }

    #[test]
    fn black_and_white_cover_the_full_range() {
        let output = rgba_to_grayscale_rgba(&[0, 0, 0, 255, 255, 255, 255, 255]);
        assert_eq!(output, vec![0, 0, 0, 255, 255, 255, 255, 255]);
    }

    #[test]
    fn mixed_colours_and_alpha_survive() {
        // 77 * 100 + 150 * 200 + 29 * 50 = 39150 >> 8 = 152.
        let output = rgba_to_grayscale_rgba(&[100, 200, 50, 64]);
        assert_eq!(output, vec![152, 152, 152, 64]);
    }
}
