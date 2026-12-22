use self::format::Format;
use ::dds::header::{DxgiFormat, ResourceDimension};

mod dds;
mod processing;
mod resampling;
mod resize;
mod surface;
mod texture_compressor_backend;

pub mod dimension;
pub mod format;
pub mod game;
pub mod optimize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureError {
    BadInput,
    MemoryAllocation,
    WriteFailure,
    ReadFailure,
}

pub type Result<T> = std::result::Result<T, TextureError>;

impl std::fmt::Display for TextureError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::BadInput => "unsupported or invalid texture data",
            Self::MemoryAllocation => "texture memory allocation failed",
            Self::WriteFailure => "texture write failed",
            Self::ReadFailure => "texture read failed",
        })
    }
}

impl std::error::Error for TextureError {}

#[derive(Clone, Copy, Debug)]
pub struct TextureInfo {
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    pub array_size: u32,
    pub mip_levels: u32,
    pub format: Format,
    pub alpha_mode: u32,
    pub is_cubemap: u32,
}

impl TextureInfo {
    #[must_use]
    pub const fn new(width: u32, height: u32, format: Format) -> Self {
        Self {
            width,
            height,
            depth: 1,
            array_size: 1,
            mip_levels: 1,
            format,
            alpha_mode: 0,
            is_cubemap: 0,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Texture {
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    pub layers: u32,
    pub mip_levels: u32,
    pub format: Format,
    pub alpha_mode: u32,
    pub is_cubemap: bool,
    pub data: Vec<u8>,
    resource_dimension: ResourceDimension,
    srgb_dxgi_format: Option<DxgiFormat>,
}

#[must_use]
pub fn mip_dimension(value: u32, level: u32) -> u32 {
    value.checked_shr(level).unwrap_or_default().max(1)
}

#[must_use]
pub fn mip_count(max_dimension: u32) -> u32 {
    u32::BITS - max_dimension.max(1).leading_zeros()
}

/// Computes the mean squared error between two textures.
///
/// # Errors
/// Returns an error if the textures have different layouts or a mip cannot be decoded.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
pub fn mse(lhs: &Texture, rhs: &Texture) -> Result<f32> {
    if lhs.width != rhs.width
        || lhs.height != rhs.height
        || lhs.depth != rhs.depth
        || lhs.layers != rhs.layers
        || lhs.mip_levels != rhs.mip_levels
    {
        return Err(TextureError::BadInput);
    }

    let mut total_mse = 0.0f64;
    let subresources = f64::from(lhs.layers) * f64::from(lhs.mip_levels);
    for layer in 0..lhs.layers {
        for mip in 0..lhs.mip_levels {
            let left = lhs.mip_rgba8(layer, mip)?;
            let right = rhs.mip_rgba8(layer, mip)?;
            if left.len() != right.len() || left.is_empty() {
                return Err(TextureError::BadInput);
            }
            let square_error = left
                .iter()
                .zip(right.iter())
                .map(|(a, b)| {
                    let delta = f64::from(*a) - f64::from(*b);
                    delta * delta
                })
                .sum::<f64>();
            total_mse += square_error / (left.len() as f64 * 255.0 * 255.0);
        }
    }
    Ok((total_mse / subresources) as f32)
}

#[cfg(test)]
mod tests {
    use ::dds::header::{
        AlphaMode, Dx9Header, Dx9PixelFormat, Dx10Header, DxgiFormat, FourCC, Header,
        MaskPixelFormat, MiscFlags, ParseOptions, PixelFormatFlags, RgbBitCount,
    };
    use std::io::Cursor;

    use super::*;

    fn dds_bytes(header: &Header, data: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        header.write(&mut bytes).unwrap();
        bytes.extend_from_slice(data);
        bytes
    }

    fn legacy_mask_header(
        width: u32,
        height: u32,
        flags: PixelFormatFlags,
        bits: RgbBitCount,
        masks: [u32; 4],
    ) -> Header {
        Header::Dx9(Dx9Header::new_image(
            width,
            height,
            MaskPixelFormat {
                flags,
                rgb_bit_count: bits,
                r_bit_mask: masks[0],
                g_bit_mask: masks[1],
                b_bit_mask: masks[2],
                a_bit_mask: masks[3],
            }
            .into(),
        ))
    }

    #[test]
    fn dx10_one_dimensional_resource_dimension_roundtrips() {
        let mut header = Dx10Header::new_image(16, 1, DxgiFormat::R8G8B8A8_UNORM);
        header.resource_dimension = ResourceDimension::Texture1D;
        let original = dds_bytes(&Header::Dx10(header), &[0x7f; 16 * 4]);
        let texture = Texture::from_bytes(&original).unwrap();
        let saved = texture.to_bytes().unwrap();
        let roundtrip =
            Header::read(&mut Cursor::new(saved.as_slice()), &ParseOptions::default()).unwrap();

        assert_eq!(
            roundtrip.dx10().unwrap().resource_dimension,
            ResourceDimension::Texture1D
        );
        assert_eq!(texture.data, [0x7f; 16 * 4]);
    }

    #[test]
    fn bc6h_input_decompression_and_resize_preserve_hdr_range() {
        // A BC6H UF16 input block with HDR color data, retained as a read-only fixture.
        let header = Header::Dx10(Dx10Header::new_image(4, 4, DxgiFormat::BC6H_UF16));
        let mut texture = Texture::from_bytes(&dds_bytes(
            &header,
            &[
                0x6f, 0x8c, 0x10, 0xbc, 0x87, 0x18, 0x42, 0xf0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                0x00, 0x00,
            ],
        ))
        .unwrap();
        texture.decompress().unwrap();
        assert_eq!(texture.format, Format::R32G32B32A32_FLOAT);
        assert!(rgba32f_red_max(&texture) > 1.0);

        texture.resize(2, 2).unwrap();
        assert_eq!(texture.format, Format::R32G32B32A32_FLOAT);
        assert!(rgba32f_red_max(&texture) > 1.0);
    }

    fn rgba32f_red_max(texture: &Texture) -> f32 {
        texture
            .data
            .as_chunks::<16>()
            .0
            .iter()
            .map(|pixel| f32::from_le_bytes(pixel[..4].try_into().unwrap()))
            .fold(f32::NEG_INFINITY, f32::max)
    }

    #[test]
    fn resizing_snorm_filters_signed_values() {
        let mut texture = Texture::create(TextureInfo::new(4, 4, Format::R8_SNORM)).unwrap();
        for y in 0..4 {
            for x in 0..4 {
                texture.data[y * 4 + x] = if (x + y).is_multiple_of(2) {
                    (-127i8).to_ne_bytes()[0]
                } else {
                    127
                };
            }
        }

        texture.resize(2, 2).unwrap();

        assert_eq!(texture.format, Format::R8_SNORM);
        assert!(
            texture
                .data
                .iter()
                .all(|value| i8::from_ne_bytes([*value]) == 0)
        );
    }

    #[test]
    fn volume_mips_decode_and_convert_in_mip_major_order() {
        let mut texture = Texture::create(TextureInfo {
            depth: 4,
            mip_levels: 3,
            ..TextureInfo::new(8, 8, Format::R8_UNORM)
        })
        .unwrap();
        texture.data[..256].fill(32);
        texture.data[256..288].fill(96);
        texture.data[288..].fill(160);

        for (mip, value, expected_size) in [(0, 32, 8 * 8 * 4), (1, 96, 4 * 4 * 2), (2, 160, 2 * 2)]
        {
            assert_eq!(texture.mip_data(0, mip).unwrap().len(), expected_size);
            let decoded = texture.mip_rgba8(0, mip).unwrap();
            assert_eq!(decoded.len(), expected_size * 4);
            assert!(
                decoded
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|pixel| pixel[0] == value && pixel[3] == 255)
            );
        }

        texture.convert(Format::BC4_UNORM).unwrap();
        texture.decompress().unwrap();
        assert_eq!(texture.format, Format::R8_UNORM);
        assert_eq!(texture.data.len(), 256 + 32 + 4);
        for (mip, value) in [(0, 32), (1, 96), (2, 160)] {
            let decoded = texture.mip_rgba8(0, mip).unwrap();
            assert!(
                decoded
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|pixel| pixel[0].abs_diff(value) <= 4)
            );
        }
    }

    #[test]
    fn legacy_compatible_formats_use_directxtex_style_headers() {
        for (format, expected_flags, expected_fourcc) in [
            (Format::R8_UNORM, PixelFormatFlags::LUMINANCE, None),
            (
                Format::R8G8B8A8_UNORM,
                PixelFormatFlags::RGB | PixelFormatFlags::ALPHAPIXELS,
                None,
            ),
            (
                Format::BC1_UNORM,
                PixelFormatFlags::FOURCC,
                Some(FourCC::DXT1),
            ),
            (
                Format::BC2_UNORM,
                PixelFormatFlags::FOURCC,
                Some(FourCC::DXT3),
            ),
            (
                Format::BC3_UNORM,
                PixelFormatFlags::FOURCC,
                Some(FourCC::DXT5),
            ),
            (
                Format::BC4_UNORM,
                PixelFormatFlags::FOURCC,
                Some(FourCC::BC4U),
            ),
            (
                Format::BC5_UNORM,
                PixelFormatFlags::FOURCC,
                Some(FourCC::ATI2),
            ),
        ] {
            let texture = Texture::create(TextureInfo::new(8, 8, format)).unwrap();
            let header = texture.dds_header().unwrap();

            let legacy = header.dx9().expect("legacy DDS header");
            let actual_flags = match &legacy.pixel_format {
                Dx9PixelFormat::FourCC(_) => PixelFormatFlags::FOURCC,
                Dx9PixelFormat::Mask(mask) => mask.flags,
            };
            assert_eq!(actual_flags, expected_flags, "{format:?}");
            let actual_fourcc = match &legacy.pixel_format {
                Dx9PixelFormat::FourCC(fourcc) => Some(*fourcc),
                Dx9PixelFormat::Mask(_) => None,
            };
            assert_eq!(actual_fourcc, expected_fourcc, "{format:?}");
            let bytes = texture.to_bytes().unwrap();
            assert_eq!(bytes.len(), 128 + texture.data.len());
            assert_eq!(
                u32::from_le_bytes(bytes[8..12].try_into().unwrap()) & 0x20000,
                0x20000
            );
            assert_eq!(u32::from_le_bytes(bytes[24..28].try_into().unwrap()), 1);
            assert_eq!(u32::from_le_bytes(bytes[28..32].try_into().unwrap()), 1);
        }

        let r8 = Texture::create(TextureInfo::new(8, 8, Format::R8_UNORM))
            .unwrap()
            .dds_header()
            .unwrap();
        let Dx9PixelFormat::Mask(mask) = &r8.dx9().unwrap().pixel_format else {
            panic!("R8 should use a legacy luminance mask")
        };
        assert_eq!(mask.rgb_bit_count, RgbBitCount::Count8);
        assert_eq!(mask.r_bit_mask, 0xff);
    }

    #[test]
    fn legacy_luminance_r8_dds_roundtrips() {
        let mut texture = Texture::create(TextureInfo::new(8, 8, Format::R8_UNORM)).unwrap();
        for (index, pixel) in texture.data.iter_mut().enumerate() {
            *pixel = u8::try_from(index).expect("texture has 64 pixels");
        }

        let saved = texture.to_bytes().unwrap();
        let loaded = Texture::from_bytes(&saved).unwrap();
        assert_eq!(loaded.format, Format::R8_UNORM);
        assert_eq!(loaded.data, texture.data);
        assert_eq!(loaded.to_bytes().unwrap(), saved);
    }

    #[test]
    fn legacy_luminance_r16_remains_processable() {
        let header = legacy_mask_header(
            4,
            4,
            PixelFormatFlags::LUMINANCE,
            RgbBitCount::Count16,
            [0xffff, 0, 0, 0],
        );
        let texture = Texture::from_bytes(&dds_bytes(&header, &[0xff; 4 * 4 * 2])).unwrap();
        assert_eq!(texture.format, Format::R16_UNORM);
        assert!(
            texture
                .mip_rgba8(0, 0)
                .unwrap()
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| *pixel == [255, 255, 255, 255])
        );
    }

