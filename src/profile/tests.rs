use std::{
    fs,
    sync::atomic::{AtomicUsize, Ordering},
};

use serde_json::{Value, json};

use super::operations::{
    apply_profile_operations, operations_from_profile, quick_task_operations, resize_options,
    resize_variant,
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
    GuiTheme, JobOperations, OptimizationMode, Pattern, Profile, QuickTask, ResizeVariant,
    RuleMove, RunContext, TextureResizeOptions, Workspace, default_runtime_profile, make_file_rule,
    runtime_profile_from_file,
};

#[test]
fn default_profiles_keep_names_order_and_current_selection() {
    let settings = default_settings();
    assert_eq!(
        settings
            .profiles_
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>(),
        ["FNV", "SSE", "SLE", "FO4NG", "Starfield"]
    );
    assert_eq!(settings.current_profile_index_, 0);
    assert!(settings.validate().is_ok());
}

#[test]
fn temporary_gui_uses_the_builtin_selected_profile() {
    let profile = default_runtime_profile().unwrap();
    assert_eq!(profile.target_game, Game::Fnv.code());
    assert_eq!(profile.optimization_mode, 0);
    assert!(!profile.dry_run);
}

#[test]
fn fnv_profile_defaults_preserve_special_rules_in_order() {
    let profile = Profile::for_game(Game::Fnv);
    let value = serde_json::to_value(&profile).unwrap();
    assert!(!profile.bsa_allow_compression);
    assert!(profile.bsa_make_overrides);
    assert!(!profile.base_per_file_settings.pack);
    assert_eq!(profile.per_file_settings.len(), 7);
    assert_eq!(
        value["per_file_settings_"][0]["pattern"]["pattern"],
        "textures/landscape/lod/*.dds"
    );
    assert_eq!(value["per_file_settings_"][1]["pattern"]["type"], "regex");
    assert_eq!(value["per_file_settings_"][3]["tex"]["resize"]["index"], 2);
    assert_eq!(
        value["per_file_settings_"][3]["tex"]["resize"]["value"],
        json!({"w": 2048, "h": 2048})
    );
    assert_eq!(value["per_file_settings_"][5]["nif_optimize"], 0);
}

#[test]
fn game_profiles_keep_game_specific_texture_compression_defaults() {
    for (game, compress) in [
        (Game::Tes3, false),
        (Game::Sle, false),
        (Game::Sse, true),
        (Game::Fo4, true),
        (Game::Starfield, true),
    ] {
        let profile = Profile::for_game(game);
        assert_eq!(profile.base_per_file_settings.tex.compress, compress);
        let runtime = profile.into_runtime().unwrap();
        assert_eq!(runtime.per_file_settings.len(), 1);
    }
}

#[test]
fn existing_profiles_default_to_the_game_archive_size_limit() {
    let profile = Profile::for_game(Game::Sse);
    let mut serialized = serde_json::to_value(&profile).unwrap();
    serialized
        .as_object_mut()
        .unwrap()
        .remove("bsa_max_size_mb");
    let loaded: Profile = serde_json::from_value(serialized).unwrap();
    assert_eq!(loaded.bsa_max_size_mb, 0);
    assert_eq!(loaded.into_runtime().unwrap().bsa_max_size_mb, 0);
}

#[test]
fn profile_runtime_conversion_keeps_remove_files_default_and_rule_order() {
    let profile = Profile::for_game(Game::Fnv);
    let runtime = profile.into_runtime().unwrap();
    assert!(runtime.bsa_remove_files);
    assert_eq!(runtime.per_file_settings.len(), 8);
    assert_eq!(
        runtime.per_file_settings[0].pattern,
        "textures/landscape/lod/*.dds"
    );
    assert_eq!(runtime.per_file_settings[0].pattern_type, 0);
    assert_eq!(runtime.per_file_settings[3].tex.resize_kind, 2);
    assert_eq!(runtime.per_file_settings[3].tex.width, 2048);
    assert_eq!(runtime.per_file_settings[3].tex.height, 2048);
    assert_eq!(runtime.per_file_settings[7].pattern, "*");
}

