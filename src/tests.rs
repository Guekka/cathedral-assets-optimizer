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

#[test]
fn classifies_supported_file_extensions_case_insensitively() {
    for (path, expected) in [
        (b"meshes/armor.NIF".as_slice(), Some(AssetKind::Mesh)),
        (b"textures/diffuse.DDS".as_slice(), Some(AssetKind::Texture)),
        (b"textures/legacy.TGA".as_slice(), Some(AssetKind::Texture)),
        (b"meshes/walk.HkX".as_slice(), Some(AssetKind::Animation)),
        (b"meshes/readme.txt".as_slice(), None),
        (b".nif".as_slice(), None),
    ] {
        assert_eq!(guess_file_type(path), expected);
    }
}

#[test]
fn no_optimize_returns_no_work_without_reading_texture_bytes() {
    let settings = RuntimeTextureSettings {
        game: u8::MAX,
        compress: false,
        mipmaps: false,
        resize_kind: u8::MAX,
        width: 0,
        height: 0,
        ratio: 0,
        min_width: 0,
        min_height: 0,
        landscape_textures: Vec::new(),
    };
    let (status, steps, output) =
        process_texture_data(Path::new("invalid.dds"), &[], &settings, 0).unwrap();
    assert_eq!(status, "no_work");
    assert!(steps.is_empty());
    assert!(output.is_empty());
}

#[test]
fn texture_processing_uses_bethutil_rust_api_directly() {
    let texture = bethutil::Texture::create(bethutil::TextureInfo::new(
        8,
        8,
        bethutil::Format::R8G8B8A8_UNORM,
    ))
    .expect("create DDS fixture");
    let input = texture.to_bytes().expect("serialize DDS fixture");
    let settings = RuntimeTextureSettings {
        game: 4,
        compress: true,
        mipmaps: true,
        resize_kind: 0,
        width: 0,
        height: 0,
        ratio: 0,
        min_width: 0,
        min_height: 0,
        landscape_textures: Vec::new(),
    };
    let (status, steps, output) =
        process_texture_data(Path::new("textures/test.dds"), &input, &settings, 2)
            .expect("texture optimization should succeed");
    assert_eq!(status, "processed");
    assert!(steps.contains("generate mipmaps"));
    assert!(!output.is_empty());
    assert_eq!(
        bethutil::Texture::from_bytes(&output).unwrap().mip_levels,
        4
    );
}

#[test]
fn mesh_backend_preserves_dry_run_and_no_work_modes() {
    let mut nif = NifFile::create(NifVersion::SKYRIM_SE);
    let bytes = nif
        .to_bytes(Some(SaveOptions {
            optimize: false,
            sort_blocks: true,
        }))
        .expect("serialize NIF fixture");
    let settings = RuntimeMeshSettings {
        target_game: 4,
        rename_referenced_textures: true,
        optimize: false,
        headpart_meshes: Vec::new(),
    };
    let (status, steps, output) =
        process_mesh_data(b"meshes/test.nif", &bytes, &settings, 1).expect("dry-run result");
    assert_eq!(status, b"dry_run");
    assert_eq!(steps, "rename textures tga -> dds");
    assert!(output.is_empty());

    let (status, steps, output) = process_mesh_data(b"", b"", &settings, 0).unwrap();
    assert_eq!(status, b"no_work_required");
    assert!(steps.is_empty());
    assert!(output.is_empty());
}

#[test]
fn mesh_backend_applies_skyrim_format_and_headpart_steps() {
    let mut nif = NifFile::create(NifVersion::SKYRIM_SE);
    let bytes = nif
        .to_bytes(Some(SaveOptions {
            optimize: false,
            sort_blocks: true,
        }))
        .expect("serialize NIF fixture");
    let settings = RuntimeMeshSettings {
        target_game: 3,
        rename_referenced_textures: false,
        optimize: false,
        headpart_meshes: vec!["actors/character/face.nif".to_owned()],
    };
    let (status, steps, output) = process_mesh_data(
        b"C:\\mods\\Meshes\\Actors\\Character\\Face.NIF",
        &bytes,
        &settings,
        2,
    )
    .expect("convert NIF fixture");
    assert_eq!(status, b"processed");
    assert_eq!(steps, "format: Skyrim LE, processing as headpart");
    let output = NifFile::load(std::io::Cursor::new(output), None).expect("load converted NIF");
    assert_eq!(output.version(), NifVersion::SKYRIM);
}

