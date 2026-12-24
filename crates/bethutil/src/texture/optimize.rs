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
mod tests;
