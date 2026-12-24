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
mod tests;