#[test]
fn animation_dry_run_detects_a_converter_without_reading_input() {
    let directory = TempDirectory::new("hkx-dry-run");
    let executable = if cfg!(unix) {
        "hkx32to64"
    } else {
        "hkx32to64.exe"
    };
    fs::write(directory.path().join(executable), b"not executed").expect("create converter marker");

    let (status, steps, output) = process_animation_data(
        Path::new("meshes/animation.hkx"),
        directory.path(),
        4,
        1,
        &[],
    )
    .expect("dry run only detects the converter");
    assert_eq!(status, "dry_run");
    assert_eq!(steps, "meshes/animation.hkx might be optimized");
    assert!(output.is_empty());
}

#[test]
fn bsa_cleanup_removes_case_insensitive_paths_and_creates_override_marker() {
    let directory = TempDirectory::new("bsa-finalize");
    let packed_file = directory.path().join("Textures/sub/Tree.DDS");
    fs::create_dir_all(packed_file.parent().expect("file parent"))
        .expect("create packed file parents");
    fs::write(&packed_file, b"packed").expect("create packed file");
    fs::write(directory.path().join("keep.txt"), b"keep").expect("create retained file");

    let removed = remove_packed_files(directory.path(), &[PathBuf::from("textures/SUB/tree.dds")])
        .expect("remove archive payload files");
    create_override(&directory.path().join("Textures.ba2")).expect("create override marker");

    assert_eq!(removed, 1);
    assert!(!packed_file.exists());
    assert!(!directory.path().join("Textures/sub").exists());
    assert!(!directory.path().join("Textures").exists());
    assert!(directory.path().join("keep.txt").exists());
    assert!(directory.path().join("Textures.override").exists());
}

#[test]
fn manager_converts_meshes_with_the_rust_cli_backend() {
    let directory = TempDirectory::new("manager-nif");
    let mesh_path = directory.path().join("meshes/model.nif");
    fs::create_dir_all(mesh_path.parent().expect("mesh parent")).expect("create mesh directory");
    let mut source_mesh = NifFile::create(NifVersion::SKYRIM_SE);
    fs::write(
        &mesh_path,
        source_mesh
            .to_bytes(Some(SaveOptions {
                optimize: false,
                sort_blocks: true,
            }))
            .expect("serialize input mesh"),
    )
    .expect("write input mesh");

    let mut profile = runtime_profile(0, 3, false, false, false);
    profile.per_file_settings[0].nif_optimize = 2;
    manager::run(directory.path().to_path_buf(), profile).expect("process mod directory");
    assert_eq!(
        NifFile::open(&mesh_path, None)
            .expect("read output mesh")
            .version(),
        NifVersion::SKYRIM
    );
}

#[test]
fn manager_extracts_ba2_archives_internally() {
    let directory = TempDirectory::new("extract");
    let archive_path = directory.path().join("main.ba2");
    let version = bethutil::bsa::ArchiveVersion::Fo4;
    let kind = bethutil::bsa::ArchiveType::Standard;
    let mut archive = bethutil::bsa::Archive::new(version, kind);
    archive
        .insert(
            b"meshes/extracted.txt",
            bethutil::bsa::ArchiveFile::from_contents(version, kind, b"from archive")
                .expect("build archive file"),
        )
        .expect("insert archive entry");
    archive
        .write_to_path(&archive_path)
        .expect("write input archive");

    manager::run(
        directory.path().to_path_buf(),
        runtime_profile(2, 5, false, false, false),
    )
    .expect("extract archive");
    assert_eq!(
        fs::read(directory.path().join("meshes/extracted.txt")).unwrap(),
        b"from archive"
    );
    assert!(!archive_path.exists());
}

