use std::io::Cursor;

use ::dds::{ColorFormat, DecodeOptions, Format as DdsFormat, ImageViewMut, Size, decode};

use super::dds::{format_data_size, texture_data_size};
use super::{Result, Texture, TextureError, mip_count, mip_dimension};
use crate::format::processable_format;

impl Texture {
    pub(super) fn rgba8_surface(&self) -> Result<Vec<u8>> {
        self.rgba8_surface_mips(self.mip_levels)
    }

    pub(super) fn rgba8_surface_mips(&self, mip_levels: u32) -> Result<Vec<u8>> {
        if mip_levels == 0 || mip_levels > self.mip_levels {
            return Err(TextureError::BadInput);
        }
        decode_subresources(
            &self.data,
            processable_format(self.format).ok_or(TextureError::BadInput)?,
            SubresourceLayout {
                width: self.width,
                height: self.height,
                depth: self.depth,
                layers: self.layers,
                mip_levels: self.mip_levels,
            },
            mip_levels,
            ColorFormat::RGBA_U8,
        )
    }

    pub(super) fn rgba32f_surface_mips(&self, mip_levels: u32) -> Result<Vec<u8>> {
        if mip_levels == 0 || mip_levels > self.mip_levels {
            return Err(TextureError::BadInput);
        }
        let data = decode_subresources(
            &self.data,
            processable_format(self.format).ok_or(TextureError::BadInput)?,
            SubresourceLayout {
                width: self.width,
                height: self.height,
                depth: self.depth,
                layers: self.layers,
                mip_levels: self.mip_levels,
            },
            mip_levels,
            ColorFormat::RGBA_F32,
        )?;
        Ok(data)
    }

    /// Returns the encoded bytes for `mip` in `layer`.
    ///
    /// # Errors
    /// Returns an error if the layer, mip level, texture format, or backing data is invalid.
    pub fn mip_data(&self, layer: u32, mip: u32) -> Result<&[u8]> {
        if layer >= self.layers || mip >= self.mip_levels {
            return Err(TextureError::BadInput);
        }
        let dds_format = processable_format(self.format).ok_or(TextureError::BadInput)?;
        let mut layer_size = 0usize;
        let mut mip_offset = 0usize;
        let mut size = 0usize;
        for level in 0..self.mip_levels {
            let level_size = texture_data_size(
                dds_format,
                mip_dimension(self.width, level),
                mip_dimension(self.height, level),
                mip_dimension(self.depth, level),
                1,
                1,
            )
            .ok_or(TextureError::BadInput)?;
            layer_size = layer_size
                .checked_add(level_size)
                .ok_or(TextureError::BadInput)?;
            if level < mip {
                mip_offset = mip_offset
                    .checked_add(level_size)
                    .ok_or(TextureError::BadInput)?;
            } else if level == mip {
                size = level_size;
            }
        }
        let offset = (layer as usize)
            .checked_mul(layer_size)
            .and_then(|layer_offset| layer_offset.checked_add(mip_offset))
            .ok_or(TextureError::BadInput)?;
        self.data
            .get(offset..offset.checked_add(size).ok_or(TextureError::BadInput)?)
            .ok_or(TextureError::BadInput)
    }

    /// Decodes `mip` in `layer` to RGBA8 pixels.
    ///
    /// # Errors
    /// Returns an error if the layer, mip level, texture format, or backing data is invalid.
    pub fn mip_rgba8(&self, layer: u32, mip: u32) -> Result<Vec<u8>> {
        if layer >= self.layers || mip >= self.mip_levels {
            return Err(TextureError::BadInput);
        }
        let width = mip_dimension(self.width, mip);
        let height = mip_dimension(self.height, mip);
        decode_subresources(
            self.mip_data(layer, mip)?,
            processable_format(self.format).ok_or(TextureError::BadInput)?,
            SubresourceLayout {
                width,
                height,
                depth: mip_dimension(self.depth, mip),
                layers: 1,
                mip_levels: 1,
            },
            1,
            ColorFormat::RGBA_U8,
        )
    }
}

