use super::*;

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