#[test]
fn dry_run_does_not_rewrite_archive_when_target_version_differs() {
    let directory = TempDirectory::new("archive-dry-run");
    let archive_path = directory.path().join("legacy.bsa");
    let version = bethutil::bsa::ArchiveVersion::Tes4;
    let kind = bethutil::bsa::ArchiveType::Standard;
    let mut archive = bethutil::bsa::Archive::new(version, kind);
    archive
        .insert(
            b"readme.txt",
            bethutil::bsa::ArchiveFile::from_contents(version, kind, b"unchanged")
                .expect("build archive entry"),
        )
        .expect("insert archive entry");
    archive
        .write_to_path(&archive_path)
        .expect("write input archive");
    let original = fs::read(&archive_path).expect("read original archive");

    let mut profile = runtime_profile(0, 4, false, false, false);
    profile.dry_run = true;
    manager::run(archive_path.parent().unwrap().to_path_buf(), profile)
        .expect("run read-only archive preview");

    assert_eq!(fs::read(&archive_path).unwrap(), original);
    assert_eq!(
        bethutil::bsa::Archive::open(&archive_path)
            .unwrap()
            .version(),
        bethutil::bsa::ArchiveVersion::Tes4
    );
}

#[test]
fn file_preview_uses_the_first_matching_rule_and_does_not_write() {
    let directory = TempDirectory::new("rule-preview");
    let texture_path = directory.path().join("textures/landscape/preview.dds");
    fs::create_dir_all(texture_path.parent().unwrap()).unwrap();
    fs::write(
        &texture_path,
        b"not parsed because the rule disables texture work",
    )
    .unwrap();
    let original = fs::read(&texture_path).unwrap();

    let mut profile = runtime_profile(0, 4, false, false, false);
    let mut first = profile.per_file_settings[0].clone();
    first.pattern = "textures/landscape/*.dds".to_owned();
    first.tex_optimize = 0;
    let mut second = first.clone();
    second.pattern = "*.dds".to_owned();
    profile.per_file_settings = vec![first, second];

    let mut progress = Vec::new();
    let preview = manager::preview_job_with_progress(
        &[directory.path().to_path_buf()],
        &profile,
        None,
        |update| progress.push(update),
    )
    .expect("build file and processing preview");
    assert_eq!(preview.files.texture_files, 1);
    assert_eq!(preview.files.examples.len(), 1);
    assert_eq!(preview.files.examples[0].rule.number, Some(1));
    assert_eq!(
        preview.files.examples[0].rule.pattern,
        "textures/landscape/*.dds"
    );
    assert!(matches!(
        preview.files.examples[0].handling,
        manager::AssetHandling::Disabled
    ));
    assert!(progress.iter().any(|update| {
        update.current == 1
            && update.total == 1
            && update.path == texture_path.display().to_string()
    }));
    assert_eq!(fs::read(&texture_path).unwrap(), original);
}

#[test]
fn processing_preview_discloses_bsa_file_removal_without_creating_archive() {
    let directory = TempDirectory::new("bsa-preview");
    let mesh_path = directory.path().join("meshes/model.nif");
    fs::create_dir_all(mesh_path.parent().unwrap()).unwrap();
    fs::write(&mesh_path, b"mesh bytes").unwrap();
    let archive_path = directory.path().join(format!(
        "{}.bsa",
        directory.path().file_name().unwrap().to_string_lossy()
    ));

    let profile = runtime_profile(1, 4, true, true, true);
    let preview = manager::preview_job(&[directory.path().to_path_buf()], &profile, None)
        .expect("build archive creation preview");

    assert!(
        preview
            .processing
            .side_effects
            .iter()
            .any(|effect| effect.kind == manager::SideEffectKind::RemovePackedLooseFiles)
    );
    assert!(
        preview
            .processing
            .side_effects
            .iter()
            .any(|effect| effect.kind == manager::SideEffectKind::CreateArchives)
    );
    assert!(mesh_path.exists());
    assert!(!archive_path.exists());
}

