use super::dds::texture_data_size;
use super::resampling::TextureResizer;
use super::{Result, Texture, TextureError, mip_count};
use crate::format::processable_format;
use ::dds::header::ResourceDimension;

impl Texture {
    /// Resizes the base mip level to the requested dimensions.
    ///
    /// # Errors
    /// Returns an error if dimensions are zero, texture data is invalid, or the resized data cannot be allocated.
    pub fn resize(&mut self, width: u32, height: u32) -> Result<()> {
        if width == 0 || height == 0 || self.depth == 0 {
            return Err(TextureError::BadInput);
        }
        let mut resizer = TextureResizer::for_texture(self)?;
        let target_layer_size = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(resizer.pixel_size()))
            .ok_or(TextureError::BadInput)?;
        let target_volume_size = target_layer_size
            .checked_mul(self.depth as usize)
            .ok_or(TextureError::BadInput)?;
        let output_size = target_volume_size
            .checked_mul(self.layers as usize)
            .ok_or(TextureError::BadInput)?;
        let mut data = Vec::new();
        data.try_reserve_exact(output_size)
            .map_err(|_| TextureError::MemoryAllocation)?;
        data.resize(output_size, 0);
        let source_plane_size = self.mip_data(0, 0)?.len() / self.depth as usize;
        for (layer, target_volume) in data.chunks_exact_mut(target_volume_size).enumerate() {
            let layer = u32::try_from(layer).map_err(|_| TextureError::BadInput)?;
            let source = self.mip_data(layer, 0)?;
            for (source_plane, target_plane) in source
                .chunks_exact(source_plane_size)
                .zip(target_volume.chunks_exact_mut(target_layer_size))
            {
                resizer.resize_into(
                    self.width,
                    self.height,
                    width,
                    height,
                    source_plane,
                    target_plane,
                )?;
            }
        }
        self.srgb_dxgi_format = None;
        self.width = width;
        self.height = height;
        self.mip_levels = 1;
        self.data = data;
        if height != 1 && self.resource_dimension == ResourceDimension::Texture1D {
            self.resource_dimension = ResourceDimension::Texture2D;
        }
        Ok(())
    }

    /// Generates a complete mip chain for the texture's base level.
    ///
    /// # Errors
    /// Returns an error if the texture format is unsupported or its mip data cannot be allocated or resized.
    pub fn generate_mipmaps(&mut self) -> Result<()> {
        if self.depth != 1 {
            return Err(TextureError::BadInput);
        }
        let mut resizer = TextureResizer::for_texture(self)?;
        let mip_levels = mip_count(self.width.max(self.height));
        let dds_format = processable_format(self.format).ok_or(TextureError::BadInput)?;
        let mut mip_sizes = Vec::with_capacity(mip_levels as usize);
        let mut layer_size = 0usize;
        let mut width = self.width;
        let mut height = self.height;
        for _ in 0..mip_levels {
            let size = texture_data_size(dds_format, width, height, 1, 1, 1)
                .ok_or(TextureError::BadInput)?;
            layer_size = layer_size.checked_add(size).ok_or(TextureError::BadInput)?;
            mip_sizes.push(size);
            width = (width / 2).max(1);
            height = (height / 2).max(1);
        }
        let output_len = layer_size
            .checked_mul(self.layers as usize)
            .ok_or(TextureError::BadInput)?;
        let mut data = Vec::new();
        data.try_reserve_exact(output_len)
            .map_err(|_| TextureError::MemoryAllocation)?;
        for layer in 0..self.layers {
            let mut width = self.width;
            let mut height = self.height;
            let mut source_offset = data.len();
            let base_mip = self.mip_data(layer, 0)?;
            if base_mip.len() != mip_sizes[0] {
                return Err(TextureError::BadInput);
            }
            data.extend_from_slice(base_mip);
            let mut source_size = mip_sizes[0];

            for target_size in mip_sizes.iter().copied().skip(1) {
                let next_width = (width / 2).max(1);
                let next_height = (height / 2).max(1);
                let target_offset = data.len();
                let target_end = target_offset
                    .checked_add(target_size)
                    .ok_or(TextureError::BadInput)?;
                data.resize(target_end, 0);

                let source_end = source_offset
                    .checked_add(source_size)
                    .ok_or(TextureError::BadInput)?;
                let (source_buffer, target_buffer) = data.split_at_mut(target_offset);
                let source = source_buffer
                    .get(source_offset..source_end)
                    .ok_or(TextureError::BadInput)?;
                let target = target_buffer
                    .get_mut(..target_size)
                    .ok_or(TextureError::BadInput)?;
                resizer.resize_into(width, height, next_width, next_height, source, target)?;

                source_offset = target_offset;
                source_size = target_size;
                width = next_width;
                height = next_height;
            }
        }
        if data.len() != output_len {
            return Err(TextureError::BadInput);
        }
        self.srgb_dxgi_format = None;
        self.mip_levels = mip_levels;
        self.data = data;
        Ok(())
    }
}