    #[test]
    fn legacy_rgb24_is_normalized_to_rgba8() {
        for (masks, expected) in [
            (
                [0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0],
                [0x30, 0x20, 0x10, 0xff],
            ),
            (
                [0x0000_00ff, 0x0000_ff00, 0x00ff_0000, 0],
                [0x10, 0x20, 0x30, 0xff],
            ),
        ] {
            let header =
                legacy_mask_header(1, 1, PixelFormatFlags::RGB, RgbBitCount::Count24, masks);
            let texture = Texture::from_bytes(&dds_bytes(&header, &[0x10, 0x20, 0x30])).unwrap();
            assert_eq!(texture.format, Format::R8G8B8A8_UNORM);
            assert_eq!(texture.data, expected);
        }
    }

    #[test]
    fn legacy_luminance_alpha_dds_is_processable() {
        let header = legacy_mask_header(
            4,
            4,
            PixelFormatFlags::LUMINANCE | PixelFormatFlags::ALPHAPIXELS,
            RgbBitCount::Count16,
            [0x00ff, 0, 0, 0xff00],
        );
        let payload = (0_u8..(4 * 4 * 2)).collect::<Vec<_>>();
        let original = dds_bytes(&header, &payload);
        let texture = Texture::from_bytes(&original).unwrap();
        assert_eq!(texture.format, Format::R8G8_UNORM);
        assert_eq!(texture.data, payload);
    }