#[test]
fn archive_size_override_previews_and_dry_run_never_renames_oversized_archives() {
    const MEBIBYTE: usize = 1024 * 1024;
    let directory = TempDirectory::new("archive-size-override");
    let archive_path = directory.path().join("oversized.bsa");
    let rejected_path = directory.path().join("oversized.bsa.caobad");
    fs::write(&archive_path, vec![0_u8; MEBIBYTE + 1]).unwrap();

    let mut profile = runtime_profile(0, 4, false, false, false);
    profile.bsa_max_size_mb = 1;

    let preview = manager::preview_job(&[directory.path().to_path_buf()], &profile, None)
        .expect("preview the size override");
    assert!(
        preview
            .processing
            .actions
            .iter()
            .any(|action| { action.kind == manager::PlannedActionKind::RenameOversizeArchive })
    );
    assert!(archive_path.exists());
    assert!(!rejected_path.exists());

    profile.dry_run = true;
    let report = manager::run_job(
        &[directory.path().to_path_buf()],
        profile.clone(),
        None,
        |_| {},
    )
    .expect("dry run the size override");
    assert_eq!(report.planned, 1);
    assert!(archive_path.exists());
    assert!(!rejected_path.exists());

    profile.dry_run = false;
    let report = manager::run_job(&[directory.path().to_path_buf()], profile, None, |_| {})
        .expect("apply the size override");
    assert_eq!(report.completed, 1);
    assert!(!archive_path.exists());
    assert!(rejected_path.exists());
}

#[test]
fn quick_archive_tasks_do_not_run_asset_optimization() {
    let extract_dir = TempDirectory::new("quick-extract-task");
    let archive_path = extract_dir.path().join("quick.bsa");
    let broken_mesh = extract_dir.path().join("meshes/broken.nif");
    fs::create_dir_all(broken_mesh.parent().unwrap()).unwrap();
    fs::write(&broken_mesh, b"not a mesh").unwrap();
    let version = bethutil::bsa::ArchiveVersion::Tes5;
    let kind = bethutil::bsa::ArchiveType::Standard;
    let mut archive = bethutil::bsa::Archive::new(version, kind);
    archive
        .insert(
            b"readme.txt",
            bethutil::bsa::ArchiveFile::from_contents(version, kind, b"archive member")
                .expect("build archive member"),
        )
        .expect("insert archive member");
    archive.write_to_path(&archive_path).expect("write archive");

    let extract_operations = crate::profile::quick_task_operations(
        crate::profile::Game::Sse,
        crate::profile::QuickTask::ExtractBsa,
        false,
        true,
    )
    .expect("build quick extraction operations");
    let extract_profile = crate::profile::runtime_profile_for_quick_task(
        crate::profile::Game::Sse,
        extract_operations,
    )
    .expect("build quick extraction profile");
    let extract_report = manager::run_job(
        &[extract_dir.path().to_path_buf()],
        extract_profile,
        Some(crate::profile::QuickTask::ExtractBsa),
        |_| {},
    )
    .expect("preview quick extraction");
    assert_eq!(extract_report.planned, 1);
    assert_eq!(extract_report.failed, 0);
    assert!(archive_path.exists());
    assert!(broken_mesh.exists());

    let create_dir = TempDirectory::new("quick-create-task");
    let create_mesh = create_dir.path().join("meshes/broken.nif");
    fs::create_dir_all(create_mesh.parent().unwrap()).unwrap();
    fs::write(&create_mesh, b"not a mesh").unwrap();
    let create_operations = crate::profile::quick_task_operations(
        crate::profile::Game::Sse,
        crate::profile::QuickTask::CreateBsa,
        false,
        true,
    )
    .expect("build quick creation operations");
    let create_profile = crate::profile::runtime_profile_for_quick_task(
        crate::profile::Game::Sse,
        create_operations,
    )
    .expect("build quick creation profile");
    let create_report = manager::run_job(
        &[create_dir.path().to_path_buf()],
        create_profile,
        Some(crate::profile::QuickTask::CreateBsa),
        |_| {},
    )
    .expect("preview quick archive creation");
    assert_eq!(create_report.failed, 0);
    assert!(create_report.planned > 0);
    assert!(create_mesh.exists());
    assert_eq!(fs::read_dir(create_dir.path()).unwrap().count(), 1);
}

