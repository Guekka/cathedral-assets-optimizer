use std::io::{Cursor, Write};
use std::path::Path;

use crate::format::{Format, from_dxgi, processable_format, to_dxgi};
use ::dds::{
    ColorFormat, Format as DdsFormat, PixelInfo, Size,
    header::{
        AlphaMode, DdsFlags, Dx9Header, Dx9PixelFormat, Dx10Header, DxgiFormat, FourCC, Header,
        MaskPixelFormat, MiscFlags, ParseOptions, PixelFormatFlags, ResourceDimension, RgbBitCount,
    },
};

use super::surface::{SubresourceLayout, decode_subresources};
use super::{Result, Texture, TextureError, TextureInfo, mip_count, mip_dimension};

impl Texture {
    /// Loads a DDS or TGA texture from `path`.
    ///
    /// # Errors
    /// Returns an error if the file cannot be read or its texture data is invalid.
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let bytes = std::fs::read(path).map_err(|_| TextureError::ReadFailure)?;
        Self::from_bytes(&bytes)
    }

    /// Writes this texture as a DDS file.
    ///
    /// # Errors
    /// Returns an error if the DDS header is invalid or the file cannot be created or written.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<()> {
        let header = self.dds_header_bytes(0)?;
        let mut file = std::fs::File::create(path).map_err(|_| TextureError::WriteFailure)?;
        file.write_all(&header)
            .and_then(|()| file.write_all(&self.data))
            .map_err(|_| TextureError::WriteFailure)
    }

    /// Parses DDS data or decodes TGA data from memory.
    ///
    /// # Errors
    /// Returns an error if the data is malformed, unsupported, or cannot be decoded.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.starts_with(b"DDS ") {
            return Self::from_dds(bytes);
        }

        let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Tga)
            .map_err(|_| TextureError::ReadFailure)?
            .to_rgba8();
        Ok(Self {
            width: image.width(),
            height: image.height(),
            depth: 1,
            layers: 1,
            mip_levels: 1,
            format: Format::R8G8B8A8_UNORM,
            alpha_mode: 0,
            is_cubemap: false,
            data: image.into_raw(),
            resource_dimension: ResourceDimension::Texture2D,
            srgb_dxgi_format: None,
        })
    }

    fn from_dds(bytes: &[u8]) -> Result<Self> {
        let options = ParseOptions::new_permissive(Some(bytes.len() as u64));
        let header =
            Header::read(&mut Cursor::new(bytes), &options).map_err(|_| TextureError::BadInput)?;
        let data_offset = Header::MAGIC
            .len()
            .checked_add(header.byte_len())
            .ok_or(TextureError::BadInput)?;
        let data = bytes.get(data_offset..).ok_or(TextureError::BadInput)?;

        let width = header.width();
        let height = header.height();
        let depth = header.depth().filter(|depth| *depth > 0).unwrap_or(1);
        let is_cubemap = header.is_cube_map();
        let layers = array_layers(&header, is_cubemap);
        let mip_levels = header.mipmap_count().get();
        let alpha_mode = u32::from(header.alpha_mode());
        let resource_dimension = header.dx10().map_or_else(
            || {
                if header.is_volume() || depth > 1 {
                    ResourceDimension::Texture3D
                } else {
                    ResourceDimension::Texture2D
                }
            },
            |dx10| dx10.resource_dimension,
        );
        let (mut format, decode_format, legacy_bgr24) =
            format_from_header(&header).ok_or(TextureError::BadInput)?;
        let srgb_dxgi_format = header
            .dx10()
            .map(|dx10| dx10.dxgi_format)
            .filter(|format| format.is_srgb());
        let expected_data_size =
            texture_data_size(decode_format, width, height, depth, layers, mip_levels)
                .ok_or(TextureError::BadInput)?;
        if data.len() < expected_data_size {
            return Err(TextureError::BadInput);
        }

        let data = if legacy_bgr24 {
            // DirectXTex expands legacy 24-bit RGB DDS data when it loads it.
            // Normalize it here so it can use the regular RGBA processing path.
            let decoded = decode_subresources(
                data,
                decode_format,
                SubresourceLayout {
                    width,
                    height,
                    depth,
                    layers,
                    mip_levels,
                },
                mip_levels,
                ColorFormat::RGBA_U8,
            )
            .map_err(|_| TextureError::ReadFailure)?;
            format = Format::R8G8B8A8_UNORM;
            decoded
        } else {
            data.to_vec()
        };
        Ok(Self {
            width,
            height,
            depth,
            layers,
            mip_levels,
            format,
            alpha_mode,
            is_cubemap,
            data,
            resource_dimension,
            srgb_dxgi_format,
        })
    }

    /// Creates a zero-filled texture using `info`.
    ///
    /// # Errors
    /// Returns an error if the dimensions, mip levels, array size, or format are invalid.
    pub fn create(info: TextureInfo) -> Result<Self> {
        if info.width == 0 || info.height == 0 || info.depth == 0 || info.array_size == 0 {
            return Err(TextureError::BadInput);
        }
        let format = info.format;
        let dds_format = processable_format(format).ok_or(TextureError::BadInput)?;
        let layers = info
            .array_size
            .checked_mul(if info.is_cubemap != 0 { 6 } else { 1 })
            .ok_or(TextureError::BadInput)?;
        let mip_levels = info.mip_levels;
        let data_size = texture_data_size(
            dds_format,
            info.width,
            info.height,
            info.depth,
            layers,
            mip_levels,
        )
        .ok_or(TextureError::BadInput)?;
        let data = vec![0; data_size];

        Ok(Self {
            width: info.width,
            height: info.height,
            depth: info.depth,
            layers,
            mip_levels,
            format,
            alpha_mode: info.alpha_mode,
            is_cubemap: info.is_cubemap != 0,
            data,
            resource_dimension: texture_resource_dimension(info.depth),
            srgb_dxgi_format: None,
        })
    }

    #[must_use]
    pub fn info(&self) -> TextureInfo {
        TextureInfo {
            width: self.width,
            height: self.height,
            depth: self.depth,
            array_size: if self.is_cubemap {
                (self.layers / 6).max(1)
            } else {
                self.layers
            },
            mip_levels: self.mip_levels,
            format: self.format,
            alpha_mode: self.alpha_mode,
            is_cubemap: u32::from(self.is_cubemap),
        }
    }

    pub(super) fn dds_header(&self) -> Result<Header> {
        if self.is_cubemap && (self.depth != 1 || !self.layers.is_multiple_of(6)) {
            return Err(TextureError::BadInput);
        }
        let mipmap_count =
            std::num::NonZeroU32::new(self.mip_levels).ok_or(TextureError::BadInput)?;

        let format = self.format;
        let srgb_dxgi_format = self
            .srgb_dxgi_format
            .filter(|dxgi_format| from_dxgi(*dxgi_format) == Some(format));
        let can_use_legacy_header = srgb_dxgi_format.is_none()
            && (self.alpha_mode == u32::from(AlphaMode::Unknown)
                || (format == Format::BC3_UNORM
                    && self.alpha_mode == u32::from(AlphaMode::Premultiplied)))
            && self.resource_dimension != ResourceDimension::Texture1D
            && ((!self.is_cubemap && self.layers == 1) || (self.is_cubemap && self.layers == 6));
        let legacy_format = can_use_legacy_header
            .then(|| {
                legacy_pixel_format(
                    format,
                    self.alpha_mode == u32::from(AlphaMode::Premultiplied),
                )
            })
            .flatten();

        if let Some(pixel_format) = legacy_format {
            let mut header = if self.resource_dimension == ResourceDimension::Texture3D {
                Dx9Header::new_volume(self.width, self.height, self.depth, pixel_format)
            } else if self.is_cubemap {
                Dx9Header::new_cube_map(self.width, self.height, pixel_format)
            } else {
                Dx9Header::new_image(self.width, self.height, pixel_format)
            };
            header.depth =
                (self.resource_dimension == ResourceDimension::Texture3D).then_some(self.depth);
            header.mipmap_count = mipmap_count;
            return Ok(Header::Dx9(header));
        }

        let format = srgb_dxgi_format
            .or_else(|| to_dxgi(format))
            .ok_or(TextureError::BadInput)?;
        let header = Dx10Header {
            width: self.width,
            height: self.height,
            depth: (self.resource_dimension == ResourceDimension::Texture3D).then_some(self.depth),
            mipmap_count,
            dxgi_format: format,
            resource_dimension: self.resource_dimension,
            misc_flag: if self.is_cubemap {
                MiscFlags::TEXTURE_CUBE
            } else {
                MiscFlags::empty()
            },
            array_size: if self.is_cubemap {
                self.layers / 6
            } else {
                self.layers
            },
            alpha_mode: alpha_mode_from_raw(self.alpha_mode),
        };
        if header.array_size == 0 {
            return Err(TextureError::BadInput);
        }
        Ok(Header::Dx10(header))
    }

    /// Serializes this texture as a DDS file in memory.
    ///
    /// # Errors
    /// Returns an error if the texture metadata cannot be represented by a DDS header.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut bytes = self.dds_header_bytes(self.data.len())?;
        bytes.extend_from_slice(&self.data);
        Ok(bytes)
    }

    fn dds_header_bytes(&self, trailing_data_len: usize) -> Result<Vec<u8>> {
        let header = self.dds_header()?;
        let header_len = header.byte_len() + 4;
        let capacity = header_len
            .checked_add(trailing_data_len)
            .ok_or(TextureError::BadInput)?;
        let mut bytes = Vec::with_capacity(capacity);
        header
            .write(&mut bytes)
            .map_err(|_| TextureError::WriteFailure)?;
        if bytes.len() < 32 {
            return Err(TextureError::WriteFailure);
        }

        // DirectXTex writes an explicit depth and mip count of one for 2D
        // textures and sets DDSD_MIPMAPCOUNT even when the file has one mip.
        let header_flags =
            u32::from_le_bytes(bytes[8..12].try_into().unwrap()) | DdsFlags::MIPMAP_COUNT.bits();
        bytes[8..12].copy_from_slice(&header_flags.to_le_bytes());
        bytes[24..28].copy_from_slice(&self.depth.to_le_bytes());
        bytes[28..32].copy_from_slice(&self.mip_levels.to_le_bytes());
        Ok(bytes)
    }
}

