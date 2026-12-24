use std::path::Path;

use crate::Game;
use nifly::{NifFile, file::NifVersion};

use super::super::NifMesh;
use super::{Settings, compute_optimization_steps};

fn empty_mesh() -> NifMesh {
    NifMesh {
        file: NifFile::create(NifVersion::SKYRIM_SE),
    }
}

#[test]
fn game_defaults_select_skyrim_conversion_and_headpart_rules() {
    let mesh = empty_mesh();
    let mut settings = Settings::for_game(Game::Sle);
    settings.headpart_meshes = vec!["actors/character/face.nif".to_owned()];
    settings.optimize = true;
    let steps =
        compute_optimization_steps(&mesh, Path::new("actors/character/face.NIF"), &settings);
    assert_eq!(steps.format, Some(Game::Sle));
    assert!(steps.rename_referenced_textures);
    assert!(steps.headpart);
    assert!(steps.optimize);
}

#[test]
fn other_games_keep_default_texture_renaming_without_format_conversion() {
    let mesh = empty_mesh();
    let steps = compute_optimization_steps(
        &mesh,
        Path::new("meshes/model.nif"),
        &Settings::for_game(Game::Fo4),
    );
    assert_eq!(steps.format, None);
    assert!(steps.rename_referenced_textures);
    assert!(!steps.headpart);
    assert!(!steps.optimize);
}