    #[test]
    fn unsupported_dxgi_surface_is_rejected() {
        let header = Header::Dx10(Dx10Header::new_image(4, 4, DxgiFormat::R8G8B8A8_UINT));
        let payload = (0_u8..(4 * 4 * 4)).collect::<Vec<_>>();
        let original = dds_bytes(&header, &payload);
        assert_eq!(
            Texture::from_bytes(&original).unwrap_err(),
            TextureError::BadInput
        );
    }

    #[test]
    fn typeless_bc1_normalizes_and_can_be_decompressed() {
        let header = Header::Dx10(Dx10Header::new_image(4, 4, DxgiFormat::BC1_TYPELESS));
        let original = dds_bytes(&header, &[0; 8]);
        let mut texture = Texture::from_bytes(&original).unwrap();

        assert_eq!(texture.format, Format::BC1_UNORM);
        assert_eq!(
            crate::format::to_dxgi(texture.format),
            Some(DxgiFormat::BC1_UNORM)
        );
        let saved = texture.to_bytes().unwrap();
        let saved_header =
            Header::read(&mut Cursor::new(saved.as_slice()), &ParseOptions::default()).unwrap();
        assert_eq!(
            ::dds::Format::from_header(&saved_header).unwrap(),
            ::dds::Format::BC1_UNORM
        );

        texture.decompress().unwrap();
        assert_eq!(texture.format, Format::R8G8B8A8_UNORM);
        assert_eq!(texture.data.len(), 4 * 4 * 4);
    }

