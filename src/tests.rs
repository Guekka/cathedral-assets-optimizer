use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use nifly::{
    NifFile,
    file::{NifVersion, SaveOptions},
};

use super::{
    AssetKind, RuntimeMeshSettings, RuntimePerFileSettings, RuntimeProfile, RuntimeTextureSettings,
    create_override, game_from_code, guess_file_type, manager, process_animation_data,
    process_mesh_data, process_texture_data, remove_packed_files,
};

struct TempDirectory(PathBuf);

impl TempDirectory {
    fn new(name: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "cao-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).expect("create temporary directory");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn runtime_profile(
    bsa_operation: u8,
    target_game: u8,
    remove_files: bool,
    make_overrides: bool,
    make_dummy_plugins: bool,
) -> RuntimeProfile {
    RuntimeProfile {
        optimization_mode: 0,
        bsa_operation,
        bsa_make_dummy_plugins: make_dummy_plugins,
        bsa_remove_files: remove_files,
        bsa_allow_compression: false,
        bsa_make_overrides: make_overrides,
        bsa_max_size_mb: 0,
        dry_run: false,
        target_game,
        per_file_settings: vec![RuntimePerFileSettings {
            pack: true,
            pattern: "*".to_owned(),
            pattern_type: 0,
            rule_name: String::new(),
            simple_folder: String::new(),
            simple_extension: String::new(),
            tex_optimize: 0,
            tex: RuntimeTextureSettings {
                game: target_game,
                compress: false,
                mipmaps: true,
                resize_kind: 0,
                width: 0,
                height: 0,
                ratio: 0,
                min_width: 0,
                min_height: 0,
                landscape_textures: Vec::new(),
            },
            nif_optimize: 0,
            nif: RuntimeMeshSettings {
                target_game,
                rename_referenced_textures: false,
                optimize: false,
                headpart_meshes: Vec::new(),
            },
            hkx_optimize: 0,
            hkx_target: target_game,
        }],
    }
}

mod assets;
mod jobs;
mod preview;