#[test]
fn quick_task_operations_are_scoped_and_preserve_sources_by_default() {
    let prepare = quick_task_operations(Game::Sse, QuickTask::PrepareSkyrimAssets, false, false)
        .expect("build prepare task");
    assert_eq!(prepare.archive, ArchiveJobOperation::None);
    assert!(prepare.assets.contains(&AssetOperation::Meshes));
    assert!(prepare.assets.contains(&AssetOperation::Textures));

    let extract = quick_task_operations(Game::Sse, QuickTask::ExtractBsa, false, false)
        .expect("build extract task");
    assert_eq!(extract.archive, ArchiveJobOperation::Extract);
    assert!(extract.assets.is_empty());
    assert!(!extract.remove_packed_files);

    let create = quick_task_operations(Game::Sse, QuickTask::CreateBsa, false, false)
        .expect("build create task");
    assert_eq!(create.archive, ArchiveJobOperation::Create);
    assert!(create.assets.is_empty());
    assert!(create.pack);
    assert!(!create.remove_packed_files);
    assert!(create.make_dummy_plugins);

    let destructive_create = quick_task_operations(Game::Sse, QuickTask::CreateBsa, true, false)
        .expect("build opted-in create task");
    assert!(destructive_create.remove_packed_files);
}

#[test]
fn settings_reader_preserves_gui_preferences_and_falls_back_on_invalid_files() {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "cao-rust-settings-{}-{}.json",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut legacy: Value = serde_json::to_value(default_settings()).unwrap();
    legacy.as_object_mut().unwrap().remove("run_context");
    legacy["profiles_"][0][1]["input_path"] = json!("legacy-mod-folder");
    legacy["profiles_"][0][1]["optimization_mode"] = json!("SeveralMods");
    legacy["profiles_"][0][1]["dry_run"] = json!(true);
    legacy["gui"] = json!({
        "gui_theme": "Dark",
        "remember_gui_mode": false,
        "gui_mode": "QuickOptimize",
        "first_run": true,
        "selected_pattern": "*"
    });
    fs::write(&path, serde_json::to_vec(&legacy).unwrap()).unwrap();
    let loaded = settings_from_file(&path);
    assert_eq!(loaded.profiles_[1].0, "SSE");
    assert_eq!(loaded.current_profile_index_, 0);
    assert_eq!(loaded.gui.gui_mode, GuiMode::QuickOptimize);
    assert!(!loaded.gui.remember_gui_mode);
    assert_eq!(loaded.gui.gui_theme, GuiTheme::Dark);
    assert_eq!(loaded.workspace(), Workspace::QuickTasks);
    assert_eq!(loaded.quick_target_game(), Game::Sse);
    assert_eq!(loaded.run_context().input_path, "legacy-mod-folder");
    assert_eq!(
        loaded.run_context().optimization_mode,
        OptimizationMode::SeveralMods
    );
    assert!(loaded.run_context().dry_run);

    let mut updated = loaded;
    updated.run_context = Some(RunContext {
        input_path: "shared-mod-folder".to_owned(),
        optimization_mode: OptimizationMode::SingleMod,
        dry_run: false,
    });
    updated.gui.workspace = Some(Workspace::Customize);
    updated.gui.quick_target_game = Some(Game::Sle);
    updated.current_profile_index_ = 1;
    write_settings_file(&path, &updated).unwrap();
    let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["run_context"]["input_path"], "shared-mod-folder");
    assert_eq!(saved["gui"]["workspace"], "Customize");
    assert_eq!(saved["gui"]["gui_mode"], "Advanced");
    assert_eq!(saved["gui"]["quick_target_game"], "sle");
    assert_eq!(saved["profiles_"][1][1]["input_path"], "shared-mod-folder");
    assert_eq!(saved["profiles_"][1][1]["optimization_mode"], "SingleMod");
    assert!(!saved["profiles_"][1][1]["dry_run"].as_bool().unwrap());
    assert_eq!(saved["profiles_"][0][1]["input_path"], "legacy-mod-folder");

    fs::write(&path, b"{").unwrap();
    let fallback = settings_from_file(&path);
    assert_eq!(fallback.profiles_[0].0, "FNV");
    assert_eq!(fallback.gui.gui_mode, GuiMode::QuickOptimize);
    fs::remove_file(path).unwrap();
}