#[test]
fn file_preview_uses_the_same_pack_filter_as_archive_creation() {
    let directory = TempDirectory::new("pack-rule-preview");
    let included_mesh = directory.path().join("meshes/include.nif");
    let excluded_mesh = directory.path().join("meshes/exclude.nif");
    fs::create_dir_all(included_mesh.parent().unwrap()).unwrap();
    fs::write(&included_mesh, b"mesh").unwrap();
    fs::write(&excluded_mesh, b"mesh").unwrap();

    let mut profile = runtime_profile(1, 4, false, false, false);
    let mut excluded = profile.per_file_settings[0].clone();
    excluded.pattern = "meshes/exclude.nif".to_owned();
    excluded.pack = false;
    let mut fallback = profile.per_file_settings[0].clone();
    fallback.pattern = "*".to_owned();
    fallback.pack = true;
    profile.per_file_settings = vec![excluded, fallback];

    let preview = manager::preview_job(&[directory.path().to_path_buf()], &profile, None)
        .expect("build archive inclusion preview");
    let included = preview
        .files
        .examples
        .iter()
        .find(|entry| entry.path == "meshes/include.nif")
        .expect("included mesh sample");
    let excluded = preview
        .files
        .examples
        .iter()
        .find(|entry| entry.path == "meshes/exclude.nif")
        .expect("excluded mesh sample");
    assert_eq!(
        included.pack_selection,
        Some(manager::PackSelection::Selected)
    );
    assert_eq!(
        excluded.pack_selection,
        Some(manager::PackSelection::NotSelected)
    );
    assert_eq!(excluded.rule.number, Some(1));
}

#[test]
fn archive_extraction_preview_and_report_disclose_preserved_files_and_deleted_archive() {
    let directory = TempDirectory::new("extract-preview");
    let archive_path = directory.path().join("main.ba2");
    let existing_path = directory.path().join("meshes/model.nif");
    fs::create_dir_all(existing_path.parent().unwrap()).unwrap();
    fs::write(&existing_path, b"keep existing loose file").unwrap();
    let version = bethutil::bsa::ArchiveVersion::Fo4;
    let kind = bethutil::bsa::ArchiveType::Standard;
    let mut archive = bethutil::bsa::Archive::new(version, kind);
    archive
        .insert(
            b"meshes/model.nif",
            bethutil::bsa::ArchiveFile::from_contents(version, kind, b"archive mesh")
                .expect("build archive member"),
        )
        .expect("insert archive member");
    archive.write_to_path(&archive_path).expect("write archive");

    let profile = runtime_profile(2, 5, false, false, false);
    let preview = manager::preview_job(&[directory.path().to_path_buf()], &profile, None)
        .expect("preview extraction job");
    assert!(
        preview
            .processing
            .side_effects
            .iter()
            .any(|effect| effect.kind == manager::SideEffectKind::RemoveExtractedArchives)
    );
    assert!(preview.processing.side_effects.iter().any(|effect| {
        effect.kind == manager::SideEffectKind::PreserveExistingFiles && effect.count == Some(1)
    }));
    assert!(archive_path.exists());

    let mut events = Vec::new();
    let report = manager::run_job(&[directory.path().to_path_buf()], profile, None, |event| {
        events.push(event)
    })
    .expect("run extraction job");
    assert_eq!(report.completed, 1);
    assert_eq!(report.skipped, 2);
    assert_eq!(report.failed, 0);
    assert!(!archive_path.exists());
    assert_eq!(
        fs::read(&existing_path).unwrap(),
        b"keep existing loose file"
    );
    assert!(events.iter().any(|event| matches!(
        event,
        manager::RunEvent::BatchOutcome {
            status: manager::WorkStatus::Skipped,
            count: 1,
            ..
        }
    )));
}

