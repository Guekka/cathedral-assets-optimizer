use super::*;

fn run_mod(
    root: &Path,
    profile: &mut RuntimeProfile,
    plan: &RunPlan<'_>,
    report: &mut RunReport,
    observer: &mut dyn FnMut(RunEvent),
) -> Result<(), String> {
    if plan.cancellation.load(Ordering::Acquire) {
        return Ok(());
    }
    let mod_path = root.display().to_string();
    observer(RunEvent::StageChanged {
        mod_path: mod_path.clone(),
        stage: RunStage::Preparing,
    });
    if !matches!(
        plan.quick_task,
        Some(QuickTask::ExtractBsa | QuickTask::CreateBsa)
    ) {
        add_plugin_info(root, profile, plan.bsa_settings)?;
    }
    let archive_operation = profile.bsa_operation;
    if archive_operation == ArchiveJobOperation::Extract {
        observer(RunEvent::StageChanged {
            mod_path: mod_path.clone(),
            stage: RunStage::Extracting,
        });
        if profile.dry_run {
            for archive_path in list_archives(root, plan.bsa_settings) {
                if plan.cancellation.load(Ordering::Acquire) {
                    break;
                }
                record_outcome(
                    report,
                    observer,
                    RunItemOutcome {
                        path: archive_path.display().to_string(),
                        kind: WorkItemKind::ArchiveExtraction,
                        status: WorkStatus::Planned,
                        message: Some(
                            "would extract entries, preserve existing loose files, then remove the archive"
                                .to_owned(),
                        ),
                    },
                );
            }
        } else {
            match unpack_directory(root, plan.bsa_settings, plan.cancellation, report, observer) {
                Ok(count) => log(0, &format!("Extracted {count} archives")),
                Err(error) => log(1, &format!("Failed to extract archives: {error}")),
            }
        }
        if plan.quick_task == Some(QuickTask::ExtractBsa) {
            return Ok(());
        }
    }
    if plan.cancellation.load(Ordering::Acquire) {
        return Ok(());
    }

    if plan.quick_task != Some(QuickTask::CreateBsa) {
        let mut files = Vec::new();
        collect_files(root, &mut files)
            .map_err(|error| format!("failed to scan mod files: {error}"))?;
        observer(RunEvent::StageChanged {
            mod_path: mod_path.clone(),
            stage: RunStage::Processing,
        });
        let total = files.len();
        for (index, path) in files.into_iter().enumerate() {
            if plan.cancellation.load(Ordering::Acquire) {
                break;
            }
            observer(RunEvent::Progress {
                mod_path: mod_path.clone(),
                stage: RunStage::Processing,
                current: index + 1,
                total: Some(total),
                path: Some(path.display().to_string()),
            });
            if is_archive(&path, plan.bsa_settings) {
                let outcome = process_archive(&path, profile, plan.bsa_settings, plan.rules);
                record_outcome(report, observer, outcome);
                continue;
            }
            let outcome = process_loose_file(root, &path, plan.rules, profile.dry_run);
            record_outcome(report, observer, outcome);
        }
    }
    if plan.cancellation.load(Ordering::Acquire) {
        return Ok(());
    }
    if archive_operation == ArchiveJobOperation::Create {
        observer(RunEvent::StageChanged {
            mod_path: mod_path.clone(),
            stage: RunStage::Packing,
        });
        if profile.dry_run {
            let pack_preview = bethutil::bsa::preview(&pack_settings(
                root,
                profile,
                plan.bsa_settings,
                plan.rules,
            ))
            .map_err(|error| format!("failed to preview archive creation: {error}"))?;
            let standard_count = pack_preview.standard_files.len();
            let texture_count = pack_preview.texture_files.len();
            for (file_count, kind) in [
                (standard_count, bethutil::bsa::ArchiveType::Standard),
                (texture_count, bethutil::bsa::ArchiveType::Textures),
            ] {
                if file_count == 0 {
                    continue;
                }
                let path = find_archive_name(root, plan.bsa_settings, kind)
                    .ok_or_else(|| "no unique archive name is available".to_owned())?;
                record_outcome(
                    report,
                    observer,
                    RunItemOutcome {
                        path: path.display().to_string(),
                        kind: WorkItemKind::ArchiveCreation,
                        status: WorkStatus::Planned,
                        message: Some(format!("would pack {file_count} selected loose file(s)")),
                    },
                );
            }
        } else if let Err(error) = pack_directory(
            root,
            profile,
            plan.bsa_settings,
            plan.rules,
            plan.cancellation,
            report,
            observer,
        ) {
            record_outcome(
                report,
                observer,
                RunItemOutcome {
                    path: root.display().to_string(),
                    kind: WorkItemKind::ArchiveCreation,
                    status: WorkStatus::Failed,
                    message: Some(error.clone()),
                },
            );
            return Err(error);
        }
    }
    Ok(())
}