#[test]
fn json_profile_loader_reads_and_validates_profiles() {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "cao-rust-cli-profile-{}-{}.json",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut profile = Profile::for_game(Game::Sse);
    profile.dry_run = true;
    fs::write(&path, serde_json::to_vec(&profile).unwrap()).unwrap();
    let loaded = load_profile_file(&path).unwrap();
    assert!(loaded.dry_run);
    assert!(runtime_profile_from_file(&path).unwrap().1.dry_run);
    fs::remove_file(path).unwrap();
}

#[test]
fn invalid_profile_patterns_are_rejected() {
    let mut profile = Profile::for_game(Game::Sse);
    profile.base_per_file_settings.pattern.pattern = "[".to_owned();
    profile.base_per_file_settings.pattern.pattern_type = 1;
    assert!(profile.validate().is_err());
}

#[test]
fn profile_rule_editor_preserves_order_and_rejects_invalid_patterns() {
    let mut profile = Profile::for_game(Game::Sse);
    let broad = FileRule {
        pattern: "*.dds".to_owned(),
        kind: FilePatternKind::Glob,
        ..FileRule::default()
    };
    let narrow = FileRule {
        pattern: "textures/interface/*.dds".to_owned(),
        kind: FilePatternKind::Glob,
        ..FileRule::default()
    };
    add_rule_to_profile(&mut profile, broad.clone()).unwrap();
    add_rule_to_profile(&mut profile, narrow.clone()).unwrap();
    assert_eq!(
        profile.per_file_settings[0].pattern.pattern,
        "textures/interface/*.dds"
    );
    assert_eq!(profile.per_file_settings[1].pattern.pattern, "*.dds");

    move_rule_in_profile(&mut profile, &broad, RuleMove::Up).unwrap();
    assert_eq!(profile.per_file_settings[0].pattern.pattern, "*.dds");
    assert_eq!(
        profile.per_file_settings[1].pattern.pattern,
        "textures/interface/*.dds"
    );

    let invalid = FileRule {
        pattern: "[".to_owned(),
        kind: FilePatternKind::RegularExpression,
        ..FileRule::default()
    };
    assert!(add_rule_to_profile(&mut profile, invalid).is_err());
    assert_eq!(profile.per_file_settings.len(), 2);

    delete_rule_from_profile(&mut profile, &narrow).unwrap();
    assert_eq!(profile.per_file_settings.len(), 1);
    assert_eq!(profile.per_file_settings[0].pattern.pattern, "*.dds");
}

#[test]
fn named_folder_extension_rules_round_trip_and_match_path_components() {
    let mut profile = Profile::for_game(Game::Sse);
    let rule = make_file_rule(
        FilePatternKind::FolderAndExtension,
        "",
        "Interface textures",
        "textures\\interface",
        "dds",
    )
    .unwrap();
    assert_eq!(rule.folder, "textures/interface");
    assert_eq!(rule.extension, ".dds");
    add_rule_to_profile(&mut profile, rule.clone()).unwrap();

    let stored = &profile.per_file_settings[0].pattern;
    assert_eq!(stored.pattern_type, 2);
    assert_eq!(stored.name, "Interface textures");
    assert_eq!(stored.folder.as_deref(), Some("textures/interface"));
    assert_eq!(stored.extension.as_deref(), Some(".dds"));
    let serialized = serde_json::to_value(stored).unwrap();
    assert_eq!(serialized["type"], "simple");
    assert_eq!(serialized["name"], "Interface textures");
    let deserialized: Pattern = serde_json::from_value(serialized).unwrap();
    assert_eq!(deserialized.pattern, stored.pattern);

    let runtime = profile.into_runtime().unwrap();
    assert_eq!(runtime.per_file_settings[0].pattern_type, 2);
    assert!(
        crate::manager::explain_rule_for_path(&runtime, "meshes/interface/menu.dds", Some(0))
            .unwrap()
            .contains("does not match")
    );
    assert!(
        crate::manager::explain_rule_for_path(&runtime, "textures/interface/menu.dds", Some(0))
            .unwrap()
            .contains("first matching rule")
    );
    assert!(
        crate::manager::explain_rule_for_path(
            &runtime,
            "mods/Example/textures/interface/sub/MENU.DDS",
            Some(0)
        )
        .unwrap()
        .contains("first matching rule")
    );
    assert!(
        crate::manager::explain_rule_for_path(
            &runtime,
            "textures/interface_backup/menu.dds",
            Some(0)
        )
        .unwrap()
        .contains("does not match")
    );
}