fn texture_resource_dimension(depth: u32) -> ResourceDimension {
    if depth > 1 {
        ResourceDimension::Texture3D
    } else {
        ResourceDimension::Texture2D
    }
}

fn array_layers(header: &Header, is_cubemap: bool) -> u32 {
    let array_size = header.array_size().max(1);
    if is_cubemap {
        array_size.saturating_mul(6)
    } else {
        array_size
    }
}

fn format_from_dds_format(format: DdsFormat) -> Option<Format> {
    DxgiFormat::try_from(format).ok().and_then(from_dxgi)
}

fn legacy_fourcc_format(four_cc: FourCC) -> Option<(Format, DdsFormat)> {
    use DdsFormat as D;
    use Format as F;

    Some(match four_cc {
        FourCC::DXT1 => (F::BC1_UNORM, D::BC1_UNORM),
        FourCC::DXT2 | FourCC::DXT3 => (F::BC2_UNORM, D::BC2_UNORM),
        FourCC::DXT4 | FourCC::DXT5 => (F::BC3_UNORM, D::BC3_UNORM),
        FourCC::ATI1 | FourCC::BC4U => (F::BC4_UNORM, D::BC4_UNORM),
        FourCC::BC4S => (F::BC4_SNORM, D::BC4_SNORM),
        FourCC::ATI2 | FourCC::BC5U => (F::BC5_UNORM, D::BC5_UNORM),
        FourCC::BC5S => (F::BC5_SNORM, D::BC5_SNORM),
        _ => return None,
    })
}

