use super::*;

fn direct_child_mod_folders(parent: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = fs::read_dir(parent).map_err(|error| {
        format!(
            "Failed to inspect parent folder {}: {error}",
            parent.display()
        )
    })?;
    let mut folders = Vec::new();
    for entry in entries {
        let entry = entry
            .map_err(|error| format!("Failed to read an entry in {}: {error}", parent.display()))?;
        if entry
            .file_type()
            .map_err(|error| format!("Failed to inspect {}: {error}", entry.path().display()))?
            .is_dir()
        {
            folders.push(entry.path());
        }
    }
    folders.sort();
    Ok(folders)
}

fn mod_folder_choices(window: &MainWindow) -> Vec<ModFolderChoice> {
    let model = window.get_mod_folder_options();
    (0..model.row_count())
        .filter_map(|index| model.row_data(index))
        .collect()
}

fn set_mod_folder_choices(window: &MainWindow, choices: Vec<ModFolderChoice>) {
    window.set_mod_folder_options(ModelRc::new(VecModel::from(choices)));
}

fn selected_mod_folder_paths(window: &MainWindow) -> Vec<PathBuf> {
    mod_folder_choices(window)
        .into_iter()
        .filter(|choice| choice.selected)
        .map(|choice| PathBuf::from(choice.path.to_string()))
        .collect()
}

pub(super) fn scope_for_input(
    input: &str,
    several_mods: bool,
    selected_children: Option<Vec<PathBuf>>,
) -> Result<JobScope, String> {
    let path = PathBuf::from(input.trim());
    if path.as_os_str().is_empty() {
        return Err("Choose an input folder first.".to_owned());
    }
    if !path.is_dir() {
        return Err(format!("Input folder does not exist: {}", path.display()));
    }
    if !several_mods {
        return Ok(JobScope::SingleMod(path));
    }

    let available = direct_child_mod_folders(&path)?;
    let folders = match selected_children {
        Some(selected) => available
            .iter()
            .filter(|folder| selected.contains(*folder))
            .cloned()
            .collect(),
        None => available.clone(),
    };
    if folders.is_empty() {
        return Err(if available.is_empty() {
            format!(
                "No mod folders were found directly inside {}.",
                path.display()
            )
        } else {
            "Select at least one mod folder from the parent folder.".to_owned()
        });
    }
    Ok(JobScope::ParentWithModFolders {
        parent: path,
        folders,
    })
}

pub(super) fn operations_from_window(window: &MainWindow) -> Result<JobOperations, String> {
    let archive_label = window.get_archive_operation().to_string();
    let archive = archive_operation_from_label(&archive_label)
        .ok_or_else(|| format!("Unsupported archive operation: {archive_label}"))?;

    let mut assets = std::collections::BTreeSet::new();
    if window.get_include_meshes() {
        assets.insert(AssetOperation::Meshes);
    }
    if window.get_include_textures() {
        assets.insert(AssetOperation::Textures);
    }
    if window.get_include_animations() {
        assets.insert(AssetOperation::Animations);
    }
    Ok(JobOperations {
        assets,
        archive,
        bsa_max_size_mb: u32::try_from(window.get_bsa_max_size_mb())
            .map_err(|error| format!("Invalid maximum archive size: {error}"))?,
        dry_run: false,
        pack: window.get_pack_by_default(),
        remove_packed_files: window.get_remove_packed_files(),
        compress_textures: window.get_compress_textures(),
        generate_mipmaps: window.get_generate_mipmaps(),
        rename_texture_references: window.get_rename_texture_references(),
        optimize_mesh_data: window.get_optimize_mesh_data(),
        compress_archives: window.get_compress_archives(),
        make_dummy_plugins: window.get_make_dummy_plugins(),
        make_overrides: window.get_make_overrides(),
        texture_resize: resize_options_from_values(
            window.get_resize_mode().as_str(),
            window.get_resize_ratio(),
            window.get_resize_width(),
            window.get_resize_height(),
            window.get_resize_min_enabled(),
            window.get_resize_min_width(),
            window.get_resize_min_height(),
        )?,
    })
}