#[test]
fn pattern_reader_accepts_legacy_numeric_and_current_string_types() {
    let legacy: Pattern = serde_json::from_value(json!({"pattern": "*.dds", "type": 0}))
        .expect("read legacy numeric glob type");
    let current: Pattern = serde_json::from_value(json!({
        "pattern": "textures/.*\\.dds",
        "type": "regex"
    }))
    .expect("read string regex type");
    assert_eq!(legacy.pattern_type, 0);
    assert_eq!(current.pattern_type, 1);
}

#[test]
fn new_file_rules_copy_options_from_the_selected_source() {
    let mut profile = Profile::for_game(Game::Sse);
    let source = make_file_rule(
        FilePatternKind::Glob,
        "textures/source/*.dds",
        "Source",
        "",
        "",
    )
    .unwrap();
    add_rule_to_profile(&mut profile, source.clone()).unwrap();
    profile.per_file_settings[0].pack = false;
    profile.per_file_settings[0].tex_optimize = 0;
    profile.per_file_settings[0].tex.compress = true;

    let new_rule = make_file_rule(
        FilePatternKind::FolderAndExtension,
        "",
        "Copied",
        "textures/copied",
        ".dds",
    )
    .unwrap();
    add_rule_to_profile_with_source(&mut profile, new_rule.clone(), Some(&source)).unwrap();

    let copied = &profile.per_file_settings[0];
    assert_eq!(copied.pattern.pattern, new_rule.pattern);
    assert_eq!(copied.pattern.name, "Copied");
    assert!(!copied.pack);
    assert_eq!(copied.tex_optimize, 0);
    assert!(copied.tex.compress);
}

#[test]
fn profile_rule_editor_can_rename_rules_without_losing_settings() {
    let mut profile = Profile::for_game(Game::Sse);
    let original = FileRule {
        pattern: "textures/interface/*.dds".to_owned(),
        kind: FilePatternKind::Glob,
        ..FileRule::default()
    };
    let renamed = FileRule {
        pattern: "textures/ui/*.dds".to_owned(),
        kind: FilePatternKind::Glob,
        ..FileRule::default()
    };
    add_rule_to_profile(&mut profile, original.clone()).unwrap();
    let settings = profile
        .per_file_settings
        .iter_mut()
        .find(|settings| settings.pattern.pattern == original.pattern)
        .unwrap();
    settings.tex_optimize = 0;
    settings.tex.resize = ResizeVariant {
        index: 2,
        value: json!({ "w": 1024, "h": 512 }),
    };

    update_rule_in_profile(&mut profile, &original, renamed.clone()).unwrap();
    let settings = profile
        .per_file_settings
        .iter()
        .find(|settings| settings.pattern.pattern == renamed.pattern)
        .unwrap();
    assert_eq!(settings.tex_optimize, 0);
    assert_eq!(settings.tex.resize.index, 2);

    let duplicate = FileRule {
        pattern: "*.dds".to_owned(),
        kind: FilePatternKind::Glob,
        ..FileRule::default()
    };
    add_rule_to_profile(&mut profile, duplicate.clone()).unwrap();
    assert!(update_rule_in_profile(&mut profile, &renamed, duplicate.clone()).is_err());
    assert_eq!(profile.per_file_settings.len(), 2);
    assert_eq!(
        profile.per_file_settings[0].pattern.pattern,
        duplicate.pattern
    );
    assert_eq!(
        profile.per_file_settings[1].pattern.pattern,
        renamed.pattern
    );
}