fn format_from_header(header: &Header) -> Option<(Format, DdsFormat, bool)> {
    use Format as F;

    match header {
        Header::Dx10(dx10) => {
            let format = from_dxgi(dx10.dxgi_format)?;
            let decode_format = processable_format(format)?;
            Some((format, decode_format, false))
        }
        Header::Dx9(dx9) => match &dx9.pixel_format {
            Dx9PixelFormat::FourCC(four_cc) => {
                let (format, decode_format) = legacy_fourcc_format(*four_cc)?;
                Some((format, decode_format, false))
            }
            Dx9PixelFormat::Mask(mask) => {
                if mask.flags.contains(PixelFormatFlags::LUMINANCE) {
                    let decode_format = DdsFormat::from_header(header).ok()?;
                    let format = format_from_dds_format(decode_format)?;
                    return Some((format, processable_format(format)?, false));
                }

                // Legacy RGB24 DDS data uses channel order from its masks.
                // DirectXTex expands it to RGBA8 when loading, so keep that normalization.
                if mask.flags.contains(PixelFormatFlags::RGB)
                    && mask.rgb_bit_count == RgbBitCount::Count24
                {
                    return Some((
                        F::R8G8B8A8_UNORM,
                        DdsFormat::from_header(header).ok()?,
                        true,
                    ));
                }

                let decode_format = DdsFormat::from_header(header).ok()?;
                let format = format_from_dds_format(decode_format)?;
                let decode_format = processable_format(format)?;
                Some((format, decode_format, false))
            }
        },
    }
}

