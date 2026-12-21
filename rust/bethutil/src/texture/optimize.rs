use std::path::Path;

use crate::{
    Format, FormatExt, Game, Texture, TextureError,
    common::{NormalizedPath, TEXTURES_PREFIX},
    texture::{
        dimension::{
            Dimension, ResizeRatio, compute_resize_dimension, compute_resize_dimension_ratio,
            is_pow2,
        },
        mip_count,
    },
};
use dds::header::AlphaMode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureType {
    Diffuse,
    Normal,
    Cube,
    Specular,
    Glow,
    Parallax,
    ModelSpaceNormal,
    Backlight,
    Skin,
    EnvironmentMask,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BestFormatFor {
    pub uncompressed: Format,
    pub uncompressed_opaque: Format,
    pub compressed: Format,
    pub compressed_opaque: Format,
}

/// Infers a Bethesda texture role from a `.dds` filename suffix.
#[must_use]
pub fn guess_texture_type(path: &Path) -> Option<TextureType> {
    let filename = path.file_name()?.to_string_lossy();
    let extension = path.extension()?.to_string_lossy();
    if filename.len() < 6 || !extension.eq_ignore_ascii_case("dds") {
        return None;
    }
    let stem = path.file_stem()?.to_string_lossy();
    guess_texture_type_from_stem(&stem)
}

fn guess_texture_type_from_path(path: &Path) -> Option<TextureType> {
    let stem = path.file_stem()?.to_string_lossy();
    guess_texture_type_from_stem(&stem)
}

fn guess_texture_type_from_stem(stem: &str) -> Option<TextureType> {
    if stem.len() < 2 {
        return None;
    }
    let Some((_, suffix)) = stem.rsplit_once('_') else {
        return Some(TextureType::Diffuse);
    };
    if suffix.eq_ignore_ascii_case("n") {
        Some(TextureType::Normal)
    } else if suffix.eq_ignore_ascii_case("s") {
        Some(TextureType::Specular)
    } else if suffix.eq_ignore_ascii_case("d") {
        Some(TextureType::Diffuse)
    } else if suffix.eq_ignore_ascii_case("g") {
        Some(TextureType::Glow)
    } else if suffix.eq_ignore_ascii_case("p") {
        Some(TextureType::Parallax)
    } else if suffix.eq_ignore_ascii_case("e") {
        Some(TextureType::Cube)
    } else if suffix.eq_ignore_ascii_case("msn") {
        Some(TextureType::ModelSpaceNormal)
    } else if suffix.eq_ignore_ascii_case("b") {
        Some(TextureType::Backlight)
    } else if suffix.eq_ignore_ascii_case("sk") {
        Some(TextureType::Skin)
    } else if suffix.eq_ignore_ascii_case("em") || suffix.eq_ignore_ascii_case("m") {
        Some(TextureType::EnvironmentMask)
    } else {
        None
    }
}

#[derive(Clone, Debug)]
pub enum ResizeSpec {
    None,
    Ratio(ResizeRatio),
    Target(Dimension),
}

#[derive(Clone, Debug)]
pub struct Settings {
    pub game: Game,
    pub compress: bool,
    pub resize: ResizeSpec,
    pub mipmaps: bool,
    pub use_format_whitelist: bool,
    /// DDS formats that can be kept as-is.
    pub allowed_formats: Vec<Format>,
    pub output_format: BestFormatFor,
    /// Normalized paths of landscape textures, relative to `textures/`.
    pub landscape_textures: Vec<NormalizedPath>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OptimizationSteps {
    pub resize: Option<Dimension>,
    pub add_transparent_alpha: bool,
    pub mipmaps: bool,
    /// Recommended output format. The final texture may retain its current
    /// format when conversion is not requested and no operation requires it.
    pub best_format: Format,
    pub convert: bool,
}

impl Settings {
    /// Creates texture optimization settings for `game`.
    #[must_use]
    pub fn for_game(game: Game) -> Self {
        let is_modern_game = game.uses_modern_texture_formats();
        let mut settings = Self {
            game,
            compress: false,
            resize: ResizeSpec::None,
            mipmaps: true,
            use_format_whitelist: true,
            allowed_formats: vec![
                Format::BC3_UNORM,
                Format::BC1_UNORM,
                Format::R8G8B8A8_UNORM,
                Format::B8G8R8A8_UNORM,
            ],
            output_format: BestFormatFor {
                uncompressed: Format::R8G8B8A8_UNORM,
                uncompressed_opaque: Format::R8G8B8A8_UNORM,
                compressed: Format::BC3_UNORM,
                compressed_opaque: Format::BC1_UNORM,
            },
            landscape_textures: Vec::new(),
        };

        if is_modern_game {
            settings.compress = true;
            settings.allowed_formats = vec![
                Format::BC7_UNORM,
                Format::BC5_UNORM,
                Format::BC3_UNORM,
                Format::BC1_UNORM,
                Format::R8G8B8A8_UNORM,
                Format::B8G8R8A8_UNORM,
            ];
            settings.output_format.compressed = Format::BC7_UNORM;
            settings.output_format.compressed_opaque = Format::BC7_UNORM;
        }

        settings
    }
}

/// Determines the operations needed to optimize a texture for `settings`.
///
/// # Errors
/// Returns an error if inspecting the texture's alpha data fails.
pub fn compute_texture_steps(
    texture: &Texture,
    path: &Path,
    settings: &Settings,
) -> crate::texture::Result<OptimizationSteps> {
    let info = texture.info();
    let current_format = info.format;
    let texture_type = if info.is_cubemap != 0 {
        Some(TextureType::Cube)
    } else {
        guess_texture_type_from_path(path)
    };
    let mut result = OptimizationSteps {
        resize: None,
        add_transparent_alpha: false,
        mipmaps: false,
        best_format: current_format,
        convert: conversion_required(texture, path, settings),
    };

    if settings.compress && !current_format.is_compressed() {
        result.convert = true;
    }

    let dim = Dimension {
        w: info.width as usize,
        h: info.height as usize,
    };
    if let Some(target) = target_dimensions(dim, &settings.resize).filter(|target| *target != dim) {
        result.resize = Some(target);
    }

    let optimal_mips = mip_count(info.width.max(info.height).max(info.depth)) == info.mip_levels;
    result.mipmaps =
        (settings.mipmaps && !optimal_mips) || (info.mip_levels > 1 && result.resize.is_some());
    let rebuild_mips = result.resize.is_some() || result.mipmaps;

    let landscape_texture = settings.game == Game::Sse && is_landscape_texture(path, settings);
    let needs_alpha_for_format = output_format_depends_on_alpha(current_format, dim, settings)
        || (!landscape_texture
            && role_format_depends_on_alpha(texture_type, current_format, dim, settings));
    let opaque_alpha = if landscape_texture || needs_alpha_for_format {
        if rebuild_mips {
            texture.alpha_all_opaque_at_mip(0)?
        } else {
            texture.alpha_all_opaque()?
        }
    } else {
        true
    };
    result.add_transparent_alpha = landscape_texture && opaque_alpha;

    result.best_format = best_output_format(
        current_format,
        opaque_alpha,
        dim,
        settings,
        texture_type,
        result.add_transparent_alpha,
    );
    Ok(result)
}

/// Applies the requested optimization steps to `texture`.
///
/// # Errors
/// Returns an error if the requested dimensions, format, or texture data are invalid.
pub fn optimize_texture(
    texture: &mut Texture,
    steps: OptimizationSteps,
) -> crate::texture::Result<()> {
    let current_format = texture.format;
    if steps.resize.is_none()
        && !steps.add_transparent_alpha
        && !steps.mipmaps
        && current_format == steps.best_format
    {
        return Ok(());
    }

    let must_decompress = current_format.is_compressed();
    let should_convert = steps.convert || must_decompress || !steps.best_format.has_alpha();

    if let Some(resize) = steps.resize {
        let width = u32::try_from(resize.w).map_err(|_| TextureError::BadInput)?;
        let height = u32::try_from(resize.h).map_err(|_| TextureError::BadInput)?;
        texture.resize(width, height)?;
    }
    if steps.add_transparent_alpha {
        texture.make_transparent_alpha()?;
    }
    if steps.mipmaps {
        texture.generate_mipmaps()?;
    }

    if should_convert && texture.format != steps.best_format {
        if !steps.best_format.has_alpha() && !texture.alpha_all_opaque()? {
            return Err(TextureError::BadInput);
        }
        texture.convert(steps.best_format)?;
    }
    Ok(())
}

fn conversion_required(texture: &Texture, path: &Path, settings: &Settings) -> bool {
    let info = texture.info();
    let forbidden =
        settings.use_format_whitelist && !settings.allowed_formats.contains(&info.format);
    let bad_cubemap = info.is_cubemap != 0
        && !info.format.is_compressed()
        && (AlphaMode::try_from(info.alpha_mode).ok() == Some(AlphaMode::Opaque)
            || !info.format.has_alpha());
    forbidden || bad_cubemap || is_tga(path)
}

fn is_landscape_texture(path: &Path, settings: &Settings) -> bool {
    let path = NormalizedPath::new(path, TEXTURES_PREFIX);
    settings.landscape_textures.contains(&path)
}

fn output_format_depends_on_alpha(
    current_format: Format,
    dim: Dimension,
    settings: &Settings,
) -> bool {
    let compressed =
        current_format.is_compressed() || (settings.compress && can_be_compressed(dim));
    if compressed {
        settings.output_format.compressed != settings.output_format.compressed_opaque
    } else {
        settings.output_format.uncompressed != settings.output_format.uncompressed_opaque
    }
}

fn role_format_depends_on_alpha(
    texture_type: Option<TextureType>,
    current_format: Format,
    dim: Dimension,
    settings: &Settings,
) -> bool {
    matches!(texture_type, Some(TextureType::Normal))
        && settings.game.uses_modern_texture_formats()
        && (current_format.is_compressed() || (settings.compress && can_be_compressed(dim)))
        && dim.w >= 4
        && dim.h >= 4
        && can_encode_bc5_normal(current_format)
}

fn best_output_format(
    current_format: Format,
    opaque_alpha: bool,
    dim: Dimension,
    settings: &Settings,
    texture_type: Option<TextureType>,
    force_alpha: bool,
) -> Format {
    let compressed_output =
        current_format.is_compressed() || (settings.compress && can_be_compressed(dim));
    let needs_alpha = !opaque_alpha || force_alpha;
    let best_format = match (compressed_output, needs_alpha) {
        (true, true) => settings.output_format.compressed,
        (true, false) => settings.output_format.compressed_opaque,
        (false, true) => settings.output_format.uncompressed,
        (false, false) => settings.output_format.uncompressed_opaque,
    };

    // Skyrim Special Edition, Fallout 4, and Starfield use Direct3D 11/12.
    // Keep the older Direct3D 9 profiles on their existing BC1/BC3 policy.
    let modern_game = settings.game.uses_modern_texture_formats();
    if !modern_game || !compressed_output || dim.w < 4 || dim.h < 4 || force_alpha {
        return best_format;
    }

    match texture_type {
        // Tangent-space normals need two high quality channels. Preserve BC7
        // when alpha contains data (commonly a specular mask in Bethesda DDSes).
        Some(TextureType::Normal) if opaque_alpha && can_encode_bc5_normal(current_format) => {
            Format::BC5_UNORM
        }
        // These roles can be scalar masks or height maps. Use BC4 only when
        // the source is explicitly single-channel; packed RGB/RGBA maps stay
        // on the game's normal BC7 policy.
        Some(
            TextureType::Parallax
            | TextureType::Specular
            | TextureType::Glow
            | TextureType::Backlight
            | TextureType::EnvironmentMask,
        ) if is_single_channel_unorm(current_format) => Format::BC4_UNORM,
        // Diffuse and cubemap textures keep BC7; model-space normals also
        // retain all three direction channels.
        _ => best_format,
    }
}

fn can_encode_bc5_normal(current_format: Format) -> bool {
    matches!(
        current_format,
        Format::R8G8_UNORM
            | Format::R16G16_UNORM
            | Format::R16G16B16A16_UNORM
            | Format::R8G8B8A8_UNORM
            | Format::BC1_UNORM
            | Format::BC2_UNORM
            | Format::BC3_UNORM
            | Format::BC5_UNORM
            | Format::B8G8R8A8_UNORM
            | Format::BC7_UNORM
    )
}

fn is_single_channel_unorm(current_format: Format) -> bool {
    matches!(current_format, Format::R8_UNORM | Format::BC4_UNORM)
}

fn can_be_compressed(dim: Dimension) -> bool {
    dim.w >= 4 && dim.h >= 4 && is_pow2(dim.w) && is_pow2(dim.h)
}

fn target_dimensions(dim: Dimension, resize: &ResizeSpec) -> Option<Dimension> {
    match resize {
        ResizeSpec::None => None,
        ResizeSpec::Ratio(ratio) => Some(compute_resize_dimension_ratio(dim, *ratio)),
        ResizeSpec::Target(target) => Some(compute_resize_dimension(dim, *target)),
    }
}

fn is_tga(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.to_string_lossy().eq_ignore_ascii_case("tga"))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::texture::{TextureInfo, dimension::Dimension};

    fn make_texture(
        width: u32,
        height: u32,
        format: Format,
        array_size: u32,
        mip_levels: u32,
    ) -> Texture {
        Texture::create(TextureInfo {
            array_size,
            mip_levels,
            ..TextureInfo::new(width, height, format)
        })
        .unwrap()
    }

    fn bare_settings() -> Settings {
        let mut settings = Settings::for_game(Game::Sse);
        settings.compress = false;
        settings.resize = ResizeSpec::None;
        settings.mipmaps = false;
        settings.use_format_whitelist = false;
        settings.output_format = BestFormatFor {
            uncompressed: Format::R8G8B8A8_UNORM,
            uncompressed_opaque: Format::R8G8B8A8_UNORM,
            compressed: Format::BC7_UNORM,
            compressed_opaque: Format::BC5_UNORM,
        };
        settings
    }

    #[test]
    fn game_defaults_match_existing_presets() {
        let sse = Settings::for_game(Game::Sse);
        assert!(sse.compress);
        assert_eq!(sse.output_format.compressed, Format::BC7_UNORM);
        assert_eq!(sse.output_format.compressed_opaque, Format::BC7_UNORM);
        assert_eq!(
            sse.allowed_formats,
            [
                Format::BC7_UNORM,
                Format::BC5_UNORM,
                Format::BC3_UNORM,
                Format::BC1_UNORM,
                Format::R8G8B8A8_UNORM,
                Format::B8G8R8A8_UNORM,
            ]
        );

        let tes3 = Settings::for_game(Game::Tes3);
        assert!(!tes3.compress);
        assert_eq!(tes3.output_format.compressed, Format::BC3_UNORM);
        assert_eq!(Settings::for_game(Game::Custom).game, Game::Custom);
    }

    #[test]
    fn texture_name_suffixes_match_the_cpp_rules() {
        assert_eq!(
            guess_texture_type(Path::new("some_name_n.dds")),
            Some(TextureType::Normal)
        );
        assert_eq!(
            guess_texture_type(Path::new("some_name_MSN.dds")),
            Some(TextureType::ModelSpaceNormal)
        );
        assert_eq!(
            guess_texture_type(Path::new("some_name_em.dds")),
            Some(TextureType::EnvironmentMask)
        );
        assert_eq!(guess_texture_type(Path::new("some_name.dds")), None);
        assert_eq!(
            guess_texture_type(Path::new("somename.dds")),
            Some(TextureType::Diffuse)
        );
        assert_eq!(
            guess_texture_type(Path::new("somename.DDS")),
            Some(TextureType::Diffuse)
        );
    }

    #[test]
    fn canonical_paths_and_tga_detection_follow_existing_rules() {
        let texture_path = Path::new(r" A\B\Textures\Land\File.DDS ");
        assert_eq!(
            NormalizedPath::new(texture_path, TEXTURES_PREFIX),
            NormalizedPath::new("land/file.dds", TEXTURES_PREFIX)
        );
        assert!(is_tga(Path::new("folder/IMAGE.TGA")));
        assert!(!is_tga(Path::new("folder/image.tga.dds")));
    }

    #[test]
    fn optimization_steps_preserve_resize_mipmap_and_format_policy() {
        let mut texture = make_texture(512, 512, Format::R8G8B8A8_UNORM, 1, 1);
        texture.data.fill(255);
        let mut settings = bare_settings();
        settings.compress = true;
        settings.mipmaps = true;
        settings.resize = ResizeSpec::Ratio(ResizeRatio {
            ratio: 7,
            min: Dimension { w: 128, h: 128 },
        });

        let steps = compute_texture_steps(&texture, Path::new("some/path.dds"), &settings).unwrap();
        assert_eq!(steps.resize, Some(Dimension { w: 128, h: 128 }));
        assert!(!steps.add_transparent_alpha);
        assert!(steps.mipmaps);
        assert_eq!(steps.best_format, Format::BC5_UNORM);
        assert!(steps.convert);
    }

    #[test]
    fn discarded_mips_do_not_affect_alpha_format_selection() {
        let mut texture = make_texture(8, 8, Format::R8G8B8A8_UNORM, 1, 2);
        texture.data.fill(255);
        for pixel in texture.data[8 * 8 * 4..].as_chunks_mut::<4>().0.iter_mut() {
            pixel[3] = 0;
        }
        let mut settings = bare_settings();
        settings.compress = true;

        let retained_steps =
            compute_texture_steps(&texture, Path::new("textures/test/rock_d.dds"), &settings)
                .unwrap();
        assert_eq!(retained_steps.best_format, Format::BC7_UNORM);

        settings.resize = ResizeSpec::Target(Dimension { w: 4, h: 4 });
        let resized_steps =
            compute_texture_steps(&texture, Path::new("textures/test/rock_d.dds"), &settings)
                .unwrap();
        assert_eq!(resized_steps.resize, Some(Dimension { w: 4, h: 4 }));
        assert!(resized_steps.mipmaps);
        assert_eq!(resized_steps.best_format, Format::BC5_UNORM);
    }

    #[test]
    fn best_format_does_not_force_conversion_when_policy_keeps_source_format() {
        let mut texture = make_texture(8, 8, Format::R8G8B8A8_UNORM, 1, 1);
        texture.data.fill(255);
        let mut settings = bare_settings();
        settings.output_format.uncompressed = Format::B8G8R8A8_UNORM;
        settings.output_format.uncompressed_opaque = Format::B8G8R8A8_UNORM;

        let steps = compute_texture_steps(&texture, Path::new("texture.dds"), &settings).unwrap();
        assert_eq!(steps.best_format, Format::B8G8R8A8_UNORM);
        assert!(!steps.convert);

        optimize_texture(&mut texture, steps).unwrap();
        assert_eq!(texture.format, Format::R8G8B8A8_UNORM);
    }

    #[test]
    fn role_aware_format_selection_uses_channel_efficient_game_formats() {
        let settings = Settings::for_game(Game::Sse);

        let mut normal = make_texture(8, 8, Format::R8G8B8A8_UNORM, 1, 1);
        for pixel in normal.data.as_chunks_mut::<4>().0.iter_mut() {
            pixel[3] = 255;
        }
        let normal_steps =
            compute_texture_steps(&normal, Path::new("textures/test/rock_n.dds"), &settings)
                .unwrap();
        assert_eq!(normal_steps.best_format, Format::BC5_UNORM);

        let scalar = make_texture(8, 8, Format::R8_UNORM, 1, 1);
        let scalar_steps =
            compute_texture_steps(&scalar, Path::new("textures/test/rock_p.dds"), &settings)
                .unwrap();
        assert_eq!(scalar_steps.best_format, Format::BC4_UNORM);

        let diffuse = make_texture(8, 8, Format::R8G8B8A8_UNORM, 1, 1);
        let diffuse_steps =
            compute_texture_steps(&diffuse, Path::new("textures/test/rock_d.dds"), &settings)
                .unwrap();
        assert_eq!(diffuse_steps.best_format, Format::BC7_UNORM);

        let cubemap = Texture::create(TextureInfo {
            is_cubemap: 1,
            ..TextureInfo::new(8, 8, Format::R8G8B8A8_UNORM)
        })
        .unwrap();
        let cube_steps =
            compute_texture_steps(&cubemap, Path::new("textures/test/sky_e.dds"), &settings)
                .unwrap();
        assert_eq!(cube_steps.best_format, Format::BC7_UNORM);
    }

    #[test]
    fn no_op_optimization_preserves_compressed_blocks() {
        let mut texture = make_texture(32, 32, Format::R8G8B8A8_UNORM, 1, 1);
        for (index, pixel) in texture.data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            pixel.copy_from_slice(
                [
                    u8::try_from(index % 251).expect("value is below 251"),
                    u8::try_from((index / 3) % 251).expect("value is below 251"),
                    u8::try_from((index / 7) % 251).expect("value is below 251"),
                    255,
                ]
                .as_slice(),
            );
        }
        texture.convert(Format::BC7_UNORM).unwrap();
        let original_blocks = texture.data.clone();
        let steps = OptimizationSteps {
            resize: None,
            add_transparent_alpha: false,
            mipmaps: false,
            best_format: Format::BC7_UNORM,
            convert: false,
        };

        optimize_texture(&mut texture, steps).unwrap();

        assert_eq!(texture.data, original_blocks);
        assert_eq!(texture.format, Format::BC7_UNORM);
    }

    #[test]
    fn full_optimize_pipeline_resizes_mipmaps_and_compresses() {
        let mut texture = make_texture(512, 512, Format::R8G8B8A8_UNORM, 1, 1);
        for (index, pixel) in texture.data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            pixel.copy_from_slice(&[
                u8::try_from(index % 251).expect("value is below 251"),
                u8::try_from((index / 3) % 251).expect("value is below 251"),
                u8::try_from((index / 7) % 251).expect("value is below 251"),
                255,
            ]);
        }
        let mut settings = bare_settings();
        settings.compress = true;
        settings.mipmaps = true;
        settings.resize = ResizeSpec::Ratio(ResizeRatio {
            ratio: 7,
            min: Dimension { w: 128, h: 128 },
        });

        let steps = compute_texture_steps(&texture, Path::new("texture.dds"), &settings).unwrap();
        optimize_texture(&mut texture, steps).unwrap();
        assert_eq!(texture.width, 128);
        assert_eq!(texture.height, 128);
        assert_eq!(texture.mip_levels, 8);
        assert_eq!(texture.format, Format::BC5_UNORM);
    }

    #[test]
    fn tiny_odd_and_one_pixel_inputs_keep_valid_mip_chains() {
        let mut tiny = make_texture(3, 2, Format::R8G8B8A8_UNORM, 1, 1);
        let mut tiny_settings = bare_settings();
        tiny_settings.compress = true;
        tiny_settings.mipmaps = true;
        let tiny_steps =
            compute_texture_steps(&tiny, Path::new("tiny.dds"), &tiny_settings).unwrap();
        assert_eq!(tiny_steps.best_format, Format::R8G8B8A8_UNORM);
        assert!(tiny_steps.convert);
        assert!(tiny_steps.mipmaps);
        optimize_texture(&mut tiny, tiny_steps).unwrap();
        assert_eq!(tiny.mip_levels, 2);
        assert_eq!(tiny.format, Format::R8G8B8A8_UNORM);
        assert_eq!(tiny.mip_rgba8(0, 1).unwrap().len(), 4);

        let mut one_pixel = make_texture(1, 1, Format::R8G8B8A8_UNORM, 1, 1);
        let mut mip_settings = bare_settings();
        mip_settings.mipmaps = true;
        let steps = compute_texture_steps(&one_pixel, Path::new("one.dds"), &mip_settings).unwrap();
        assert!(!steps.mipmaps);
        optimize_texture(&mut one_pixel, steps).unwrap();
        assert_eq!(one_pixel.mip_levels, 1);
    }

    #[test]
    fn complete_volume_mip_chain_is_kept_and_incomplete_chain_still_errors() {
        let mut settings = bare_settings();
        settings.mipmaps = true;

        let mut complete = Texture::create(TextureInfo {
            depth: 8,
            mip_levels: 4,
            ..TextureInfo::new(4, 4, Format::R8G8B8A8_UNORM)
        })
        .unwrap();
        let original_data = complete.data.clone();
        let steps = compute_texture_steps(&complete, Path::new("volume.dds"), &settings).unwrap();
        assert!(!steps.mipmaps);
        assert_eq!(steps.best_format, complete.format);

        optimize_texture(&mut complete, steps).unwrap();

        assert_eq!(complete.mip_levels, 4);
        assert_eq!(complete.data, original_data);

        let mut incomplete = Texture::create(TextureInfo {
            depth: 8,
            mip_levels: 3,
            ..TextureInfo::new(4, 4, Format::R8G8B8A8_UNORM)
        })
        .unwrap();
        let steps = compute_texture_steps(&incomplete, Path::new("volume.dds"), &settings).unwrap();
        assert!(steps.mipmaps);
        assert_eq!(
            optimize_texture(&mut incomplete, steps),
            Err(TextureError::BadInput)
        );
    }

    #[test]
    fn resizing_partial_mip_chain_rebuilds_every_level() {
        let mut texture = make_texture(15, 9, Format::R8G8B8A8_UNORM, 1, 2);
        let mut settings = bare_settings();
        settings.resize = ResizeSpec::Target(Dimension { w: 8, h: 4 });
        let steps = compute_texture_steps(&texture, Path::new("partial.dds"), &settings).unwrap();
        assert_eq!(steps.resize, Some(Dimension { w: 8, h: 4 }));
        assert!(steps.mipmaps);

        optimize_texture(&mut texture, steps).unwrap();
        assert_eq!((texture.width, texture.height), (8, 4));
        assert_eq!(texture.mip_levels, 4);
        assert_eq!(texture.mip_rgba8(0, 3).unwrap().len(), 4);
    }

    #[test]
    fn alpha_removal_rejects_nonopaque_pixels() {
        let mut texture = make_texture(4, 4, Format::R8G8B8A8_UNORM, 1, 1);
        texture.data.fill(255);
        texture.data[3] = 128;
        let steps = OptimizationSteps {
            resize: None,
            add_transparent_alpha: false,
            mipmaps: false,
            best_format: Format::BC5_UNORM,
            convert: true,
        };
        assert_eq!(
            optimize_texture(&mut texture, steps),
            Err(TextureError::BadInput)
        );
    }

    #[test]
    fn landscape_rule_adds_transparent_alpha_only_for_matching_path() {
        let mut texture = make_texture(4, 4, Format::R8G8B8A8_UNORM, 1, 1);
        texture.data.fill(255);
        let mut settings = bare_settings();
        settings.landscape_textures =
            vec![NormalizedPath::new("landscape/file.dds", TEXTURES_PREFIX)];
        let unmatched_steps = compute_texture_steps(
            &texture,
            Path::new("textures/landscape/other.dds"),
            &settings,
        )
        .unwrap();
        assert!(!unmatched_steps.add_transparent_alpha);

        let steps = compute_texture_steps(
            &texture,
            Path::new("textures/landscape/file.dds"),
            &settings,
        )
        .unwrap();
        assert!(steps.add_transparent_alpha);
        optimize_texture(&mut texture, steps).unwrap();
        assert!(
            texture
                .mip_rgba8(0, 0)
                .unwrap()
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 0)
        );
    }

    #[test]
    fn landscape_rule_does_not_match_a_prefix_inside_another_component() {
        let texture = make_texture(4, 4, Format::R8G8B8A8_UNORM, 1, 1);
        let mut settings = bare_settings();
        settings.landscape_textures =
            vec![NormalizedPath::new("landscape/file.dds", TEXTURES_PREFIX)];

        let steps = compute_texture_steps(
            &texture,
            Path::new("mods/nottextures/landscape/file.dds"),
            &settings,
        )
        .unwrap();
        assert!(!steps.add_transparent_alpha);
    }
}