#[test]
fn texture_resize_ui_values_round_trip_through_profile_data() {
    let options = TextureResizeOptions {
        mode: 1,
        ratio: 4,
        min_width: 512,
        min_height: 256,
        ..TextureResizeOptions::default()
    };
    let variant = resize_variant(options).unwrap();
    assert_eq!(resize_options(&variant).unwrap(), options);
}

#[test]
fn job_operation_overlay_uses_typed_choices_and_preserves_rule_exceptions() {
    let mut profile = Profile::for_game(Game::Fnv);
    let interface_rule = profile
        .per_file_settings
        .iter()
        .find(|rule| rule.pattern.pattern == r"textures/interface/.*\.dds")
        .expect("FNV has a special interface texture rule");
    assert_eq!(interface_rule.tex_optimize, 0);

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
    assert!(!profile.bsa_remove_files);
    assert!(!profile.bsa_allow_compression);
    assert!(!profile.bsa_make_dummy_plugins);
    assert!(profile.bsa_make_overrides);
    assert_eq!(profile.bsa_max_size_mb, 1536);
    assert_eq!(profile.base_per_file_settings.tex_optimize, 2);
    assert!(profile.base_per_file_settings.tex.compress);
    assert!(!profile.base_per_file_settings.tex.mipmaps);
    assert!(profile.base_per_file_settings.nif.optimize);
    assert!(
        !profile
            .base_per_file_settings
            .nif
            .rename_referenced_textures
    );
    let interface_rule = profile
        .per_file_settings
        .iter()
        .find(|rule| rule.pattern.pattern == r"textures/interface/.*\.dds")
        .unwrap();
    assert_eq!(interface_rule.tex_optimize, 0);
    assert_eq!(interface_rule.tex.game, Game::Fo4);
    assert_eq!(interface_rule.nif.target_game, Game::Fo4);
    assert_eq!(interface_rule.hkx_target, Game::Fo4);
    assert!(
        profile
            .per_file_settings
            .iter()
            .all(|rule| rule.hkx_optimize == 2)
    );
    let meshes_rule = profile
        .per_file_settings
        .iter()
        .find(|rule| rule.pattern.pattern == "*.nif")
        .unwrap();
    let dds_rule = profile
        .per_file_settings
        .iter()
        .find(|rule| rule.pattern.pattern == "*.dds")
        .unwrap();
    assert_eq!(meshes_rule.nif_optimize, 0);
    assert_eq!(dds_rule.nif_optimize, 2);
}

#[test]
fn default_asset_operations_do_not_override_enabled_file_rules() {
    let mut profile = Profile::for_game(Game::Sse);
    let rule = FileRule {
        pattern: "textures/interface/*.dds".to_owned(),
        kind: FilePatternKind::Glob,
        ..FileRule::default()
    };
    add_rule_to_profile(&mut profile, rule.clone()).unwrap();
    profile.base_per_file_settings.tex_optimize = 0;
    profile
        .per_file_settings
        .iter_mut()
        .find(|settings| settings.pattern.pattern == rule.pattern)
        .unwrap()
        .tex_optimize = 2;

    let operations = operations_from_profile(&profile).unwrap();
    assert!(!operations.assets.contains(&AssetOperation::Textures));
    apply_profile_operations(&mut profile, Game::Sse, &operations).unwrap();

    assert_eq!(profile.base_per_file_settings.tex_optimize, 0);
    assert_eq!(
        profile
            .per_file_settings
            .iter()
            .find(|settings| settings.pattern.pattern == rule.pattern)
            .unwrap()
            .tex_optimize,
        2
    );
}

#[test]
fn application_directories_append_the_app_name_and_have_absolute_fallbacks() {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let base = std::env::temp_dir().join(format!(
        "cao-rust-settings-dir-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let directory = application_directory(Some(base.clone()), "config");
    assert_eq!(directory, base.join(APP_NAME));
    assert!(directory.is_dir());
    assert!(application_directory(None, "config").is_absolute());
    fs::remove_dir_all(base).unwrap();
}
