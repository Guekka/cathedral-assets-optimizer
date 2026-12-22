use std::borrow::Cow;

use super::format::Format;
use super::{Result, Texture, TextureError, mip_dimension};
use texture_compressor::{AlphaPolicy, Effort, Format as BlockFormat, ImageView, Settings};

pub(crate) fn encode_texture(source: &Texture, target: Format) -> Result<Vec<u8>> {
    let data = match target {
        Format::BC1_UNORM => {
            encode_rgba8_texture(source, BlockFormat::Bc1, Effort::Balanced, true)?
        }
        Format::BC3_UNORM => {
            encode_rgba8_texture(source, BlockFormat::Bc3, Effort::Balanced, false)?
        }
        Format::BC4_UNORM => {
            encode_rgba8_texture(source, BlockFormat::Bc4, Effort::Quality, false)?
        }
        Format::BC5_UNORM => {
            encode_rgba8_texture(source, BlockFormat::Bc5, Effort::Quality, false)?
        }
        Format::BC7_UNORM => encode_rgba8_texture(source, BlockFormat::Bc7, Effort::Fast, false)?,
        _ => return Err(TextureError::BadInput),
    };
    Ok(data)
}

fn rgba8_mip(source: &Texture, layer: u32, mip: u32) -> Result<Cow<'_, [u8]>> {
    if source.format == Format::R8G8B8A8_UNORM {
        Ok(Cow::Borrowed(source.mip_data(layer, mip)?))
    } else {
        Ok(Cow::Owned(source.mip_rgba8(layer, mip)?))
    }
}

fn encode_rgba8_texture(
    source: &Texture,
    format: BlockFormat,
    effort: Effort,
    bc1_punch_through: bool,
) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    for layer in 0..source.layers {
        for mip in 0..source.mip_levels {
            let width = mip_dimension(source.width, mip);
            let height = mip_dimension(source.height, mip);
            let depth = mip_dimension(source.depth, mip);
            let rgba = rgba8_mip(source, layer, mip)?;
            let plane_len = plane_len(width, height, 4)?;
            let encoded_len = texture_compressor::encoded_len(format, width, height)
                .map_err(|_| TextureError::BadInput)?;

            for z in 0..depth as usize {
                let start = z.checked_mul(plane_len).ok_or(TextureError::BadInput)?;
                let end = start.checked_add(plane_len).ok_or(TextureError::BadInput)?;
                let pixels = rgba.get(start..end).ok_or(TextureError::BadInput)?;
                let output_start = output.len();
                output
                    .try_reserve(encoded_len)
                    .map_err(|_| TextureError::BadInput)?;
                output.resize(
                    output_start
                        .checked_add(encoded_len)
                        .ok_or(TextureError::BadInput)?,
                    0,
                );
                encode_rgba8_plane(
                    pixels,
                    width,
                    height,
                    format,
                    effort,
                    bc1_punch_through,
                    &mut output[output_start..],
                )?;
            }
        }
    }
    Ok(output)
}

fn encode_rgba8_plane(
    rgba: &[u8],
    width: u32,
    height: u32,
    format: BlockFormat,
    effort: Effort,
    bc1_punch_through: bool,
    output: &mut [u8],
) -> Result<()> {
    let stride = (width as usize)
        .checked_mul(4)
        .ok_or(TextureError::BadInput)?;
    let image =
        ImageView::rgba8(rgba, width, height, stride).map_err(|_| TextureError::BadInput)?;
    let has_transparency =
        bc1_punch_through && rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] < 255);
    // Preserve the existing BC1 search quality for punch-through alpha.
    let effort = if has_transparency {
        Effort::Quality
    } else {
        effort
    };
    let mut settings = Settings::new(format, effort);
    if has_transparency {
        settings = settings.with_alpha(AlphaPolicy::PunchThrough { threshold: 128 });
    }
    texture_compressor::encode_into_parallel(image, &settings, output)
        .map_err(|_| TextureError::BadInput)
}

fn plane_len(width: u32, height: u32, channels: usize) -> Result<usize> {
    (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(channels))
        .ok_or(TextureError::BadInput)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgba_texture(alpha: impl Fn(u32, u32) -> u8) -> Texture {
        let mut texture =
            Texture::create(crate::TextureInfo::new(16, 16, Format::R8G8B8A8_UNORM)).unwrap();
        for y in 0..texture.height {
            for x in 0..texture.width {
                let offset = ((y * texture.width + x) * 4) as usize;
                texture.data[offset..offset + 4].copy_from_slice(&[
                    u8::try_from(x * 17).expect("test x coordinate is below 16"),
                    u8::try_from(y * 17).expect("test y coordinate is below 16"),
                    u8::try_from((x + y) * 8).expect("test coordinates are below 16"),
                    alpha(x, y),
                ]);
            }
        }
        texture
    }

    #[test]
    fn bc1_cutouts_keep_their_one_bit_alpha() {
        let mut texture = rgba_texture(|x, y| if (x + y) % 2 == 0 { 0 } else { 255 });
        texture.convert(Format::BC1_UNORM).unwrap();
        let decoded = texture.mip_rgba8(0, 0).unwrap();

        for (index, pixel) in decoded.as_chunks::<4>().0.iter().enumerate() {
            let index = u32::try_from(index).expect("test texture has 256 pixels");
            let x = index % texture.width;
            let y = index / texture.width;
            assert_eq!(pixel[3], if (x + y).is_multiple_of(2) { 0 } else { 255 });
        }
    }

    #[test]
    fn bc3_conversion_preserves_varying_alpha_in_the_encoded_surface() {
        let mut texture = rgba_texture(|x, y| ((x * 11 + y * 7) & 255) as u8);
        let source = texture.data.clone();
        texture.convert(Format::BC3_UNORM).unwrap();
        let decoded = texture.mip_rgba8(0, 0).unwrap();
        let alpha_error = source
            .as_chunks::<4>()
            .0
            .iter()
            .zip(decoded.as_chunks::<4>().0.iter())
            .map(|(source, output)| {
                let delta = i32::from(source[3]) - i32::from(output[3]);
                delta * delta
            })
            .sum::<i32>();

        assert!(alpha_error < (16 * 16 * 255 * 255) / 8);
    }
}