#[test]
fn gui_run_report_counts_skips_and_emits_typed_progress() {
    let directory = TempDirectory::new("run-report");
    fs::write(directory.path().join("readme.txt"), b"not a CAO asset").unwrap();
    let mut events = Vec::new();

    let report = manager::run_job(
        &[directory.path().to_path_buf()],
        runtime_profile(0, 4, false, false, false),
        None,
        |event| events.push(event),
    )
    .expect("run selected mod folder");

    assert_eq!(report.completed, 0);
    assert_eq!(report.skipped, 1);
    assert_eq!(report.failed, 0);
    assert!(events.iter().any(|event| matches!(
        event,
        manager::RunEvent::Progress {
            stage: manager::RunStage::Processing,
            total: Some(1),
            ..
        }
    )));
    assert!(events.iter().any(|event| matches!(
        event,
        manager::RunEvent::ItemFinished(outcome)
            if outcome.status == manager::WorkStatus::Skipped
    )));
}

#[test]
fn cancelled_gui_run_returns_partial_results_without_starting_more_work() {
    let directory = TempDirectory::new("cancel-run");
    fs::write(directory.path().join("readme.txt"), b"not a CAO asset").unwrap();
    let cancellation = Arc::new(AtomicBool::new(true));
    let mut events = Vec::new();

    let report = manager::run_job_cancellable(
        &[directory.path().to_path_buf()],
        runtime_profile(0, 4, false, false, false),
        None,
        cancellation,
        |event| events.push(event),
    )
    .expect("cancel the run before work starts");

    assert!(report.cancelled);
    assert_eq!(report.completed, 0);
    assert_eq!(report.skipped, 0);
    assert!(events.iter().any(|event| matches!(
        event,
        manager::RunEvent::StageChanged {
            stage: manager::RunStage::Cancelled,
            ..
        }
    )));
}

#[test]
fn manager_packs_and_removes_selected_loose_files() {
    let directory = TempDirectory::new("pack");
    let mesh_path = directory.path().join("meshes/model.nif");
    fs::create_dir_all(mesh_path.parent().unwrap()).expect("create mesh directory");
    fs::write(&mesh_path, b"mesh bytes").expect("write mesh");

    manager::run(
        directory.path().to_path_buf(),
        runtime_profile(1, 4, true, true, true),
    )
    .expect("pack mod directory");
    assert!(!mesh_path.exists());
    assert!(!directory.path().join("meshes").exists());
    assert!(
        directory
            .path()
            .join(format!(
                "{}.bsa",
                directory.path().file_name().unwrap().to_string_lossy()
            ))
            .exists()
    );
    assert!(
        directory
            .path()
            .join(format!(
                "{}.override",
                directory.path().file_name().unwrap().to_string_lossy()
            ))
            .exists()
    );
    let dummy_plugin = directory.path().join(format!(
        "{}.esp",
        directory.path().file_name().unwrap().to_string_lossy()
    ));
    assert_eq!(
        fs::read(dummy_plugin).expect("Bethutil policy creates a dummy plugin"),
        bethutil::bsa::Settings::for_game(bethutil::Game::Sse)
            .dummy_plugin
            .unwrap()
    );
}

#[test]
fn game_codes_match_the_persisted_profile_format() {
    assert_eq!(game_from_code(3), Some(bethutil::Game::Sle));
    assert_eq!(game_from_code(4), Some(bethutil::Game::Sse));
    assert_eq!(game_from_code(u8::MAX), None);
}