    #[test]
    fn no_op_srgb_dds_roundtrip_preserves_format_and_blocks() {
        let payload = [0x5a; 8];
        let header = Header::Dx10(Dx10Header::new_image(4, 4, DxgiFormat::BC1_UNORM_SRGB));
        let texture = Texture::from_bytes(&dds_bytes(&header, &payload)).unwrap();

        assert_eq!(texture.format, Format::BC1_UNORM);
        assert_eq!(texture.data, payload);

        let saved = texture.to_bytes().unwrap();
        let saved_header =
            Header::read(&mut Cursor::new(saved.as_slice()), &ParseOptions::default()).unwrap();
        assert_eq!(
            saved_header.dx10().unwrap().dxgi_format,
            DxgiFormat::BC1_UNORM_SRGB
        );
        let data_offset = Header::MAGIC.len() + saved_header.byte_len();
        assert_eq!(&saved[data_offset..], &payload);
    }

    #[test]
    fn dx10_metadata_preserves_alpha_mode_and_cube_arrays() {
        let alpha_texture = Texture::create(TextureInfo {
            alpha_mode: AlphaMode::Opaque as u32,
            ..TextureInfo::new(8, 8, Format::R8G8B8A8_UNORM)
        })
        .unwrap();
        let alpha_dds = alpha_texture.dds_header().unwrap();
        assert_eq!(alpha_dds.dx10().unwrap().alpha_mode, AlphaMode::Opaque);

        let cube_array = Texture::create(TextureInfo {
            array_size: 2,
            is_cubemap: 1,
            ..TextureInfo::new(4, 4, Format::BC7_UNORM)
        })
        .unwrap();
        let cube_dds = cube_array.dds_header().unwrap();
        let header10 = cube_dds.dx10().unwrap();
        assert_eq!(header10.array_size, 2);
        assert!(header10.misc_flag.contains(MiscFlags::TEXTURE_CUBE));
        let cube_bytes = cube_array.to_bytes().unwrap();
        assert_eq!(Texture::from_bytes(&cube_bytes).unwrap().layers, 12);
    }