#[derive(Clone, Copy)]
pub(super) struct SubresourceLayout {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) depth: u32,
    pub(super) layers: u32,
    pub(super) mip_levels: u32,
}

pub(super) fn decode_subresources(
    data: &[u8],
    format: DdsFormat,
    layout: SubresourceLayout,
    output_mips: u32,
    output_format: ColorFormat,
) -> Result<Vec<u8>> {
    let SubresourceLayout {
        width,
        height,
        depth,
        layers,
        mip_levels: source_mips,
    } = layout;
    if width == 0
        || height == 0
        || depth == 0
        || layers == 0
        || output_mips == 0
        || output_mips > source_mips
        || source_mips > mip_count(width.max(height).max(depth))
    {
        return Err(TextureError::BadInput);
    }

    let output_size = (0..output_mips)
        .try_fold(0usize, |total, mip| {
            let size = Size::new(mip_dimension(width, mip), mip_dimension(height, mip));
            output_format
                .buffer_size(size)?
                .checked_mul(mip_dimension(depth, mip) as usize)
                .and_then(|mip_size| total.checked_add(mip_size))
        })
        .and_then(|size| size.checked_mul(layers as usize))
        .ok_or(TextureError::BadInput)?;

    let mut output = Vec::new();
    output
        .try_reserve_exact(output_size)
        .map_err(|_| TextureError::MemoryAllocation)?;
    output.resize(output_size, 0);

    let mut input_offset = 0usize;
    let mut output_offset = 0usize;
    for _layer in 0..layers {
        for mip in 0..source_mips {
            let mip_width = mip_dimension(width, mip);
            let mip_height = mip_dimension(height, mip);
            let mip_depth = mip_dimension(depth, mip);
            let image_size = Size::new(mip_width, mip_height);
            let plane_size =
                format_data_size(format, mip_width, mip_height, 1).ok_or(TextureError::BadInput)?;
            let level_size = plane_size
                .checked_mul(mip_depth as usize)
                .ok_or(TextureError::BadInput)?;
            let level_end = input_offset
                .checked_add(level_size)
                .ok_or(TextureError::BadInput)?;
            let level_data = data
                .get(input_offset..level_end)
                .ok_or(TextureError::BadInput)?;

            if mip < output_mips {
                let output_plane_size = output_format
                    .buffer_size(image_size)
                    .ok_or(TextureError::BadInput)?;
                for z in 0..mip_depth as usize {
                    let input_start = z.checked_mul(plane_size).ok_or(TextureError::BadInput)?;
                    let input_end = input_start
                        .checked_add(plane_size)
                        .ok_or(TextureError::BadInput)?;
                    let output_end = output_offset
                        .checked_add(output_plane_size)
                        .ok_or(TextureError::BadInput)?;
                    let target = output
                        .get_mut(output_offset..output_end)
                        .ok_or(TextureError::BadInput)?;
                    let image = ImageViewMut::new(target, image_size, output_format)
                        .ok_or(TextureError::BadInput)?;
                    decode(
                        &mut Cursor::new(
                            level_data
                                .get(input_start..input_end)
                                .ok_or(TextureError::BadInput)?,
                        ),
                        image,
                        format,
                        &DecodeOptions::default(),
                    )
                    .map_err(|_| TextureError::BadInput)?;
                    output_offset = output_end;
                }
            }
            input_offset = level_end;
        }
    }

    if output_format == ColorFormat::RGBA_F32 {
        native_f32_to_le_bytes(&mut output);
    }
    Ok(output)
}

#[cfg_attr(target_endian = "little", allow(unused_variables))]
fn native_f32_to_le_bytes(bytes: &mut [u8]) {
    #[cfg(target_endian = "big")]
    for value in bytes.chunks_exact_mut(4) {
        value.reverse();
    }
}
