#![deny(unused_crate_dependencies)]

#[path = "../bsa/mod.rs"]
pub mod bsa;
#[path = "../esp/mod.rs"]
pub mod esp;
#[path = "../hkx/mod.rs"]
pub mod hkx;
#[path = "../modmanager/mod.rs"]
pub mod modmanager;
#[path = "../nif/mod.rs"]
pub mod nif;

#[path = "mod.rs"]
pub mod common;
#[path = "../texture/mod.rs"]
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
