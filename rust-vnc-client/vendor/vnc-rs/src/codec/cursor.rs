use crate::{ColorMap, PixelFormat, Rect, VncError, VncEvent};
use std::future::Future;
use tokio::io::{AsyncRead, AsyncReadExt};

use super::initialized_vec;

fn read_pixel(pixels: &[u8], offset: usize, format: &PixelFormat) -> u32 {
    match format.bits_per_pixel {
        8 => u32::from(pixels[offset]),
        16 => {
            let bytes = [pixels[offset], pixels[offset + 1]];
            if format.big_endian_flag == 0 {
                u32::from(u16::from_le_bytes(bytes))
            } else {
                u32::from(u16::from_be_bytes(bytes))
            }
        }
        32 => {
            let bytes = [
                pixels[offset],
                pixels[offset + 1],
                pixels[offset + 2],
                pixels[offset + 3],
            ];
            if format.big_endian_flag == 0 {
                u32::from_le_bytes(bytes)
            } else {
                u32::from_be_bytes(bytes)
            }
        }
        _ => unreachable!("PixelFormat validation restricts the pixel width"),
    }
}

fn scale_component(value: u32, max: u16) -> u8 {
    let max = u32::from(max);
    ((value * 255 + max / 2) / max).min(255) as u8
}

pub struct Decoder {}

impl Decoder {
    pub fn new() -> Self {
        Self {}
    }

    pub async fn decode<S, F, Fut>(
        &mut self,
        format: &PixelFormat,
        color_map: &ColorMap,
        rect: &Rect,
        input: &mut S,
        output_func: &F,
    ) -> Result<(), VncError>
    where
        S: AsyncRead + Unpin,
        F: Fn(VncEvent) -> Fut,
        Fut: Future<Output = Result<(), VncError>>,
    {
        format.validate()?;
        if rect.width != 0 && rect.height != 0 {
            crate::limits::dimensions(rect.width, rect.height)?;
        }
        if rect.width == 0 || rect.height == 0 {
            return output_func(VncEvent::SetCursor(*rect, Vec::new())).await;
        }
        let _hotx = rect.x;
        let _hoty = rect.y;
        let w = rect.width as usize;
        let h = rect.height as usize;
        let bytes_per_pixel = format.bits_per_pixel as usize / 8;

        let pixels_length = w * h * bytes_per_pixel;
        let row_mask_length = w.div_ceil(8);
        let mask_length = row_mask_length * h;

        let mut pixels = initialized_vec(pixels_length);
        input.read_exact(&mut pixels).await?;
        let mut mask = initialized_vec(mask_length);
        input.read_exact(&mut mask).await?;
        let mut image = initialized_vec(w * h * 4);

        for y in 0..h {
            for x in 0..w {
                let source_offset = (y * w + x) * bytes_per_pixel;
                let pixel = read_pixel(&pixels, source_offset, format);
                let [red, green, blue] = if format.true_color_flag == 0 {
                    let color = color_map.get(pixel as u8).ok_or(VncError::MissingColorMapEntry(
                        pixel as u8,
                    ))?;
                    if color[0] != color[1] || color[1] != color[2] {
                        return Err(VncError::NonGrayscaleColorMap);
                    }
                    color
                } else {
                    [
                        scale_component(
                            (pixel >> format.red_shift) & u32::from(format.red_max),
                            format.red_max,
                        ),
                        scale_component(
                            (pixel >> format.green_shift) & u32::from(format.green_max),
                            format.green_max,
                        ),
                        scale_component(
                            (pixel >> format.blue_shift) & u32::from(format.blue_max),
                            format.blue_max,
                        ),
                    ]
                };
                let mask_idx = y * row_mask_length + (x / 8);
                let alpha = if (mask[mask_idx] << (x % 8)) & 0x80 > 0 {
                    255
                } else {
                    0
                };
                let target_offset = (y * w + x) * 4;
                image[target_offset..target_offset + 4].copy_from_slice(&[red, green, blue, alpha]);
            }
        }

        output_func(VncEvent::SetCursor(*rect, image)).await?;

        Ok(())
    }
}
