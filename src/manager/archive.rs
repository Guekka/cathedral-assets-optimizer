use super::*;

fn mark_bad_archive(path: &Path) -> Result<PathBuf, String> {
    let mut bad_name = path.file_name().unwrap_or_default().to_os_string();
    bad_name.push(".caobad");
    let bad_path = path.with_file_name(bad_name);
    log(
        1,
        &format!("Archive {} is too large; renaming it", path.display()),
    );
    fs::rename(path, &bad_path)
        .map(|()| bad_path.clone())
        .map_err(|error| {
            format!(
                "failed to rename archive to {}: {error}",
                bad_path.display()
            )
        })
}

pub(super) fn write_archive_atomic(archive: &Archive, path: &Path) -> Result<(), String> {
    static NEXT_TEMP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let suffix = format!(
        "{}.{}",
        std::process::id(),
        NEXT_TEMP.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let mut temp = path.file_name().unwrap_or_default().to_os_string();
    temp.push(format!(".tmp.{suffix}"));
    let temp_path = path.with_file_name(temp);
    let _ = fs::remove_file(&temp_path);
    archive
        .write_to_path(&temp_path)
        .map_err(|error| error.to_string())?;
    if let Err(error) = Archive::open(&temp_path) {
        let cleanup = match fs::remove_file(&temp_path) {
            Ok(()) => "the rejected temporary archive was removed".to_owned(),
            Err(cleanup_error) if cleanup_error.kind() == io::ErrorKind::NotFound => {
                "the rejected temporary archive was already absent".to_owned()
            }
            Err(cleanup_error) => {
                format!("the rejected temporary archive could not be removed: {cleanup_error}")
            }
        };
        return Err(format!(
            "archive verification failed: {error}; {cleanup}; the source archive was kept"
        ));
    }
    #[cfg(windows)]
    if path.exists() {
        let mut backup = path.file_name().unwrap_or_default().to_os_string();
        backup.push(format!(".bak.{suffix}"));
        let backup_path = path.with_file_name(backup);
        fs::rename(path, &backup_path).map_err(|error| error.to_string())?;
        if let Err(error) = fs::rename(&temp_path, path) {
            let restore = fs::rename(&backup_path, path);
            return Err(match restore {
                Ok(()) => format!("failed to publish verified archive: {error}"),
                Err(restore_error) => format!(
                    "failed to publish verified archive ({error}) and restore source ({restore_error}); backup remains at {}",
                    backup_path.display()
                ),
            });
        }
        fs::remove_file(&backup_path).map_err(|error| error.to_string())?;
        return Ok(());
    }
    fs::rename(&temp_path, path).map_err(|error| error.to_string())
}

pub(super) fn process_archive(
    archive_path: &Path,
    profile: &RuntimeProfile,
    bsa_settings: &BsaSettings,
    rules: &[CompiledRule],
) -> RunItemOutcome {
    let path = archive_path.display().to_string();
    let kind = WorkItemKind::Archive;
    let metadata = match fs::metadata(archive_path) {
        Ok(metadata) => metadata,
        Err(error) => {
            return RunItemOutcome {
                path,
                kind,
                status: WorkStatus::Failed,
                message: Some(format!("failed to inspect archive: {error}")),
            };
        }
    };
    if metadata.len() > bsa_settings.max_size {
        if profile.dry_run {
            let mut bad_name = archive_path.file_name().unwrap_or_default().to_os_string();
            bad_name.push(".caobad");
            let bad_path = archive_path.with_file_name(bad_name);
            return RunItemOutcome {
                path,
                kind,
                status: WorkStatus::Planned,
                message: Some(format!(
                    "would rename oversized archive to {}; no files were changed",
                    bad_path.display()
                )),
            };
        }
        return match mark_bad_archive(archive_path) {
            Ok(path) => RunItemOutcome {
                path: path.display().to_string(),
                kind,
                status: WorkStatus::Completed,
                message: Some("oversized archive renamed with .caobad suffix".to_owned()),
            },
            Err(error) => RunItemOutcome {
                path,
                kind,
                status: WorkStatus::Failed,
                message: Some(error),
            },
        };
    }
    let mut archive = match Archive::open(archive_path) {
        Ok(archive) => archive,
        Err(error) => {
            return RunItemOutcome {
                path,
                kind,
                status: WorkStatus::Failed,
                message: Some(format!("failed to read archive: {error}")),
            };
        }
    };
    let original_version = archive.version();
    let mut processed_assets = 0;
    let mut planned_assets = 0;
    let mut failed_assets = 0;
    let transformed =
        archive.transform_files(bsa_settings.version, |entry| -> Result<bool, String> {
            let relative = PathBuf::from(String::from_utf8_lossy(entry.path()).replace('\\', "/"));
            let bytes = entry.file().contents().map_err(|error| error.to_string())?;
            match process_asset(
                &relative,
                &bytes,
                settings_for(rules, &relative).expect("run config has a base per-file rule"),
                profile.dry_run,
            ) {
                Ok(AssetResult::Processed { output, .. }) if !profile.dry_run => {
                    entry
                        .file_mut()
                        .replace_contents(&output)
                        .map_err(|error| error.to_string())?;
                    processed_assets += 1;
                    Ok(true)
                }
                Ok(AssetResult::Planned { .. }) => {
                    planned_assets += 1;
                    Ok(false)
                }
                Ok(_) => Ok(false),
                Err(error) => {
                    failed_assets += 1;
                    log(
                        1,
                        &format!("Failed to process {}: {error}", relative.display()),
                    );
                    Ok(false)
                }
            }
        });
    let summary = match transformed {
        Ok(summary) => summary,
        Err(TransformError::Archive(error)) => {
            return RunItemOutcome {
                path,
                kind,
                status: WorkStatus::Failed,
                message: Some(format!("failed to transform archive: {error}")),
            };
        }
        Err(TransformError::Callback(error)) => {
            return RunItemOutcome {
                path,
                kind,
                status: WorkStatus::Failed,
                message: Some(format!("failed to transform archive: {error}")),
            };
        }
    };
    if summary.file_size > bsa_settings.max_size {
        return RunItemOutcome {
            path,
            kind,
            status: WorkStatus::Skipped,
            message: Some("transformed archive would exceed the game size limit".to_owned()),
        };
    }
    let changed = summary.files_changed || summary.version != original_version;
    if failed_assets > 0 && !profile.dry_run {
        return RunItemOutcome {
            path,
            kind,
            status: WorkStatus::Failed,
            message: Some(format!(
                "archive was not changed because {failed_assets} member(s) failed"
            )),
        };
    }
    if profile.dry_run {
        return if planned_assets > 0 || changed {
            RunItemOutcome {
                path,
                kind,
                status: WorkStatus::Planned,
                message: Some(format!(
                    "would update {planned_assets} asset(s) and convert archive format if needed"
                )),
            }
        } else if failed_assets > 0 {
            RunItemOutcome {
                path,
                kind,
                status: WorkStatus::Failed,
                message: Some(format!(
                    "{failed_assets} archive member(s) failed to preview"
                )),
            }
        } else {
            RunItemOutcome {
                path,
                kind,
                status: WorkStatus::Skipped,
                message: Some("no archive changes required".to_owned()),
            }
        };
    }

    if changed {
        let mut output_path = archive_path.to_path_buf();
        output_path.set_extension(bsa_settings.extension.trim_start_matches('.'));
        if let Err(error) = write_archive_atomic(&archive, &output_path) {
            return RunItemOutcome {
                path,
                kind,
                status: WorkStatus::Failed,
                message: Some(format!(
                    "failed to write {}: {error}",
                    output_path.display()
                )),
            };
        }
        if output_path != archive_path
            && let Err(error) = fs::remove_file(archive_path)
        {
            return RunItemOutcome {
                path,
                kind,
                status: WorkStatus::Failed,
                message: Some(format!(
                    "wrote converted archive but could not remove original: {error}"
                )),
            };
        }
    }
    if changed {
        RunItemOutcome {
            path,
            kind,
            status: WorkStatus::Completed,
            message: Some(format!(
                "updated {processed_assets} asset(s) and/or archive format"
            )),
        }
    } else {
        RunItemOutcome {
            path,
            kind,
            status: WorkStatus::Skipped,
            message: Some("no archive changes required".to_owned()),
        }
    }
}

pub(super) fn process_loose_file(
    root: &Path,
    path: &Path,
    rules: &[CompiledRule],
    dry_run: bool,
) -> RunItemOutcome {
    let relative = relative_path(root, path);
    let item_kind = crate::guess_file_type(&path_bytes(&relative))
        .map_or(WorkItemKind::OtherFile, WorkItemKind::Asset);
    let content = match fs::read(path) {
        Ok(content) => content,
        Err(error) => {
            return RunItemOutcome {
                path: relative.display().to_string(),
                kind: item_kind,
                status: WorkStatus::Failed,
                message: Some(format!("failed to read file: {error}")),
            };
        }
    };
    let settings = settings_for(rules, &relative).expect("run config has a base per-file rule");
    match process_asset(&relative, &content, settings, dry_run) {
        Ok(AssetResult::Processed {
            output,
            description,
            ..
        }) if !dry_run => match fs::write(path, output) {
            Ok(()) => RunItemOutcome {
                path: relative.display().to_string(),
                kind: item_kind,
                status: WorkStatus::Completed,
                message: Some(format!("processed: {description}")),
            },
            Err(error) => RunItemOutcome {
                path: relative.display().to_string(),
                kind: item_kind,
                status: WorkStatus::Failed,
                message: Some(format!("failed to write file: {error}")),
            },
        },
        Ok(AssetResult::Planned { description, .. }) => RunItemOutcome {
            path: relative.display().to_string(),
            kind: item_kind,
            status: WorkStatus::Planned,
            message: Some(format!("would process: {description}")),
        },
        Ok(AssetResult::NoWork) => RunItemOutcome {
            path: relative.display().to_string(),
            kind: item_kind,
            status: WorkStatus::Skipped,
            message: Some("no work required".to_owned()),
        },
        Ok(AssetResult::Skipped) => RunItemOutcome {
            path: relative.display().to_string(),
            kind: item_kind,
            status: WorkStatus::Skipped,
            message: Some("no selected operation applies".to_owned()),
        },
        Ok(AssetResult::Processed { description, .. }) => RunItemOutcome {
            path: relative.display().to_string(),
            kind: item_kind,
            status: WorkStatus::Planned,
            message: Some(format!("would process: {description}")),
        },
        Err(error) => RunItemOutcome {
            path: relative.display().to_string(),
            kind: item_kind,
            status: WorkStatus::Failed,
            message: Some(format!("failed to process: {error}")),
        },
    }
}

pub(super) fn pack_settings(
    root: &Path,
    profile: &RuntimeProfile,
    bsa_settings: &BsaSettings,
    rules: &[CompiledRule],
) -> PackSettings {
    let filter_rules = rules.to_vec();
    PackSettings {
        input_dir: root.to_path_buf(),
        version: bsa_settings.version,
        max_size: bsa_settings.max_size,
        has_texture_archive: bsa_settings.has_texture_version,
        compress: profile.bsa_allow_compression,
        standard_files: bsa_settings.standard_files.clone(),
        texture_files: bsa_settings.texture_files.clone(),
        incompressible_files: bsa_settings.incompressible_files.clone(),
        file_filter: Some(Box::new(move |path| {
            settings_for(&filter_rules, path).is_none_or(|settings| settings.pack)
        })),
    }
}