pub(super) fn run(input_path: PathBuf, mut profile: RuntimeProfile) -> Result<(), String> {
    let started = std::time::Instant::now();
    log(0, &format!("Processing mod: {}", input_path.display()));
    log(0, "Beginning optimization");
    let mut report = RunReport::default();
    let mut observer = |_| {};
    let cancellation = AtomicBool::new(false);
    let result = (|| {
        let bsa_settings = bsa_settings_for_profile(profile.target_game, &profile);
        let rules = compile_rules(profile.per_file_settings.clone())?;
        if rules.is_empty() {
            return Err("CAO run config must include a base per-file rule".to_owned());
        }
        let plan = RunPlan {
            bsa_settings: &bsa_settings,
            rules: &rules,
            quick_task: None,
            cancellation: &cancellation,
        };
        match profile.optimization_mode {
            OptimizationMode::SingleMod => {
                run_mod(&input_path, &mut profile, &plan, &mut report, &mut observer)
            }
            OptimizationMode::SeveralMods => {
                log(
                    0,
                    &format!("Processing several mods in {}", input_path.display()),
                );
                for entry in fs::read_dir(&input_path)
                    .map_err(|error| format!("failed to enumerate mod directories: {error}"))?
                {
                    let entry =
                        entry.map_err(|error| format!("failed to read mod entry: {error}"))?;
                    let path = entry.path();
                    if !fs::metadata(&path)
                        .map_err(|error| format!("failed to inspect mod entry: {error}"))?
                        .is_dir()
                    {
                        continue;
                    }
                    run_mod(&path, &mut profile, &plan, &mut report, &mut observer)?;
                }
                Ok(())
            }
        }
    })();
    log(
        0,
        &format!("Finished. Elapsed time: {}s", started.elapsed().as_secs()),
    );
    match result {
        Ok(()) if report.failed > 0 => Err(format!(
            "processing completed with {} failure(s): {}",
            report.failed,
            report.summary()
        )),
        other => other,
    }
}

pub(super) fn run_job_cancellable(
    inputs: &[PathBuf],
    mut profile: RuntimeProfile,
    quick_task: Option<QuickTask>,
    cancellation: Arc<AtomicBool>,
    mut observer: impl FnMut(RunEvent),
) -> Result<RunReport, String> {
    if inputs.is_empty() {
        return Err("Choose at least one mod folder before processing.".to_owned());
    }
    let bsa_settings = bsa_settings_for_profile(profile.target_game, &profile);
    let rules = compile_rules(profile.per_file_settings.clone())?;
    if rules.is_empty() {
        return Err("CAO run config must include a base per-file rule".to_owned());
    }

    let started = std::time::Instant::now();
    let mut report = RunReport::default();
    profile.optimization_mode = OptimizationMode::SingleMod;
    let plan = RunPlan {
        bsa_settings: &bsa_settings,
        rules: &rules,
        quick_task,
        cancellation: &cancellation,
    };
    for input in inputs {
        if cancellation.load(Ordering::Acquire) {
            report.cancelled = true;
            break;
        }
        log(0, &format!("Processing mod: {}", input.display()));
        if let Err(error) = run_mod(input, &mut profile, &plan, &mut report, &mut observer) {
            record_outcome(
                &mut report,
                &mut observer,
                RunItemOutcome {
                    path: input.display().to_string(),
                    kind: WorkItemKind::OtherFile,
                    status: WorkStatus::Failed,
                    message: Some(error),
                },
            );
        }
        if cancellation.load(Ordering::Acquire) {
            report.cancelled = true;
            break;
        }
    }
    report.cancelled |= cancellation.load(Ordering::Acquire);
    observer(RunEvent::StageChanged {
        mod_path: String::new(),
        stage: if report.cancelled {
            RunStage::Cancelled
        } else {
            RunStage::Finished
        },
    });
    log(
        0,
        &format!("Finished. Elapsed time: {}s", started.elapsed().as_secs()),
    );
    Ok(report)
}
