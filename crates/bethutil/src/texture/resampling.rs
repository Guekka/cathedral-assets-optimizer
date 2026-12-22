use fast_image_resize::{
    FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer,
    images::{Image, ImageRef},
};
use num_traits::ToPrimitive;
use rayon::prelude::*;

use super::{Result, Texture, TextureError};
use crate::format::{Format, FormatExt};

#[derive(Clone, Copy)]
enum PixelEncoding {
    Unorm8 {
        pixel_type: PixelType,
        channels: usize,
    },
    Snorm8 {
        channels: usize,
    },
    Float(PixelType),
}

impl PixelEncoding {
    fn for_format(format: Format) -> Option<Self> {
        match format {
            Format::R8_UNORM => Some(Self::Unorm8 {
                pixel_type: PixelType::U8,
                channels: 1,
            }),
            Format::R8G8_UNORM => Some(Self::Unorm8 {
                pixel_type: PixelType::U8x2,
                channels: 2,
            }),
            Format::R8G8B8A8_UNORM | Format::B8G8R8A8_UNORM => Some(Self::Unorm8 {
                pixel_type: PixelType::U8x4,
                channels: 4,
            }),
            Format::R8_SNORM => Some(Self::Snorm8 { channels: 1 }),
            Format::R8G8_SNORM => Some(Self::Snorm8 { channels: 2 }),
            Format::R8G8B8A8_SNORM => Some(Self::Snorm8 { channels: 4 }),
            Format::R32_FLOAT => Some(Self::Float(PixelType::F32)),
            Format::R32G32_FLOAT => Some(Self::Float(PixelType::F32x2)),
            Format::R32G32B32_FLOAT => Some(Self::Float(PixelType::F32x3)),
            Format::R32G32B32A32_FLOAT => Some(Self::Float(PixelType::F32x4)),
            _ => None,
        }
    }

    fn pixel_size(self) -> usize {
        match self {
            Self::Unorm8 { pixel_type, .. } | Self::Float(pixel_type) => pixel_type.size(),
            Self::Snorm8 { channels } => channels,
        }
    }
}

pub(super) struct TextureResizer {
    encoding: PixelEncoding,
    resizer: Resizer,
}

impl TextureResizer {
    pub(super) fn for_texture(texture: &mut Texture) -> Result<Self> {
        if texture.format.is_compressed() {
            texture.decompress_top_mips(1)?;
        }
        if texture.format == Format::R16G16B16A16_FLOAT {
            texture.data = texture.rgba32f_surface_mips(texture.mip_levels)?;
            texture.set_format(Format::R32G32B32A32_FLOAT);
        }
        if PixelEncoding::for_format(texture.format).is_none() {
            texture.data = texture.rgba8_surface()?;
            texture.set_format(Format::R8G8B8A8_UNORM);
        }

        let encoding = PixelEncoding::for_format(texture.format).ok_or(TextureError::BadInput)?;
        Ok(Self {
            encoding,
            resizer: Resizer::new(),
        })
    }

    pub(super) fn pixel_size(&self) -> usize {
        self.encoding.pixel_size()
    }

    pub(super) fn resize_into(
        &mut self,
        source_width: u32,
        source_height: u32,
        target_width: u32,
        target_height: u32,
        source_data: &[u8],
        target_data: &mut [u8],
    ) -> Result<()> {
        let exact_2x_downsize = u64::from(source_width) == u64::from(target_width) * 2
            && u64::from(source_height) == u64::from(target_height) * 2;
        let pixel_type = match self.encoding {
            PixelEncoding::Snorm8 { .. } => {
                return self.resize_snorm_into(
                    source_width,
                    source_height,
                    target_width,
                    target_height,
                    source_data,
                    target_data,
                );
            }
            PixelEncoding::Unorm8 {
                pixel_type,
                channels,
            } => {
                // Fuse the two box-filter axes for exact 2x unorm downsizes.
                if exact_2x_downsize {
                    return resize_box_2x_into(
                        source_width,
                        source_height,
                        target_width,
                        target_height,
                        source_data,
                        target_data,
                        channels,
                    );
                }
                pixel_type
            }
            PixelEncoding::Float(pixel_type) => pixel_type,
        };

        let source = ImageRef::new(source_width, source_height, source_data, pixel_type)
            .map_err(|_| TextureError::BadInput)?;
        let mut target = Image::from_slice_u8(target_width, target_height, target_data, pixel_type)
            .map_err(|_| TextureError::BadInput)?;
        let options = ResizeOptions::new()
            .resize_alg(ResizeAlg::Convolution(FilterType::Box))
            .use_alpha(false);
        self.resizer
            .resize(&source, &mut target, &options)
            .map_err(|_| TextureError::BadInput)?;
        Ok(())
    }