    #[test]
    fn transparent_alpha_preserves_unknown_and_updates_known_modes() {
        for (format, alpha_mode, expected_mode) in [
            (
                Format::R8G8B8A8_UNORM,
                AlphaMode::Unknown,
                AlphaMode::Unknown,
            ),
            (
                Format::R8G8B8A8_UNORM,
                AlphaMode::Opaque,
                AlphaMode::Straight,
            ),
            (Format::A8_UNORM, AlphaMode::Unknown, AlphaMode::Unknown),
            (
                Format::A8_UNORM,
                AlphaMode::Premultiplied,
                AlphaMode::Straight,
            ),
        ] {
            let mut texture = Texture::create(TextureInfo {
                alpha_mode: u32::from(alpha_mode),
                ..TextureInfo::new(4, 4, format)
            })
            .unwrap();
            texture.data.fill(255);

            texture.make_transparent_alpha().unwrap();

            assert_eq!(texture.alpha_mode, u32::from(expected_mode));
            let saved = texture.to_bytes().unwrap();
            let loaded = Texture::from_bytes(&saved).unwrap();
            assert_eq!(loaded.alpha_mode, u32::from(expected_mode));
            assert!(!loaded.alpha_all_opaque().unwrap());
            assert!(
                loaded
                    .mip_rgba8(0, 0)
                    .unwrap()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|pixel| pixel[3] == 0)
            );

            if format == Format::R8G8B8A8_UNORM && alpha_mode == AlphaMode::Unknown {
                let saved_header =
                    Header::read(&mut Cursor::new(saved.as_slice()), &ParseOptions::default())
                        .unwrap();
                assert!(saved_header.dx9().is_some());
            }
        }
    }

    #[test]
    fn transparent_alpha_decode_failure_keeps_alpha_mode() {
        let mut texture = Texture::create(TextureInfo {
            alpha_mode: u32::from(AlphaMode::Opaque),
            ..TextureInfo::new(4, 4, Format::R8G8B8A8_UNORM)
        })
        .unwrap();
        texture.data.truncate(1);

        assert_eq!(
            texture.make_transparent_alpha(),
            Err(TextureError::BadInput)
        );
        assert_eq!(texture.alpha_mode, u32::from(AlphaMode::Opaque));
    }

    #[test]
    fn bc7_conversion_preserves_single_channel_brightness() {
        let mut texture = Texture::create(TextureInfo::new(16, 16, Format::R8_UNORM)).unwrap();
        texture.data.fill(128);
        texture.convert(Format::BC7_UNORM).unwrap();
        let decoded = texture.mip_rgba8(0, 0).unwrap();
        let max_red_error = decoded
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| pixel[0].abs_diff(128))
            .max()
            .unwrap();
        assert!(
            max_red_error <= 16,
            "BC7 changed constant red value by {max_red_error}"
        );
    }

    #[test]
    fn generated_mips_use_complete_chain_and_retain_layers() {
        let mut texture = Texture::create(TextureInfo {
            array_size: 2,
            ..TextureInfo::new(8, 4, Format::R8_UNORM)
        })
        .unwrap();
        texture.generate_mipmaps().unwrap();
        assert_eq!(texture.mip_levels, 4);
        assert_eq!(texture.layers, 2);
        assert_eq!(texture.data.len(), 2 * (32 + 8 + 2 + 1));
    }

    #[test]
    fn resizing_array_layers_keeps_layer_data_separate() {
        let mut texture = Texture::create(TextureInfo {
            array_size: 2,
            ..TextureInfo::new(4, 4, Format::R8G8B8A8_UNORM)
        })
        .unwrap();
        for pixel in texture.data[..64].as_chunks_mut::<4>().0.iter_mut() {
            pixel.copy_from_slice(&[255, 0, 0, 255]);
        }
        for pixel in texture.data[64..].as_chunks_mut::<4>().0.iter_mut() {
            pixel.copy_from_slice(&[0, 0, 255, 255]);
        }

        texture.resize(2, 2).unwrap();

        assert_eq!(texture.data.len(), 2 * 2 * 2 * 4);
        assert!(
            texture.data[..16]
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| *pixel == [255, 0, 0, 255])
        );
        assert!(
            texture.data[16..]
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| *pixel == [0, 0, 255, 255])
        );
    }

    #[test]
    fn creation_rejects_mip_counts_outside_valid_chain() {
        for mip_levels in [0, 4] {
            let info = TextureInfo {
                mip_levels,
                ..TextureInfo::new(4, 4, Format::R8_UNORM)
            };

            assert_eq!(
                Texture::create(info).unwrap_err(),
                TextureError::BadInput,
                "mip_levels={mip_levels}"
            );
        }
    }
}