pub(super) fn make_job(window: &MainWindow) -> Result<JobDraft, String> {
    let workspace_label = window.get_workspace().to_string();
    let workspace = workspace_from_label(&workspace_label)
        .ok_or_else(|| format!("Unsupported workspace: {workspace_label}"))?;
    if workspace == Workspace::Customize && !window.get_selected_rule().is_empty() {
        save_selected_rule_options(window)?;
    }
    update_scope_summary(window);
    let (task, quick_task, profile_name, target_game, operations) = match workspace {
        Workspace::QuickTasks => {
            let task_label = window.get_quick_task().to_string();
            let quick_task = quick_task_from_label(&task_label)
                .ok_or_else(|| format!("Unsupported quick task: {task_label}"))?;
            let target_label = window.get_quick_target_game().to_string();
            let target_game = game_from_label(&target_label)
                .ok_or_else(|| format!("Unsupported quick-task game: {target_label}"))?;
            let remove_packed_files = window.get_quick_remove_packed_files();
            let operations = profile::quick_task_operations(
                target_game,
                quick_task,
                remove_packed_files,
                false,
            )?;
            let task = match quick_task {
                QuickTask::PrepareSkyrimAssets => TaskKind::PrepareAssets,
                QuickTask::ExtractBsa => TaskKind::ExtractArchive,
                QuickTask::CreateBsa => TaskKind::CreateArchive,
            };
            (
                task,
                Some(quick_task),
                quick_task_label(quick_task).to_owned(),
                target_game,
                operations,
            )
        }
        Workspace::Customize => {
            let target_label = window.get_target_game().to_string();
            let target_game = game_from_label(&target_label)
                .ok_or_else(|| format!("Unsupported target game: {target_label}"))?;
            let profile_name = window.get_profile_name().to_string();
            if profile_name.trim().is_empty() {
                return Err("Choose a profile before continuing.".to_owned());
            }
            (
                TaskKind::Custom,
                None,
                profile_name,
                target_game,
                operations_from_window(window)?,
            )
        }
    };

    Ok(JobDraft {
        task,
        quick_task,
        profile_name,
        scope: scope_for_input(
            window.get_input_folder().as_str(),
            window.get_several_mods(),
            window
                .get_several_mods()
                .then(|| selected_mod_folder_paths(window)),
        )?,
        target_game,
        operations,
    })
}

pub(super) fn runtime_profile(job: &JobDraft) -> Result<crate::RuntimeProfile, String> {
    if job.quick_task.is_some() {
        profile::runtime_profile_for_quick_task(job.target_game, job.operations.clone())
    } else {
        profile::runtime_profile_for_job(&job.profile_name, job.target_game, job.operations.clone())
    }
}

fn job_context_summary(job: &JobDraft, preview_only: bool) -> String {
    let subject = if job.quick_task.is_some() {
        format!("Quick task: {}", job_task_label(job))
    } else {
        format!("Profile: {}", job.profile_name)
    };
    let mut lines = vec![
        subject,
        format!("Target game: {}", game_label(job.target_game)),
        job.scope.summary(),
        if preview_only {
            "Action: preview; no files will be changed.".to_owned()
        } else {
            "Action: run; processing may modify or remove files.".to_owned()
        },
    ];
    if job.quick_task == Some(QuickTask::CreateBsa) && job.operations.remove_packed_files {
        lines
            .push("Loose source files will be removed only after archive verification.".to_owned());
    }
    lines.join("\n")
}

