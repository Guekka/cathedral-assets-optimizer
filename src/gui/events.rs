use super::*;

pub(super) fn handle_events(
    window: &slint::Weak<MainWindow>,
    profile_manager: &ProfileManagerWindow,
    workflow_window: &WorkflowWindow,
    receiver: &Receiver<UiEvent>,
    sender: &Sender<UiEvent>,
    state: &UiEventState,
) {
    if let Some(window) = window.upgrade() {
        profile_manager.set_busy(window.get_busy());
    }
    for event in receiver.try_iter() {
        let Some(window) = window.upgrade() else {
            return;
        };
        match event {
            UiEvent::PreviewProgress(progress) => {
                let mod_count = progress.mod_count.max(1);
                let mod_progress = if progress.total == 0 {
                    0.0
                } else {
                    progress.current.saturating_sub(1) as f32 / progress.total as f32
                };
                let fraction = if progress.total == 0 {
                    progress.mod_index.saturating_sub(1) as f32 / mod_count as f32
                } else {
                    (progress.mod_index.saturating_sub(1) as f32 + mod_progress) / mod_count as f32
                }
                .clamp(0.0, 1.0);
                workflow_window.set_progress_fraction(fraction);
                let message = if progress.total == 0 {
                    format!(
                        "Scanning mod {}/{} — {}",
                        progress.mod_index, mod_count, progress.mod_path
                    )
                } else {
                    format!(
                        "Previewing mod {}/{} · {}/{} — {}",
                        progress.mod_index,
                        mod_count,
                        progress.current,
                        progress.total,
                        progress.path
                    )
                };
                workflow_window.set_status_message(message.clone().into());
                window.set_status_message(message.into());
            }
            UiEvent::PreviewFinished(Ok(preview)) => {
                update_preview_windows(&window, workflow_window, &preview);
                *state.current_preview.borrow_mut() = Some(preview);
                workflow_window.set_progress_fraction(1.0);
                window.set_busy(false);
                workflow_window.set_busy(false);
                workflow_window.set_in_run(false);
                window.set_status_message("Preview updated from CAO's processing rules.".into());
                workflow_window
                    .set_status_message("Preview updated from CAO's processing rules.".into());
            }
            UiEvent::PreviewFinished(Err(error)) => {
                workflow_window.set_preview_summary("Preview failed.".into());
                workflow_window.set_preview_details(error.clone().into());
                workflow_window.set_processing_summary(format!("Preview failed: {error}").into());
                workflow_window.set_status_message("Preview failed; no files were changed.".into());
                workflow_window.set_progress_fraction(0.0);
                workflow_window.set_busy(false);
                workflow_window.set_in_run(false);
                window.set_busy(false);
                window.set_status_message("Preview failed; no files were changed.".into());
            }
            UiEvent::RunPreviewReady { result, .. } if result.is_err() => {
                let Err(error) = *result else {
                    unreachable!("checked the final preview error above")
                };
                workflow_window.set_preview_summary("Final preview failed.".into());
                workflow_window.set_preview_details(error.clone().into());
                workflow_window
                    .set_processing_summary(format!("Run was not started: {error}").into());
                workflow_window
                    .set_status_message("Final preview failed; no files were changed.".into());
                workflow_window.set_busy(false);
                workflow_window.set_in_run(false);
                window.set_busy(false);
                window.set_status_message("Final preview failed; no files were changed.".into());
            }
            UiEvent::RunPreviewReady {
                result,
                job,
                input_paths,
                runtime_profile,
            } => {
                let Ok(preview) = *result else {
                    unreachable!("final preview errors are handled above")
                };
                update_preview_windows(&window, workflow_window, &preview);
                *state.current_preview.borrow_mut() = Some(preview.clone());
                workflow_window.set_progress_fraction(1.0);
                workflow_window.set_busy(false);
                workflow_window
                    .set_status_message("Review the final plan before processing.".into());

                let operations = job
                    .operations
                    .assets
                    .iter()
                    .map(|operation| match operation {
                        AssetOperation::Meshes => "meshes",
                        AssetOperation::Textures => "textures",
                        AssetOperation::Animations => "animations",
                    })
                    .chain(std::iter::once(match job.operations.archive {
                        ArchiveJobOperation::None => "no archive operation",
                        ArchiveJobOperation::Create => "create BSA archive(s)",
                        ArchiveJobOperation::Extract => "extract BSA archives",
                    }))
                    .collect::<Vec<_>>()
                    .join(", ");
                let subject = if job.quick_task.is_some() {
                    format!("Quick task: {}", job_task_label(&job))
                } else {
                    format!("Profile: {}", job.profile_name)
                };
                let size_limit = if job.operations.bsa_max_size_mb == 0 {
                    "game default".to_owned()
                } else {
                    format!("{} MiB", job.operations.bsa_max_size_mb)
                };
                let review = format!(
                    "{}\nTarget: {}\n{}\nMode: {}\nOperations: {}\nMaximum archive size: {}\n\n{}\n\n{}\n\nSide effects:\n{}\n\nStart processing?",
                    subject,
                    game_label(job.target_game),
                    job.scope.summary(),
                    "Apply changes",
                    operations,
                    size_limit,
                    preview.file_summary(),
                    preview.processing_summary(),
                    preview.impact_summary()
                );
                workflow_window.set_run_context_summary(review.clone().into());
                if message_box_yes_no(
                    "Review CAO job",
                    &review,
                    MessageBoxIcon::Warning,
                    YesNo::No,
                ) != YesNo::Yes
                {
                    window.set_busy(false);
                    window
                        .set_status_message("Run canceled. The preview is still available.".into());
                    workflow_window.set_busy(false);
                    workflow_window.set_in_run(false);
                    workflow_window.set_progress_fraction(0.0);
                    workflow_window
                        .set_status_message("Run canceled. The preview is still available.".into());
                    continue;
                }

                workflow_window.set_progress_fraction(0.0);
                workflow_window.set_processing_summary(
                    "Processing: 0 completed · 0 skipped · 0 failed".into(),
                );
                workflow_window.set_busy(true);
                workflow_window.set_in_run(true);
                workflow_window.set_status_message("Processing…".into());
                let sender = sender.clone();
                let quick_task = job.quick_task;
                let cancellation = Arc::new(AtomicBool::new(false));
                *state.run_cancellation.borrow_mut() = Some(cancellation.clone());
                thread::spawn(move || {
                    let result = manager::run_job_cancellable(
                        &input_paths,
                        runtime_profile,
                        quick_task,
                        cancellation,
                        |event| {
                            let _ = sender.send(UiEvent::RunProgress(event));
                        },
                    );
                    let _ = sender.send(UiEvent::RunFinished(result));
                });
            }
            UiEvent::RunProgress(event) => match event {
                manager::RunEvent::StageChanged { mod_path, stage } => {
                    let fraction = match stage {
                        manager::RunStage::Finished => 1.0,
                        manager::RunStage::Cancelled => workflow_window.get_progress_fraction(),
                        _ => 0.0,
                    };
                    workflow_window.set_progress_fraction(fraction);
                    let message = format!("{} — {mod_path}", run_stage_label(stage));
                    workflow_window.set_status_message(message.clone().into());
                    window.set_status_message(message.into());
                }
                manager::RunEvent::Progress {
                    stage,
                    current,
                    total,
                    path,
                    ..
                } => {
                    if let Some(total) = total {
                        let fraction = if total == 0 {
                            0.0
                        } else {
                            (current as f32 / total as f32).clamp(0.0, 1.0)
                        };
                        workflow_window.set_progress_fraction(fraction);
                    }
                    let progress = total.map_or_else(
                        || format!("{} · item {current}", run_stage_label(stage)),
                        |total| format!("{} · {current}/{total}", run_stage_label(stage)),
                    );
                    let message =
                        path.map_or(progress.clone(), |path| format!("{progress} — {path}"));
                    workflow_window.set_status_message(message.clone().into());
                    window.set_status_message(message.into());
                }
                manager::RunEvent::ItemFinished(outcome) => {
                    state.live_report.borrow_mut().record(&outcome);
                    workflow_window
                        .set_processing_summary(state.live_report.borrow().summary().into());
                    if outcome.status == manager::WorkStatus::Failed {
                        let message = format!(
                            "Failed: {} — {}",
                            outcome.path,
                            outcome.message.unwrap_or_default()
                        );
                        workflow_window.set_status_message(message.clone().into());
                        window.set_status_message(message.into());
                    }
                }
                manager::RunEvent::BatchOutcome {
                    path,
                    status,
                    count,
                    message,
                    ..
                } => {
                    state.live_report.borrow_mut().record_batch(status, count);
                    workflow_window
                        .set_processing_summary(state.live_report.borrow().summary().into());
                    workflow_window.set_status_message(format!("{message} — {path}").into());
                    window.set_status_message(message.into());
                }
            },
            UiEvent::RunFinished(Ok(report)) => {
                *state.live_report.borrow_mut() = report.clone();
                *state.run_cancellation.borrow_mut() = None;
                if !report.cancelled {
                    workflow_window.set_progress_fraction(1.0);
                }
                workflow_window.set_processing_summary(run_report_details(&report).into());
                workflow_window.set_busy(false);
                workflow_window.set_in_run(false);
                window.set_busy(false);
                window.set_status_message(if report.cancelled {
                    "Processing stopped. Review partial results in the progress window.".into()
                } else if report.failed == 0 {
                    "Processing finished. Review the progress window for counts.".into()
                } else {
                    "Processing finished with failures. Check the progress window.".into()
                });
                workflow_window.set_status_message(if report.cancelled {
                    "Stopped before all work was complete.".into()
                } else if report.failed == 0 {
                    "Processing finished.".into()
                } else {
                    "Processing finished with failures.".into()
                });
            }
            UiEvent::RunFinished(Err(error)) => {
                *state.run_cancellation.borrow_mut() = None;
                workflow_window.set_progress_fraction(0.0);
                window.set_busy(false);
                workflow_window.set_processing_summary(format!("Run failed: {error}").into());
                workflow_window.set_busy(false);
                workflow_window.set_in_run(false);
                workflow_window.set_status_message("Processing failed.".into());
                window.set_status_message(
                    "Processing failed. No further folders were started.".into(),
                );
            }
        }
    }
}
