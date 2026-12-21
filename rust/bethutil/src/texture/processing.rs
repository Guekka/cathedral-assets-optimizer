use crate::format::{Format, FormatExt, processable_format};
use ::dds::header::AlphaMode;

use super::{Result, Texture, TextureError};

impl Texture {
    pub(super) fn set_format(&mut self, format: Format) {
        self.srgb_dxgi_format = None;
        self.format = format;
    }
    /// Returns whether every alpha value in the texture is fully opaque.
    ///
    /// # Errors
    /// Returns an error if the format is unsupported or the texture data cannot be decoded.
    pub fn alpha_all_opaque(&self) -> Result<bool> {
        let format = processable_format(self.format).ok_or(TextureError::BadInput)?;
        if !format.has_alpha() {
            return Ok(true);
        }
        if format == Format::A8_UNORM {
            return Ok(self.data.iter().all(|alpha| *alpha == 255));
        }
        Ok(self
            .rgba8_surface()?
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel[3] == 255))
    }

    pub(crate) fn alpha_all_opaque_at_mip(&self, mip: u32) -> Result<bool> {
        let format = processable_format(self.format).ok_or(TextureError::BadInput)?;
        if mip >= self.mip_levels {
            return Err(TextureError::BadInput);
        }
        if !format.has_alpha() {
            return Ok(true);
        }
        if format == Format::A8_UNORM {
            for layer in 0..self.layers {
                if !self.mip_data(layer, mip)?.iter().all(|alpha| *alpha == 255) {
                    return Ok(false);
                }
            }
            return Ok(true);
        }
        for layer in 0..self.layers {
            if !self
                .mip_rgba8(layer, mip)?
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 255)
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Decompresses every mip level of this texture.
    ///
    /// # Errors
    /// Returns an error if the format is unsupported or the texture data cannot be decoded.
    pub fn decompress(&mut self) -> Result<()> {
        let mip_levels = self.mip_levels;
        self.decompress_top_mips(mip_levels)
    }

    pub(super) fn decompress_top_mips(&mut self, mip_levels: u32) -> Result<()> {
        let format = processable_format(self.format).ok_or(TextureError::BadInput)?;
        if !format.is_compressed() {
            return Err(TextureError::BadInput);
        }
        if mip_levels == 0 || mip_levels > self.mip_levels {
            return Err(TextureError::BadInput);
        }
        if format.is_bc6() {
            self.data = self.rgba32f_surface_mips(mip_levels)?;
            self.set_format(Format::R32G32B32A32_FLOAT);
            self.mip_levels = mip_levels;
            return Ok(());
        }
        let surface = self.rgba8_surface_mips(mip_levels)?;
        match format {
            Format::BC4_UNORM => {
                self.data = surface.as_chunks::<4>().0.iter().map(|p| p[0]).collect();
                self.set_format(Format::R8_UNORM);
            }
            Format::BC5_UNORM => {
                self.data = surface
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .flat_map(|p| [p[0], p[1]])
                    .collect();
                self.set_format(Format::R8G8_UNORM);
            }
            _ => {
                self.data = surface;
                self.set_format(Format::R8G8B8A8_UNORM);
            }
        }
        self.mip_levels = mip_levels;
        Ok(())
    }

    /// Replaces the texture's alpha channel with transparent values.
    ///
    /// # Errors
    /// Returns an error if the format has no alpha channel or the texture data cannot be decoded.
    pub fn make_transparent_alpha(&mut self) -> Result<()> {
        let format = processable_format(self.format).ok_or(TextureError::BadInput)?;
        if !format.has_alpha() {
            return Err(TextureError::BadInput);
        }
        if format == Format::A8_UNORM {
            self.data.fill(0);
            self.set_format(Format::A8_UNORM);
        } else {
            let mut surface = self.rgba8_surface()?;
            for pixel in surface.as_chunks_mut::<4>().0 {
                pixel[3] = 0;
            }
            self.data = surface;
            self.set_format(Format::R8G8B8A8_UNORM);
        }
        if matches!(
            AlphaMode::try_from(self.alpha_mode),
            Ok(AlphaMode::Opaque | AlphaMode::Premultiplied | AlphaMode::Custom)
        ) {
            self.alpha_mode = u32::from(AlphaMode::Straight);
        }
        Ok(())
    }

    /// Converts the texture to `target`.
    ///
    /// # Errors
    /// Returns an error if either format is unsupported or the texture data cannot be converted.
    pub fn convert(&mut self, target: Format) -> Result<()> {
        let current = processable_format(self.format).ok_or(TextureError::BadInput)?;
        let target = processable_format(target).ok_or(TextureError::BadInput)?;
        if current == target {
            return Ok(());
        }
        if target.is_compressed() {
            self.data = super::texture_compressor_backend::encode_texture(self, target)?;
            self.set_format(target);
            return Ok(());
        }

        let rgba = self.rgba8_surface()?;
        self.data = encode_uncompressed(target, rgba)?;
        self.set_format(target);
        Ok(())
    }
}

fn encode_uncompressed(target: Format, rgba: Vec<u8>) -> Result<Vec<u8>> {
    match target {
        Format::R8_UNORM => {
            let mut output = Vec::with_capacity(rgba.len() / 4);
            let pixels = rgba.as_chunks::<4>().0.iter();
            output.extend(pixels.map(|pixel| pixel[0]));
            Ok(output)
        }
        Format::R8G8_UNORM => {
            let mut output = Vec::with_capacity(rgba.len() / 2);
            let pixels = rgba.as_chunks::<4>().0.iter();
            for pixel in pixels {
                output.extend_from_slice(&pixel[..2]);
            }
            Ok(output)
        }
        Format::R8G8B8A8_UNORM => Ok(rgba),
        Format::B8G8R8A8_UNORM => {
            let mut rgba = rgba;
            for pixel in rgba.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
            Ok(rgba)
        }
        _ => Err(TextureError::BadInput),
    }
}