pub(super) fn format_data_size(
    format: DdsFormat,
    width: u32,
    height: u32,
    depth: u32,
) -> Option<usize> {
    if width == 0 || height == 0 || depth == 0 {
        return None;
    }
    let bytes = PixelInfo::from(format).surface_bytes(Size::new(width, height))?;
    usize::try_from(bytes).ok()?.checked_mul(depth as usize)
}

pub(super) fn texture_data_size(
    format: DdsFormat,
    width: u32,
    height: u32,
    depth: u32,
    layers: u32,
    mip_levels: u32,
) -> Option<usize> {
    if width == 0 || height == 0 || depth == 0 {
        return None;
    }
    let max_mips = mip_count(width.max(height).max(depth));
    if mip_levels == 0 || mip_levels > max_mips {
        return None;
    }

    let mut layer_size = 0usize;
    for mip in 0..mip_levels {
        layer_size = layer_size.checked_add(format_data_size(
            format,
            mip_dimension(width, mip),
            mip_dimension(height, mip),
            mip_dimension(depth, mip),
        )?)?;
    }
    layer_size.checked_mul(layers as usize)
}

fn alpha_mode_from_raw(value: u32) -> AlphaMode {
    AlphaMode::try_from(value).unwrap_or(AlphaMode::Unknown)
}

fn legacy_pixel_format(format: Format, premultiplied: bool) -> Option<Dx9PixelFormat> {
    use Format as F;
    Some(match format {
        F::R8_UNORM => MaskPixelFormat {
            flags: PixelFormatFlags::LUMINANCE,
            rgb_bit_count: RgbBitCount::Count8,
            r_bit_mask: 0xff,
            g_bit_mask: 0,
            b_bit_mask: 0,
            a_bit_mask: 0,
        }
        .into(),
        F::R8G8B8A8_UNORM => MaskPixelFormat {
            flags: PixelFormatFlags::RGB | PixelFormatFlags::ALPHAPIXELS,
            rgb_bit_count: RgbBitCount::Count32,
            r_bit_mask: 0x0000_00ff,
            g_bit_mask: 0x0000_ff00,
            b_bit_mask: 0x00ff_0000,
            a_bit_mask: 0xff00_0000,
        }
        .into(),
        F::B8G8R8A8_UNORM => MaskPixelFormat {
            flags: PixelFormatFlags::RGB | PixelFormatFlags::ALPHAPIXELS,
            rgb_bit_count: RgbBitCount::Count32,
            r_bit_mask: 0x00ff_0000,
            g_bit_mask: 0x0000_ff00,
            b_bit_mask: 0x0000_00ff,
            a_bit_mask: 0xff00_0000,
        }
        .into(),
        F::BC1_UNORM => FourCC::DXT1.into(),
        F::BC2_UNORM => FourCC::DXT3.into(),
        F::BC3_UNORM if premultiplied => FourCC::DXT4.into(),
        F::BC3_UNORM => FourCC::DXT5.into(),
        F::BC4_UNORM => FourCC::BC4U.into(),
        F::BC5_UNORM => FourCC::ATI2.into(),
        _ => return None,
    })
}
