use std::{
    fs,
    sync::atomic::{AtomicUsize, Ordering},
};

use serde_json::{Value, json};

use super::operations::{
    apply_profile_operations, quick_task_operations, resize_options, resize_variant,
};
use super::rules::{
    add_rule_to_profile, add_rule_to_profile_with_source, delete_rule_from_profile,
    move_rule_in_profile, update_rule_in_profile,
};
use super::settings::{
    APP_NAME, application_directory, default_settings, load_profile_file, settings_from_file,
    write_settings_file,
};
use super::{
    ArchiveJobOperation, AssetOperation, BsaOperation, FilePatternKind, FileRule, Game, GuiMode,
    GuiTheme, JobOperations, OptimizationMode, Pattern, Profile, QuickTask, RuleMove, RunContext,
    TextureResizeOptions, Workspace, make_file_rule, runtime_profile_from_file,
};

fn temp_file(name: &str) -> std::path::PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    std::env::temp_dir().join(format!(
        "cao-rust-{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ))
}

#[test]
fn built_in_profiles_keep_game_specific_defaults_and_rule_order() {
    let settings = default_settings();
    assert_eq!(
        settings
            .profiles_
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>(),
        ["FNV", "SSE", "SLE", "FO4NG", "Starfield"]
    );
    assert!(settings.validate().is_ok());

    let profile = &settings.profiles_[0].1;
    assert!(!profile.bsa_allow_compression);
    assert!(profile.bsa_make_overrides);
    assert!(!profile.base_per_file_settings.pack);
    assert_eq!(profile.per_file_settings.len(), 7);
    assert_eq!(
        profile.per_file_settings[0].pattern.pattern,
        "textures/landscape/lod/*.dds"
    );
    assert_eq!(profile.per_file_settings[1].pattern.pattern_type, 1);
    assert_eq!(profile.per_file_settings[3].tex.resize.index, 2);

    for (game, compress) in [
        (Game::Tes3, false),
        (Game::Sle, false),
        (Game::Sse, true),
        (Game::Fo4, true),
        (Game::Starfield, true),
    ] {
        assert_eq!(
            Profile::for_game(game).base_per_file_settings.tex.compress,
            compress
        );
    }
}

#[test]
fn legacy_settings_migrate_and_round_trip_shared_context() {
    let path = temp_file("settings.json");
    let mut legacy: Value = serde_json::to_value(default_settings()).unwrap();
    legacy.as_object_mut().unwrap().remove("run_context");
    legacy["profiles_"][0][1]["input_path"] = json!("legacy-folder");
    legacy["profiles_"][0][1]["optimization_mode"] = json!("SeveralMods");
    legacy["gui"] = json!({
        "gui_theme": "Dark", "remember_gui_mode": false, "gui_mode": "QuickOptimize",
        "first_run": true, "selected_pattern": "*"
    });
    fs::write(&path, serde_json::to_vec(&legacy).unwrap()).unwrap();

    let mut loaded = settings_from_file(&path);
    assert_eq!(loaded.gui.gui_mode, GuiMode::QuickOptimize);
    assert_eq!(loaded.gui.gui_theme, GuiTheme::Dark);
    assert_eq!(loaded.workspace(), Workspace::QuickTasks);
    assert_eq!(loaded.quick_target_game(), Game::Sse);
    assert_eq!(loaded.run_context().input_path, "legacy-folder");
    assert_eq!(
        loaded.run_context().optimization_mode,
        OptimizationMode::SeveralMods
    );

    loaded.run_context = Some(RunContext {
        input_path: "shared-folder".into(),
        optimization_mode: OptimizationMode::SingleMod,
        dry_run: false,
    });
    loaded.gui.workspace = Some(Workspace::Customize);
    loaded.gui.quick_target_game = Some(Game::Sle);
    write_settings_file(&path, &loaded).unwrap();
    let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["run_context"]["input_path"], "shared-folder");
    assert_eq!(saved["gui"]["workspace"], "Customize");
    assert_eq!(saved["profiles_"][0][1]["input_path"], "shared-folder");

    fs::write(&path, b"{").unwrap();
    assert_eq!(settings_from_file(&path).profiles_[0].0, "FNV");
    fs::remove_file(path).unwrap();
}

