#![deny(unused_crate_dependencies)]

pub mod bsa;
pub mod esp;
pub mod hkx;
pub mod modmanager;
pub mod nif;

pub mod common;
pub mod texture;

pub use common::{NormalizedPath, TEXTURES_PREFIX};
pub use texture::format::{Format, FormatExt};
pub use texture::game::Game;
pub use texture::optimize::{
    BestFormatFor, OptimizationSteps, ResizeSpec, Settings, TextureType, compute_texture_steps,
    guess_texture_type, optimize_texture,
};
pub use texture::{Texture, TextureError, TextureInfo, mip_count, mip_dimension};
pub use texture::{dimension, format, game, optimize};
