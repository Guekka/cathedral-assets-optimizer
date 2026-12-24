use std::path::Path;

use crate::{Game, NormalizedPath};

use super::NifMesh;

/// Per-game NIF conversion and optimization policy.
#[derive(Clone, Debug)]
pub struct Settings {
    pub target_game: Game,
    /// Plugin-provided headparts. Vanilla Skyrim headparts use `is_vanilla_headpart`.
    pub headpart_meshes: Vec<String>,
    pub rename_referenced_textures: bool,
    pub optimize: bool,
}

/// Operations selected for one NIF path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OptimizationSteps {
    pub optimize: bool,
    pub rename_referenced_textures: bool,
    pub format: Option<Game>,
    pub headpart: bool,
}

impl Default for OptimizationSteps {
    fn default() -> Self {
        Self {
            optimize: false,
            rename_referenced_textures: true,
            format: None,
            headpart: false,
        }
    }
}

impl Settings {
    /// Creates the default NIF policy for a game.
    #[must_use]
    pub fn for_game(target_game: Game) -> Self {
        Self {
            target_game,
            headpart_meshes: Vec::new(),
            rename_referenced_textures: true,
            optimize: false,
        }
    }
}

fn is_vanilla_headpart(path: &str) -> bool {
    const HEADPART_DIRECTORIES: &[&str] = &[
        "actors/character/character assets/beards/",
        "actors/character/character assets/faceparts/",
        "actors/character/character assets/hair/",
        "actors/character/character assets/mouth/",
        "actors/dlc01/character/hair/",
    ];

    HEADPART_DIRECTORIES
        .iter()
        .any(|prefix| path.starts_with(prefix))
}

/// Selects Bethutil's legacy NIF operations for a loaded mesh and relative path.
#[must_use]
pub fn compute_optimization_steps(
    file: &NifMesh,
    path: &Path,
    settings: &Settings,
) -> OptimizationSteps {
    let mut steps = OptimizationSteps {
        optimize: settings.optimize,
        ..OptimizationSteps::default()
    };
    let convert = (settings.target_game == Game::Sse && !file.is_sse_compatible())
        || settings.target_game == Game::Sle;
    if convert {
        steps.format = Some(settings.target_game);
        let path = NormalizedPath::new(path, "");
        steps.headpart = is_vanilla_headpart(path.as_str())
            || settings
                .headpart_meshes
                .iter()
                .any(|candidate| NormalizedPath::new(candidate, "") == path);
        steps.rename_referenced_textures = settings.rename_referenced_textures;
    }
    steps
}

#[cfg(test)]
mod tests;