    fn resize_snorm_into(
        &mut self,
        source_width: u32,
        source_height: u32,
        target_width: u32,
        target_height: u32,
        source_data: &[u8],
        target_data: &mut [u8],
    ) -> Result<()> {
        let PixelEncoding::Snorm8 { channels } = self.encoding else {
            return Err(TextureError::BadInput);
        };
        let pixel_type = match channels {
            1 => PixelType::F32,
            2 => PixelType::F32x2,
            4 => PixelType::F32x4,
            _ => return Err(TextureError::BadInput),
        };
        let float_source_len = source_data
            .len()
            .checked_mul(4)
            .ok_or(TextureError::BadInput)?;
        let float_target_len = target_data
            .len()
            .checked_mul(4)
            .ok_or(TextureError::BadInput)?;
        let mut float_source = Vec::new();
        float_source
            .try_reserve_exact(float_source_len)
            .map_err(|_| TextureError::MemoryAllocation)?;
        for &byte in source_data {
            let value = f32::from(i8::from_ne_bytes([byte]).max(-127)) / 127.0;
            float_source.extend_from_slice(&value.to_ne_bytes());
        }
        let mut float_target = Vec::new();
        float_target
            .try_reserve_exact(float_target_len)
            .map_err(|_| TextureError::MemoryAllocation)?;
        float_target.resize(float_target_len, 0);

        let source = ImageRef::new(source_width, source_height, &float_source, pixel_type)
            .map_err(|_| TextureError::BadInput)?;
        let mut target =
            Image::from_slice_u8(target_width, target_height, &mut float_target, pixel_type)
                .map_err(|_| TextureError::BadInput)?;
        let options = ResizeOptions::new()
            .resize_alg(ResizeAlg::Convolution(FilterType::Box))
            .use_alpha(false);
        self.resizer
            .resize(&source, &mut target, &options)
            .map_err(|_| TextureError::BadInput)?;

        for (target, bytes) in target_data
            .iter_mut()
            .zip(float_target.as_chunks::<4>().0.iter())
        {
            let value = f32::from_ne_bytes(*bytes);
            let value = (value.clamp(-1.0, 1.0) * 127.0)
                .round()
                .to_i8()
                .ok_or(TextureError::BadInput)?;
            *target = value.to_ne_bytes()[0];
        }
        Ok(())
    }
}

fn resize_box_2x_into(
    source_width: u32,
    source_height: u32,
    target_width: u32,
    target_height: u32,
    source_data: &[u8],
    target_data: &mut [u8],
    channels: usize,
) -> Result<()> {
    const ROWS_PER_TASK: usize = 8;
    const PARALLEL_MIN_TARGET_BYTES: usize = 64 * 1024;

    let source_stride = (source_width as usize)
        .checked_mul(channels)
        .ok_or(TextureError::BadInput)?;
    let target_stride = (target_width as usize)
        .checked_mul(channels)
        .ok_or(TextureError::BadInput)?;
    let source_len = source_stride
        .checked_mul(source_height as usize)
        .ok_or(TextureError::BadInput)?;
    let target_len = target_stride
        .checked_mul(target_height as usize)
        .ok_or(TextureError::BadInput)?;
    if source_data.len() != source_len || target_data.len() != target_len {
        return Err(TextureError::BadInput);
    }

    let chunk_size = target_stride.saturating_mul(ROWS_PER_TASK);
    let process_chunk = |(chunk_index, target_chunk): (usize, &mut [u8])| {
        let first_target_row = chunk_index * ROWS_PER_TASK;
        for (row_offset, target_row) in target_chunk.chunks_exact_mut(target_stride).enumerate() {
            let source_row = (first_target_row + row_offset) * 2;
            let top = source_row * source_stride;
            let bottom = top + source_stride;
            for x in 0..target_width as usize {
                let source_x = x * channels * 2;
                let target_x = x * channels;
                for channel in 0..channels {
                    let sum = u16::from(source_data[top + source_x + channel])
                        + u16::from(source_data[top + source_x + channels + channel])
                        + u16::from(source_data[bottom + source_x + channel])
                        + u16::from(source_data[bottom + source_x + channels + channel]);
                    target_row[target_x + channel] = u8::try_from((sum + 2) / 4)
                        .expect("the average of four bytes fits in a byte");
                }
            }
        }
    };

    if target_len < PARALLEL_MIN_TARGET_BYTES {
        target_data
            .chunks_mut(chunk_size)
            .enumerate()
            .for_each(&process_chunk);
    } else {
        target_data
            .par_chunks_mut(chunk_size)
            .enumerate()
            .for_each(process_chunk);
    }
    Ok(())
}