#[test]
fn rule_edits_preserve_order_settings_and_legacy_types() {
    let mut profile = Profile::for_game(Game::Sse);
    let broad = FileRule {
        pattern: "*.dds".into(),
        kind: FilePatternKind::Glob,
        ..FileRule::default()
    };
    let narrow = make_file_rule(
        FilePatternKind::FolderAndExtension,
        "",
        "Interface",
        "textures\\interface",
        ".dds",
    )
    .unwrap();
    add_rule_to_profile(&mut profile, broad.clone()).unwrap();
    add_rule_to_profile_with_source(&mut profile, narrow.clone(), Some(&broad)).unwrap();
    profile.per_file_settings[0].tex.compress = false;
    profile.per_file_settings[0].tex.resize = resize_variant(TextureResizeOptions {
        mode: 2,
        width: 1024,
        height: 512,
        ..TextureResizeOptions::default()
    })
    .unwrap();

    move_rule_in_profile(&mut profile, &narrow, RuleMove::Down).unwrap();
    let renamed = FileRule {
        pattern: "*.renamed".into(),
        kind: FilePatternKind::Glob,
        ..FileRule::default()
    };
    update_rule_in_profile(&mut profile, &broad, renamed.clone()).unwrap();
    assert_eq!(profile.per_file_settings[1].tex.resize.index, 2);
    assert!(resize_options(&profile.per_file_settings[1].tex.resize).is_ok());
    delete_rule_from_profile(&mut profile, &narrow).unwrap();
    assert_eq!(profile.per_file_settings[0].pattern.pattern, "*.renamed");

    let stored = profile.per_file_settings[0].pattern.clone();
    let round_trip: Pattern =
        serde_json::from_value(serde_json::to_value(&stored).unwrap()).unwrap();
    assert_eq!(round_trip.pattern, stored.pattern);
    let legacy: Pattern = serde_json::from_value(json!({"pattern": "*.dds", "type": 0})).unwrap();
    assert_eq!(legacy.pattern_type, 0);
    profile.base_per_file_settings.pattern.pattern = "[".into();
    profile.base_per_file_settings.pattern.pattern_type = 1;
    assert!(profile.validate().is_err());
}

#[test]
fn operation_overlay_preserves_exceptions_and_recreates_typed_runtime() {
    let mut profile = Profile::for_game(Game::Fnv);
    let interface = profile
        .per_file_settings
        .iter()
        .find(|rule| rule.pattern.pattern == r"textures/interface/.*\.dds")
        .unwrap();
    assert_eq!(interface.tex_optimize, 0);

    let operations = JobOperations {
        assets: [AssetOperation::Textures].into_iter().collect(),
        archive: ArchiveJobOperation::Create,
        bsa_max_size_mb: 1536,
        dry_run: false,
        pack: false,
        remove_packed_files: false,
        compress_textures: true,
        generate_mipmaps: false,
        rename_texture_references: false,
        optimize_mesh_data: true,
        compress_archives: false,
        make_dummy_plugins: false,
        make_overrides: true,
        texture_resize: TextureResizeOptions::default(),
    };
    apply_profile_operations(&mut profile, Game::Fo4, &operations).unwrap();
    assert_eq!(profile.target_game, Game::Fo4);
    assert_eq!(profile.bsa_operation, Some(BsaOperation::Create));
    assert_eq!(profile.base_per_file_settings.tex_optimize, 2);
    let runtime = profile.into_runtime().unwrap();
    assert_eq!(runtime.per_file_settings.len(), 8);
    assert_eq!(
        runtime.per_file_settings[0].tex_optimize,
        crate::OptimizationLevel::Disabled
    );
    assert!(matches!(
        runtime.per_file_settings[0].tex.resize,
        bethutil::texture::optimize::ResizeSpec::None
    ));
}

#[test]
fn quick_tasks_and_json_profile_keep_only_their_selected_scope() {
    let prepare =
        quick_task_operations(Game::Sse, QuickTask::PrepareSkyrimAssets, false, false).unwrap();
    assert_eq!(prepare.archive, ArchiveJobOperation::None);
    assert!(prepare.assets.contains(&AssetOperation::Meshes));
    let extract = quick_task_operations(Game::Sse, QuickTask::ExtractBsa, false, false).unwrap();
    assert_eq!(extract.archive, ArchiveJobOperation::Extract);
    assert!(extract.assets.is_empty());
    let create = quick_task_operations(Game::Sse, QuickTask::CreateBsa, true, false).unwrap();
    assert!(create.remove_packed_files);
    assert!(create.make_dummy_plugins);

    let path = temp_file("profile.json");
    let mut profile = Profile::for_game(Game::Sse);
    profile.dry_run = true;
    fs::write(&path, serde_json::to_vec(&profile).unwrap()).unwrap();
    assert!(load_profile_file(&path).unwrap().dry_run);
    assert!(runtime_profile_from_file(&path).unwrap().1.dry_run);
    fs::remove_file(path).unwrap();

    let base = temp_file("settings-dir");
    let directory = application_directory(Some(base.clone()), "config");
    assert_eq!(directory, base.join(APP_NAME));
    fs::remove_dir_all(base).unwrap();
}