pub(super) fn update_scope_summary(window: &MainWindow) {
    let input = window.get_input_folder().to_string();
    if !window.get_several_mods() {
        set_mod_folder_choices(window, Vec::new());
        match scope_for_input(&input, false, None) {
            Ok(scope) => window.set_included_mods_summary(scope.summary().into()),
            Err(error) => window.set_included_mods_summary(error.into()),
        }
        return;
    }

    let parent = PathBuf::from(input.trim());
    if parent.as_os_str().is_empty() || !parent.is_dir() {
        set_mod_folder_choices(window, Vec::new());
        window.set_included_mods_summary("Choose a parent folder first.".into());
        return;
    }
    let available = match direct_child_mod_folders(&parent) {
        Ok(folders) => folders,
        Err(error) => {
            set_mod_folder_choices(window, Vec::new());
            window.set_included_mods_summary(error.into());
            return;
        }
    };
    let current = mod_folder_choices(window);
    let current_paths = current
        .iter()
        .map(|choice| PathBuf::from(choice.path.to_string()))
        .collect::<Vec<_>>();
    let preserve_selection = current_paths == available;
    let selection = current
        .into_iter()
        .map(|choice| (choice.path.to_string(), choice.selected))
        .collect::<std::collections::BTreeMap<_, _>>();
    let choices = available
        .iter()
        .map(|folder| {
            let full_path = folder.to_string_lossy().to_string();
            let name = folder
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            ModFolderChoice {
                path: full_path.clone().into(),
                name: name.into(),
                selected: if preserve_selection {
                    selection.get(&full_path).copied().unwrap_or(true)
                } else {
                    true
                },
            }
        })
        .collect::<Vec<_>>();
    set_mod_folder_choices(window, choices);
    match scope_for_input(&input, true, Some(selected_mod_folder_paths(window))) {
        Ok(scope) => window.set_included_mods_summary(scope.summary().into()),
        Err(error) => window.set_included_mods_summary(error.into()),
    }
}

pub(super) fn toggle_mod_folder(window: &MainWindow, path: &str) {
    let mut choices = mod_folder_choices(window);
    if let Some(choice) = choices.iter_mut().find(|choice| choice.path == path) {
        choice.selected = !choice.selected;
    }
    set_mod_folder_choices(window, choices);
    update_scope_summary(window);
}

pub(super) fn launch_preview(
    window: &MainWindow,
    workflow_window: &WorkflowWindow,
    sender: &Sender<UiEvent>,
    show_workflow_window: bool,
) {
    let job = match make_job(window) {
        Ok(job) => job,
        Err(error) => {
            window.set_status_message(error.into());
            return;
        }
    };
    let runtime_profile = match runtime_profile(&job) {
        Ok(profile) => profile,
        Err(error) => {
            window.set_status_message(error.into());
            return;
        }
    };
    if let Err(error) = save_run_context(window) {
        window.set_status_message(error.into());
        return;
    }
    let input_paths = job.scope.folders();
    let quick_task = job.quick_task;
    window.set_included_mods_summary(job.scope.summary().into());
    window.set_busy(true);
    window.set_status_message("Starting read-only preview…".into());
    workflow_window.set_busy(true);
    workflow_window.set_in_run(false);
    workflow_window.set_progress_fraction(0.0);
    workflow_window.set_preview_summary("Scanning selected mod folder(s)…".into());
    workflow_window
        .set_preview_details("Read-only preview in progress. No files will be changed.".into());
    workflow_window.set_processing_summary("Building the processing plan…".into());
    workflow_window.set_rule_impact_summary("Rule impact will appear after the scan.".into());
    workflow_window.set_impact_summary("No files will be changed by Preview.".into());
    workflow_window.set_selected_rule_summary("Rule examples will appear after the scan.".into());
    workflow_window.set_example_paths(ModelRc::new(VecModel::from(Vec::<SharedString>::new())));
    workflow_window.set_run_context_summary(job_context_summary(&job, true).into());
    workflow_window.set_status_message("Scanning files for a read-only preview…".into());
    window.set_rule_impact_summary("Building preview…".into());
    if show_workflow_window {
        let _ = workflow_window.show();
    }
    let sender = sender.clone();
    thread::spawn(move || {
        let result = manager::preview_job_with_progress(
            &input_paths,
            &runtime_profile,
            quick_task,
            |progress| {
                let _ = sender.send(UiEvent::PreviewProgress(progress));
            },
        );
        let _ = sender.send(UiEvent::PreviewFinished(result));
    });
}

