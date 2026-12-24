use std::fs;

use serde_json::Value;

use super::operations::{
    apply_profile_operations, quick_task_operations, resize_options, resize_variant,
};
use super::rules::{
    add_rule_to_profile, add_rule_to_profile_with_source, delete_rule_from_profile,
    move_rule_in_profile, update_rule_in_profile,
};
use super::settings::{
    APP_NAME, application_directory, default_settings, load_profile_file, settings_from_file,
    settings_from_file_checked, write_settings_file,
};
use super::{
    ArchiveJobOperation, AssetOperation, FilePatternKind, FileRule, Game, GuiTheme, JobOperations,
    OptimizationLevel, OptimizationMode, Pattern, Profile, ProfileFile, QuickTask, ResizeVariant,
    RuleMove, RunContext, SCHEMA_VERSION, TextureResizeOptions, Workspace, make_file_rule,
    runtime_profile_from_file,
};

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
    assert_eq!(
        profile.per_file_settings[1].pattern.pattern_type,
        FilePatternKind::RegularExpression
    );
    assert!(matches!(
        profile.per_file_settings[3].tex.resize,
        ResizeVariant::Target {
            width: 2048,
            height: 2048
        }
    ));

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
fn canonical_settings_round_trip_shared_context() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("settings.json");
    let mut settings = default_settings();
    settings.run_context = RunContext {
        input_path: "shared-folder".into(),
        optimization_mode: OptimizationMode::SeveralMods,
        dry_run: true,
    };
    settings.gui.workspace = Workspace::Customize;
    settings.gui.quick_target_game = Game::Sle;
    write_settings_file(&path, &settings).unwrap();

    let loaded = settings_from_file(&path);
    assert_eq!(loaded.gui.gui_theme, GuiTheme::Dark);
    assert_eq!(loaded.gui.workspace, Workspace::Customize);
    assert_eq!(loaded.gui.quick_target_game, Game::Sle);
    assert_eq!(loaded.run_context.input_path, "shared-folder");
    assert_eq!(
        loaded.run_context.optimization_mode,
        OptimizationMode::SeveralMods
    );
    assert!(loaded.run_context.dry_run);
    let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["run_context"]["input_path"], "shared-folder");
    assert!(saved["profiles"][0][1].get("input_path").is_none());
    assert_eq!(saved["gui"]["workspace"], "customize");
    let mut unknown = saved;
    unknown["unexpected"] = serde_json::json!(true);
    fs::write(&path, serde_json::to_vec(&unknown).unwrap()).unwrap();
    assert!(settings_from_file_checked(&path).is_err());

    fs::write(&path, b"{").unwrap();
    assert_eq!(settings_from_file(&path).profiles_[0].0, "FNV");
}

#[test]
fn rule_edits_preserve_order_and_settings() {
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
    assert!(matches!(
        profile.per_file_settings[1].tex.resize,
        ResizeVariant::Target {
            width: 1024,
            height: 512
        }
    ));
    assert!(resize_options(&profile.per_file_settings[1].tex.resize).is_ok());
    delete_rule_from_profile(&mut profile, &narrow).unwrap();
    assert_eq!(profile.per_file_settings[0].pattern.pattern, "*.renamed");

    let stored = profile.per_file_settings[0].pattern.clone();
    let round_trip: Pattern =
        serde_json::from_value(serde_json::to_value(&stored).unwrap()).unwrap();
    assert_eq!(round_trip.pattern, stored.pattern);
    profile.base_per_file_settings.pattern.pattern = "[".into();
    profile.base_per_file_settings.pattern.pattern_type = FilePatternKind::RegularExpression;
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
    assert_eq!(interface.tex_optimize, OptimizationLevel::Disabled);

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
    assert!(
        std::iter::once(&profile.base_per_file_settings)
            .chain(profile.per_file_settings.iter())
            .all(|settings| settings.tex.game == Game::Fo4
                && settings.nif.target_game == Game::Fo4
                && settings.hkx_target == Game::Fo4)
    );
    assert_eq!(profile.bsa_operation, ArchiveJobOperation::Create);
    assert_eq!(
        profile.base_per_file_settings.tex_optimize,
        OptimizationLevel::Optimize
    );
    let runtime = profile
        .into_runtime(OptimizationMode::SingleMod, false)
        .unwrap();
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
fn canonical_json_rejects_unknown_fields_bad_schema_and_invalid_resize() {
    let file = ProfileFile {
        schema_version: SCHEMA_VERSION,
        profile: Profile::for_game(Game::Sse),
        run_context: RunContext::default(),
    };
    let mut value = serde_json::to_value(&file).unwrap();
    value["profile"]["unknown"] = serde_json::json!(true);
    assert!(serde_json::from_value::<ProfileFile>(value).is_err());

    let file = ProfileFile {
        schema_version: SCHEMA_VERSION + 1,
        ..file
    };
    let temporary = tempfile::NamedTempFile::new().unwrap();
    fs::write(temporary.path(), serde_json::to_vec(&file).unwrap()).unwrap();
    assert!(
        load_profile_file(temporary.path())
            .unwrap_err()
            .contains("schema version")
    );

    let mut profile = Profile::for_game(Game::Sse);
    profile.base_per_file_settings.tex.resize = ResizeVariant::Ratio {
        ratio: 0,
        min_width: 256,
        min_height: 256,
    };
    assert!(profile.validate().is_err());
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

    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("profile.json");
    let file = ProfileFile {
        schema_version: SCHEMA_VERSION,
        profile: Profile::for_game(Game::Sse),
        run_context: RunContext {
            dry_run: true,
            ..RunContext::default()
        },
    };
    fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
    assert!(load_profile_file(&path).unwrap().run_context.dry_run);
    assert!(runtime_profile_from_file(&path).unwrap().1.dry_run);

    let settings = tempfile::tempdir().unwrap();
    let directory = application_directory(Some(settings.path().to_path_buf()), "config");
    assert_eq!(directory, settings.path().join(APP_NAME));
}
