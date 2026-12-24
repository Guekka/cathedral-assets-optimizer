use super::*;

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
