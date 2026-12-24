use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

use nifly::{
    NifFile,
    file::{NifVersion, SaveOptions},
};

use super::{
    AssetKind, OptimizationLevel, RuntimeMeshSettings, RuntimePerFileSettings, RuntimeProfile,
    RuntimeTextureSettings, guess_file_type, manager, process_animation_data, process_mesh_data,
    process_texture_data,
    profile::{ArchiveJobOperation, FilePatternKind, OptimizationMode},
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
    bsa_operation: ArchiveJobOperation,
    target_game: bethutil::Game,
    remove_files: bool,
    make_overrides: bool,
    make_dummy_plugins: bool,
) -> RuntimeProfile {
    RuntimeProfile {
        optimization_mode: OptimizationMode::SingleMod,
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
            pattern_type: FilePatternKind::Glob,
            rule_name: String::new(),
            simple_folder: String::new(),
            simple_extension: String::new(),
            tex_optimize: OptimizationLevel::Disabled,
            tex: RuntimeTextureSettings {
                game: target_game,
                compress: false,
                mipmaps: true,
                resize: bethutil::texture::optimize::ResizeSpec::None,
                landscape_textures: Vec::new(),
            },
            nif_optimize: OptimizationLevel::Disabled,
            nif: RuntimeMeshSettings {
                target_game,
                rename_referenced_textures: false,
                optimize: false,
                headpart_meshes: Vec::new(),
            },
            hkx_optimize: OptimizationLevel::Disabled,
            hkx_target: target_game,
        }],
    }
}

mod assets;