pub(super) fn schedule_preview(
    timer: &Timer,
    window: slint::Weak<MainWindow>,
    workflow_window: slint::Weak<WorkflowWindow>,
    sender: Sender<UiEvent>,
) {
    timer.start(
        TimerMode::SingleShot,
        Duration::from_millis(350),
        move || {
            if let Some(window) = window.upgrade()
                && let Some(workflow_window) = workflow_window.upgrade()
                && !window.get_busy()
            {
                launch_preview(&window, &workflow_window, &sender, false);
            }
        },
    );
}

pub(super) fn launch_run(
    window: &MainWindow,
    workflow_window: &WorkflowWindow,
    sender: &Sender<UiEvent>,
) {
    let job = match make_job(window) {
        Ok(job) => job,
        Err(error) => {
            window.set_status_message(error.into());
            return;
        }
    };
    if job.quick_task == Some(QuickTask::CreateBsa)
        && job.operations.remove_packed_files
        && message_box_yes_no(
            "Remove packed source files?",
            "After each archive is created and verified, CAO will remove the loose files it contains. This cannot be undone. Continue?",
            MessageBoxIcon::Warning,
            YesNo::No,
        ) != YesNo::Yes
    {
        return;
    }
    if let Err(error) = save_run_context(window) {
        window.set_status_message(error.into());
        return;
    }
    if job.quick_task.is_none()
        && let Err(error) = profile::save_profile_for_job(
            &job.profile_name,
            &job.profile_name,
            job.target_game,
            job.operations.clone(),
        )
    {
        window.set_status_message(error.into());
        return;
    }
    let runtime_profile = match runtime_profile(&job) {
        Ok(profile) => profile,
        Err(error) => {
            window.set_status_message(error.into());
            return;
        }
    };
    let input_paths = job.scope.folders();
    let quick_task = job.quick_task;
    window.set_included_mods_summary(job.scope.summary().into());
    window.set_busy(true);
    window.set_status_message(format!("Building a final {} preview…", job_task_label(&job)).into());
    workflow_window.set_busy(true);
    workflow_window.set_in_run(false);
    workflow_window.set_progress_fraction(0.0);
    workflow_window.set_run_context_summary(job_context_summary(&job, false).into());
    workflow_window.set_preview_summary("Rechecking the selected files…".into());
    workflow_window.set_preview_details(
        "Read-only review in progress. No files will be changed until you confirm Run.".into(),
    );
    workflow_window
        .set_processing_summary("Checking the final processing plan before confirmation…".into());
    workflow_window.set_rule_impact_summary("Rule impact will appear after the scan.".into());
    workflow_window.set_impact_summary("No files will be changed during this review.".into());
    workflow_window.set_selected_rule_summary("Rule examples will appear after the scan.".into());
    workflow_window.set_example_paths(ModelRc::new(VecModel::from(Vec::<SharedString>::new())));
    workflow_window.set_status_message("Reviewing the final run plan…".into());
    let _ = workflow_window.show();
    let sender = sender.clone();
    thread::spawn(move || {
        let result = manager::preview_job_with_progress(
            &input_paths,
            &runtime_profile,
            quick_task,
            |progress| {
                let _ = sender.send(UiEvent::PreviewProgress(progress));
            },
        );
        let _ = sender.send(UiEvent::RunPreviewReady {
            result: Box::new(result),
            job,
            input_paths,
            runtime_profile,
        });
    });
}
