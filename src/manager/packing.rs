use super::*;

pub(super) fn pack_directory(
    root: &Path,
    profile: &RuntimeProfile,
    bsa_settings: &BsaSettings,
    rules: &[CompiledRule],
    cancellation: &AtomicBool,
    report: &mut RunReport,
    observer: &mut dyn FnMut(RunEvent),
) -> Result<(), String> {
    let packer = Packer::new(pack_settings(root, profile, bsa_settings, rules))
        .map_err(|error| error.to_string())?;
    for (archive_index, archive) in packer.enumerate() {
        if cancellation.load(Ordering::Acquire) {
            break;
        }
        let archive = archive.map_err(|error| error.to_string())?;
        let archive_path = find_archive_name(root, bsa_settings, archive.archive_type())
            .ok_or_else(|| "no unique archive name is available".to_owned())?;
        observer(RunEvent::Progress {
            mod_path: root.display().to_string(),
            stage: RunStage::Packing,
            current: archive_index + 1,
            total: None,
            path: Some(archive_path.display().to_string()),
        });
        archive
            .write_to_path(&archive_path)
            .map_err(|error| error.to_string())?;
        let written = match Archive::open(&archive_path) {
            Ok(written) => written,
            Err(error) => {
                let cleanup = match fs::remove_file(&archive_path) {
                    Ok(()) => "the rejected archive was removed".to_owned(),
                    Err(cleanup_error) if cleanup_error.kind() == io::ErrorKind::NotFound => {
                        "the rejected archive was already absent".to_owned()
                    }
                    Err(cleanup_error) => {
                        format!("the rejected archive could not be removed: {cleanup_error}")
                    }
                };
                record_outcome(
                    report,
                    observer,
                    RunItemOutcome {
                        path: archive_path.display().to_string(),
                        kind: WorkItemKind::ArchiveCreation,
                        status: WorkStatus::Failed,
                        message: Some(format!(
                            "archive verification failed: {error}; {cleanup}; original loose files were kept"
                        )),
                    },
                );
                continue;
            }
        };
        if profile.bsa_remove_files {
            let paths = written
                .files()
                .map(|path| PathBuf::from(String::from_utf8_lossy(path).replace('\\', "/")))
                .collect::<Vec<_>>();
            drop(written);
            let removed =
                crate::remove_packed_files(root, &paths).map_err(|error| error.to_string())?;
            log(
                0,
                &format!(
                    "Attempted to remove {} files, {removed} were removed",
                    paths.len()
                ),
            );
            if !paths.is_empty() {
                record_outcome(
                    report,
                    observer,
                    RunItemOutcome {
                        path: archive_path.display().to_string(),
                        kind: WorkItemKind::ArchiveCreation,
                        status: if removed == paths.len() {
                            WorkStatus::Completed
                        } else {
                            WorkStatus::Failed
                        },
                        message: Some(format!(
                            "removed {removed} of {} packed loose files",
                            paths.len()
                        )),
                    },
                );
            }
        }
        if profile.bsa_make_overrides {
            crate::create_override(&archive_path).map_err(|error| error.to_string())?;
        }
        record_outcome(
            report,
            observer,
            RunItemOutcome {
                path: archive_path.display().to_string(),
                kind: WorkItemKind::ArchiveCreation,
                status: WorkStatus::Completed,
                message: Some("archive created and verified".to_owned()),
            },
        );
    }
    if cancellation.load(Ordering::Acquire) {
        return Ok(());
    }
    if profile.bsa_make_dummy_plugins {
        remake_dummy_plugins(root, bsa_settings);
        let missing_plugin = bsa_settings.dummy_plugin.as_ref().and_then(|_| {
            list_archives(root, bsa_settings)
                .into_iter()
                .find(|archive| {
                    let associated = plugins_loading_archive(archive, bsa_settings);
                    !associated.is_empty() && associated.iter().all(|plugin| !plugin.exists())
                })
        });
        let outcome = if bsa_settings.dummy_plugin.is_none() {
            RunItemOutcome {
                path: root.display().to_string(),
                kind: WorkItemKind::ArchiveCreation,
                status: WorkStatus::Skipped,
                message: Some("the selected game does not use a dummy plugin".to_owned()),
            }
        } else if let Some(archive) = missing_plugin {
            RunItemOutcome {
                path: archive.display().to_string(),
                kind: WorkItemKind::ArchiveCreation,
                status: WorkStatus::Failed,
                message: Some(
                    "dummy plugin required to load this archive was not created".to_owned(),
                ),
            }
        } else {
            RunItemOutcome {
                path: root.display().to_string(),
                kind: WorkItemKind::ArchiveCreation,
                status: WorkStatus::Completed,
                message: Some("dummy plugin cleanup/creation policy completed".to_owned()),
            }
        };
        record_outcome(report, observer, outcome);
    }
    Ok(())
}

pub(super) fn unpack_directory(
    root: &Path,
    bsa_settings: &BsaSettings,
    cancellation: &AtomicBool,
    report: &mut RunReport,
    observer: &mut dyn FnMut(RunEvent),
) -> Result<usize, String> {
    let archives = list_archives(root, bsa_settings);
    if archives.is_empty() {
        log(0, "No archives found to extract");
        return Ok(0);
    }
    let mut extracted = 0;
    let total = archives.len();
    for (index, archive_path) in archives.into_iter().enumerate() {
        if cancellation.load(Ordering::Acquire) {
            break;
        }
        observer(RunEvent::Progress {
            mod_path: root.display().to_string(),
            stage: RunStage::Extracting,
            current: index + 1,
            total: Some(total),
            path: Some(archive_path.display().to_string()),
        });
        let result = bethutil::bsa::unpack_with_report(UnpackSettings {
            archive_path: archive_path.clone(),
            extract_to_dir: None,
            remove_archive: true,
            overwrite_existing: false,
        });
        match result {
            Ok(unpack_report) => {
                extracted += 1;
                if unpack_report.skipped_existing_files > 0 {
                    let count = unpack_report.skipped_existing_files;
                    report.record_batch(WorkStatus::Skipped, count);
                    observer(RunEvent::BatchOutcome {
                        path: archive_path.display().to_string(),
                        kind: WorkItemKind::ArchiveExtraction,
                        status: WorkStatus::Skipped,
                        count,
                        message: format!("preserved {count} existing loose file(s)"),
                    });
                }
                record_outcome(
                    report,
                    observer,
                    RunItemOutcome {
                        path: archive_path.display().to_string(),
                        kind: WorkItemKind::ArchiveExtraction,
                        status: WorkStatus::Completed,
                        message: Some(format!(
                            "extracted {} file(s), skipped {} existing file(s), source archive {}",
                            unpack_report.extracted_files,
                            unpack_report.skipped_existing_files,
                            if unpack_report.archive_removed {
                                "removed"
                            } else {
                                "kept"
                            }
                        )),
                    },
                );
            }
            Err(error) => record_outcome(
                report,
                observer,
                RunItemOutcome {
                    path: archive_path.display().to_string(),
                    kind: WorkItemKind::ArchiveExtraction,
                    status: WorkStatus::Failed,
                    message: Some(error.to_string()),
                },
            ),
        }
    }
    Ok(extracted)
}
