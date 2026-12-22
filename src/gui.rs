use std::{
    cell::RefCell,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};

use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use tinyfiledialogs::{MessageBoxIcon, YesNo, message_box_yes_no};

use crate::{
    logger, manager,
    profile::{
        self, ArchiveJobOperation, AssetOperation, FilePatternKind, FileRule, Game, JobOperations,
        RuleMove,
    },
};

slint::include_modules!();

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TaskKind {
    PrepareAssets,
    ExtractArchive,
    CreateArchive,
    Custom,
}

#[derive(Clone, Debug)]
enum JobScope {
    SingleMod(PathBuf),
    ParentWithModFolders {
        parent: PathBuf,
        folders: Vec<PathBuf>,
    },
}

impl JobScope {
    fn folders(&self) -> Vec<PathBuf> {
        match self {
            Self::SingleMod(path) => vec![path.clone()],
            Self::ParentWithModFolders { folders, .. } => folders.clone(),
        }
    }

    fn summary(&self) -> String {
        match self {
            Self::SingleMod(path) => format!("One mod: {}", path.display()),
            Self::ParentWithModFolders { parent, folders } => {
                let included = folders
                    .iter()
                    .map(|path| path.file_name().unwrap_or_default().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join(", ");
                format!(
                    "{} mod folder(s) under {}: {}",
                    folders.len(),
                    parent.display(),
                    included
                )
            }
        }
    }
}

#[derive(Clone, Debug)]
struct JobDraft {
    task: TaskKind,
    profile_name: String,
    scope: JobScope,
    target_game: Game,
    operations: JobOperations,
}

enum UiEvent {
    PreviewFinished(Result<manager::JobPreview, String>),
    RunPreviewReady {
        result: Result<manager::JobPreview, String>,
        job: JobDraft,
        input_paths: Vec<PathBuf>,
        runtime_profile: crate::RuntimeProfile,
    },
    RunProgress(manager::RunEvent),
    RunFinished(Result<manager::RunReport, String>),
}

fn task_from_label(label: &str) -> Option<TaskKind> {
    match label {
        "Prepare assets" => Some(TaskKind::PrepareAssets),
        "Extract archive" => Some(TaskKind::ExtractArchive),
        "Create archive" => Some(TaskKind::CreateArchive),
        "Custom" => Some(TaskKind::Custom),
        _ => None,
    }
}

fn task_label(task: TaskKind) -> &'static str {
    match task {
        TaskKind::PrepareAssets => "Prepare assets",
        TaskKind::ExtractArchive => "Extract archive",
        TaskKind::CreateArchive => "Create archive",
        TaskKind::Custom => "Custom",
    }
}

fn game_from_label(label: &str) -> Option<Game> {
    match label {
        "Morrowind" => Some(Game::Tes3),
        "Oblivion" => Some(Game::Tes4),
        "Fallout: New Vegas" => Some(Game::Fnv),
        "Skyrim LE" => Some(Game::Sle),
        "Skyrim SE" => Some(Game::Sse),
        "Fallout 4" => Some(Game::Fo4),
        "Starfield" => Some(Game::Starfield),
        "Custom" => Some(Game::Custom),
        _ => None,
    }
}

fn game_label(game: Game) -> &'static str {
    match game {
        Game::Tes3 => "Morrowind",
        Game::Tes4 => "Oblivion",
        Game::Fnv => "Fallout: New Vegas",
        Game::Sle => "Skyrim LE",
        Game::Sse => "Skyrim SE",
        Game::Fo4 => "Fallout 4",
        Game::Starfield => "Starfield",
        Game::Custom => "Custom",
    }
}

fn archive_operation_from_label(label: &str) -> Option<ArchiveJobOperation> {
    match label {
        "None" => Some(ArchiveJobOperation::None),
        "Create archive" => Some(ArchiveJobOperation::Create),
        "Extract archives" => Some(ArchiveJobOperation::Extract),
        _ => None,
    }
}

fn archive_operation_label(operation: ArchiveJobOperation) -> &'static str {
    match operation {
        ArchiveJobOperation::None => "None",
        ArchiveJobOperation::Create => "Create archive",
        ArchiveJobOperation::Extract => "Extract archives",
    }
}

fn run_stage_label(stage: manager::RunStage) -> &'static str {
    match stage {
        manager::RunStage::Preparing => "Preparing",
        manager::RunStage::Extracting => "Extracting archives",
        manager::RunStage::Processing => "Processing files",
        manager::RunStage::Packing => "Creating archives",
        manager::RunStage::Finished => "Finished",
    }
}

fn run_report_details(report: &manager::RunReport) -> String {
    let mut details = format!("Run results: {}", report.summary());
    if !report.failures.is_empty() {
        details.push_str("\n\nFailures:");
        details.push_str(
            &report
                .failures
                .iter()
                .take(8)
                .map(|failure| {
                    format!(
                        "\n• {} — {}",
                        failure.path,
                        failure.message.as_deref().unwrap_or("processing failed")
                    )
                })
                .collect::<String>(),
        );
        if report.failed > 8 {
            details.push_str(&format!("\n• … and {} more", report.failed - 8));
        }
    }
    details
}

fn profile_names_model(names: Vec<String>) -> slint::ModelRc<SharedString> {
    slint::ModelRc::new(slint::VecModel::from(
        names
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    ))
}

fn set_profile_names(window: &MainWindow, names: Vec<String>) {
    window.set_profiles(profile_names_model(names));
}

fn rule_label(index: usize, rule: &FileRule) -> String {
    let syntax = match rule.kind {
        FilePatternKind::Glob => "glob",
        FilePatternKind::RegularExpression => "regex",
    };
    format!("{:02}. {syntax} · {}", index + 1, rule.pattern)
}

fn set_rule_list(window: &MainWindow, rules: &[FileRule]) {
    window.set_profile_rules(slint::ModelRc::new(slint::VecModel::from(
        rules
            .iter()
            .enumerate()
            .map(|(index, rule)| SharedString::from(rule_label(index, rule)))
            .collect::<Vec<_>>(),
    )));
}

fn refresh_rules(window: &MainWindow) -> Result<Vec<FileRule>, String> {
    let profile_name = window.get_profile_name().to_string();
    let rules = profile::file_rules_for_gui(&profile_name)?;
    set_rule_list(window, &rules);
    Ok(rules)
}

fn rule_from_label(profile_name: &str, selected: &str) -> Result<(usize, FileRule), String> {
    let (ordinal, _) = selected
        .split_once(". ")
        .ok_or_else(|| "Select a file rule first.".to_owned())?;
    let index = ordinal
        .parse::<usize>()
        .map_err(|error| format!("Invalid selected rule number: {error}"))?;
    let zero_based = index
        .checked_sub(1)
        .ok_or_else(|| "Select a rule with a valid order number.".to_owned())?;
    let rules = profile::file_rules_for_gui(profile_name)?;
    let rule = rules
        .get(zero_based)
        .cloned()
        .ok_or_else(|| "Selected rule is no longer in this profile.".to_owned())?;
    if rule_label(zero_based, &rule) != selected {
        return Err("The selected rule changed. Select it again.".to_owned());
    }
    Ok((zero_based, rule))
}

fn selected_rule(window: &MainWindow) -> Result<(usize, FileRule), String> {
    rule_from_label(
        window.get_profile_name().as_str(),
        window.get_selected_rule().as_str(),
    )
}

fn select_rule(window: &MainWindow, index: usize, rule: &FileRule) -> Result<(), String> {
    window.set_selected_rule(rule_label(index, rule).into());
    window.set_rule_pattern(rule.pattern.as_str().into());
    window.set_rule_kind(
        match rule.kind {
            FilePatternKind::Glob => "Glob",
            FilePatternKind::RegularExpression => "Regular expression",
        }
        .into(),
    );
    let details = profile::file_rule_options_for_gui(window.get_profile_name().as_str(), rule)?;
    let options = details.options;
    window.set_rule_pack(options.pack);
    window.set_rule_optimize_meshes(options.optimize_meshes);
    window.set_rule_optimize_textures(options.optimize_textures);
    window.set_rule_convert_animations(options.convert_animations);
    window.set_rule_compress_textures(options.compress_textures);
    window.set_rule_generate_mipmaps(options.generate_mipmaps);
    window.set_rule_rename_texture_references(options.rename_texture_references);
    window.set_rule_optimize_mesh_data(options.optimize_mesh_data);
    window.set_rule_resize_summary(details.texture_resize_summary.into());
    Ok(())
}

fn add_rule(window: &MainWindow) -> Result<(), String> {
    let kind_label = window.get_rule_kind().to_string();
    let rule = match kind_label.as_str() {
        "Folder + extension" => {
            let folder = window
                .get_rule_folder()
                .trim()
                .trim_matches(|character| character == '/' || character == '\\')
                .to_owned();
            let mut extension = window.get_rule_extension().trim().to_owned();
            if extension.is_empty() {
                return Err("Enter a file extension, such as .dds.".to_owned());
            }
            if !extension.starts_with('.') {
                extension.insert(0, '.');
            }
            let pattern = if folder.is_empty() {
                format!("*{extension}")
            } else {
                format!("{folder}/*{extension}")
            };
            FileRule {
                pattern,
                kind: FilePatternKind::Glob,
            }
        }
        "Glob" | "Regular expression" => {
            let pattern = window.get_rule_pattern().trim().to_owned();
            if pattern.is_empty() {
                return Err("Enter a glob or regular-expression pattern.".to_owned());
            }
            FileRule {
                pattern,
                kind: if kind_label == "Glob" {
                    FilePatternKind::Glob
                } else {
                    FilePatternKind::RegularExpression
                },
            }
        }
        _ => return Err(format!("Unsupported file pattern editor: {kind_label}")),
    };
    let rules = profile::add_file_rule_for_gui(window.get_profile_name().as_str(), rule)?;
    set_rule_list(window, &rules);
    if let Some((index, last)) = rules.iter().enumerate().next_back() {
        select_rule(window, index, last)?;
    }
    Ok(())
}

fn move_selected_rule(window: &MainWindow, direction: RuleMove) -> Result<(), String> {
    let (_, rule) = selected_rule(window)?;
    let rules =
        profile::move_file_rule_for_gui(window.get_profile_name().as_str(), &rule, direction)?;
    set_rule_list(window, &rules);
    if let Some((index, selected)) = rules.iter().enumerate().find(|(_, item)| *item == &rule) {
        select_rule(window, index, selected)?;
    }
    Ok(())
}

fn delete_selected_rule(window: &MainWindow) -> Result<(), String> {
    let (_, rule) = selected_rule(window)?;
    let rules = profile::delete_file_rule_for_gui(window.get_profile_name().as_str(), &rule)?;
    set_rule_list(window, &rules);
    window.set_selected_rule("".into());
    window
        .set_status_message("Rule removed. The profile default remains the final fallback.".into());
    Ok(())
}

fn show_selected_rule(window: &MainWindow, label: &str) -> Result<(), String> {
    let (index, rule) = rule_from_label(window.get_profile_name().as_str(), label)?;
    select_rule(window, index, &rule)
}

fn save_selected_rule_options(window: &MainWindow) -> Result<(), String> {
    let (_, rule) = selected_rule(window)?;
    profile::update_file_rule_options_for_gui(
        window.get_profile_name().as_str(),
        &rule,
        profile::FileRuleOptions {
            pack: window.get_rule_pack(),
            optimize_meshes: window.get_rule_optimize_meshes(),
            optimize_textures: window.get_rule_optimize_textures(),
            convert_animations: window.get_rule_convert_animations(),
            compress_textures: window.get_rule_compress_textures(),
            generate_mipmaps: window.get_rule_generate_mipmaps(),
            rename_texture_references: window.get_rule_rename_texture_references(),
            optimize_mesh_data: window.get_rule_optimize_mesh_data(),
        },
    )
}

fn apply_profile_defaults(window: &MainWindow, name: &str) -> Result<(), String> {
    let defaults = profile::profile_defaults_for_gui(name)?;
    window.set_target_game(game_label(defaults.target_game).into());
    window.set_archive_operation(archive_operation_label(defaults.operations.archive).into());
    window.set_include_meshes(defaults.operations.assets.contains(&AssetOperation::Meshes));
    window.set_include_textures(
        defaults
            .operations
            .assets
            .contains(&AssetOperation::Textures),
    );
    window.set_include_animations(
        defaults
            .operations
            .assets
            .contains(&AssetOperation::Animations),
    );
    window.set_compress_textures(defaults.operations.compress_textures);
    window.set_generate_mipmaps(defaults.operations.generate_mipmaps);
    window.set_rename_texture_references(defaults.operations.rename_texture_references);
    window.set_optimize_mesh_data(defaults.operations.optimize_mesh_data);
    window.set_compress_archives(defaults.operations.compress_archives);
    window.set_make_dummy_plugins(defaults.operations.make_dummy_plugins);
    window.set_make_overrides(defaults.operations.make_overrides);
    window.set_texture_resize_summary(
        format!(
            "Default texture resize: {}",
            defaults.texture_resize_summary
        )
        .into(),
    );
    window.set_remove_packed_files(defaults.operations.remove_packed_files);
    window.set_profile_save_name(name.into());
    Ok(())
}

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

fn scope_for_input(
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

fn operations_from_window(window: &MainWindow) -> Result<JobOperations, String> {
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
    if assets.is_empty() && archive == ArchiveJobOperation::None {
        return Err("Choose at least one asset operation or BSA archive operation.".to_owned());
    }
    Ok(JobOperations {
        assets,
        archive,
        remove_packed_files: window.get_remove_packed_files(),
        compress_textures: window.get_compress_textures(),
        generate_mipmaps: window.get_generate_mipmaps(),
        rename_texture_references: window.get_rename_texture_references(),
        optimize_mesh_data: window.get_optimize_mesh_data(),
        compress_archives: window.get_compress_archives(),
        make_dummy_plugins: window.get_make_dummy_plugins(),
        make_overrides: window.get_make_overrides(),
    })
}

fn make_job(window: &MainWindow) -> Result<JobDraft, String> {
    let task_label = window.get_task().to_string();
    let task = task_from_label(&task_label)
        .ok_or_else(|| format!("Unsupported task choice: {task_label}"))?;
    let target_label = window.get_target_game().to_string();
    let target_game = game_from_label(&target_label)
        .ok_or_else(|| format!("Unsupported target game: {target_label}"))?;
    let operations = operations_from_window(window)?;

    let profile_name = window.get_profile_name().to_string();
    if profile_name.trim().is_empty() {
        return Err("Choose a profile before continuing.".to_owned());
    }

    Ok(JobDraft {
        task,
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

fn runtime_profile(job: &JobDraft) -> Result<crate::RuntimeProfile, String> {
    profile::runtime_profile_for_job(&job.profile_name, job.target_game, job.operations.clone())
}

fn update_scope_summary(window: &MainWindow) {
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

fn toggle_mod_folder(window: &MainWindow, path: &str) {
    let mut choices = mod_folder_choices(window);
    if let Some(choice) = choices.iter_mut().find(|choice| choice.path == path) {
        choice.selected = !choice.selected;
    }
    set_mod_folder_choices(window, choices);
    update_scope_summary(window);
}

fn launch_preview(window: &MainWindow, sender: &Sender<UiEvent>) {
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
    let input_paths = job.scope.folders();
    window.set_included_mods_summary(job.scope.summary().into());
    window.set_busy(true);
    window.set_progress_fraction(0.0);
    window.set_status_message(format!("Building the {} preview…", task_label(job.task)).into());
    let sender = sender.clone();
    thread::spawn(move || {
        let result = manager::preview_job(&input_paths, &runtime_profile);
        let _ = sender.send(UiEvent::PreviewFinished(result));
    });
}

fn schedule_preview(timer: &Timer, window: slint::Weak<MainWindow>, sender: Sender<UiEvent>) {
    timer.start(
        TimerMode::SingleShot,
        Duration::from_millis(350),
        move || {
            if let Some(window) = window.upgrade()
                && !window.get_busy()
            {
                launch_preview(&window, &sender);
            }
        },
    );
}

fn launch_run(window: &MainWindow, sender: &Sender<UiEvent>) {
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
    let input_paths = job.scope.folders();
    window.set_included_mods_summary(job.scope.summary().into());
    window.set_busy(true);
    window.set_progress_fraction(0.0);
    window.set_status_message(format!("Building a final {} preview…", task_label(job.task)).into());
    window.set_processing_summary("Checking the final processing plan before confirmation…".into());
    let sender = sender.clone();
    thread::spawn(move || {
        let result = manager::preview_job(&input_paths, &runtime_profile);
        let _ = sender.send(UiEvent::RunPreviewReady {
            result,
            job,
            input_paths,
            runtime_profile,
        });
    });
}

fn save_profile(window: &MainWindow) {
    let target_label = window.get_target_game().to_string();
    let target_game = match game_from_label(&target_label) {
        Some(game) => game,
        None => {
            window.set_status_message(format!("Unsupported target game: {target_label}").into());
            return;
        }
    };
    let operations = match operations_from_window(window) {
        Ok(operations) => operations,
        Err(error) => {
            window.set_status_message(error.into());
            return;
        }
    };
    let new_name = window.get_profile_save_name().to_string();
    match profile::save_profile_for_job(
        &new_name,
        window.get_profile_name().as_str(),
        target_game,
        operations,
    ) {
        Ok(names) => {
            set_profile_names(window, names);
            window.set_profile_name(new_name.clone().into());
            window.set_profile_save_name(new_name.into());
            window.set_selected_rule("".into());
            if let Err(error) = refresh_rules(window) {
                window.set_status_message(error.into());
                return;
            }
            window.set_status_message(
                "Profile saved. The current input and folder scope were not saved.".into(),
            );
        }
        Err(error) => window.set_status_message(error.into()),
    }
}

fn delete_profile(window: &MainWindow) {
    let name = window.get_profile_name().to_string();
    if message_box_yes_no(
        "Delete CAO profile",
        &format!("Delete the saved profile '{name}'?"),
        MessageBoxIcon::Warning,
        YesNo::No,
    ) != YesNo::Yes
    {
        return;
    }
    match profile::delete_profile_for_gui(&name) {
        Ok(names) => {
            set_profile_names(window, names.clone());
            if let Some(first) = names.first() {
                window.set_profile_name(first.as_str().into());
                window.set_profile_save_name(first.as_str().into());
                if let Err(error) = apply_profile_defaults(window, first) {
                    window.set_status_message(error.into());
                    return;
                }
                if let Err(error) = refresh_rules(window) {
                    window.set_status_message(error.into());
                    return;
                }
            }
            window.set_status_message(format!("Profile '{name}' deleted.").into());
        }
        Err(error) => window.set_status_message(error.into()),
    }
}

fn choose_folder(window: &MainWindow) {
    let initial = window.get_input_folder().to_string();
    if let Some(path) = tinyfiledialogs::select_folder_dialog("Choose a mod folder", &initial) {
        window.set_input_folder(path.into());
        update_scope_summary(window);
    }
}

fn task_changed(window: &MainWindow, label: &str) {
    let Some(task) = task_from_label(label) else {
        window.set_status_message(format!("Unsupported task choice: {label}").into());
        return;
    };
    window.set_task(task_label(task).into());
    match task {
        TaskKind::PrepareAssets => {
            window.set_archive_operation(archive_operation_label(ArchiveJobOperation::None).into());
            window.set_include_meshes(true);
            window.set_include_textures(true);
            window.set_include_animations(true);
        }
        TaskKind::ExtractArchive => {
            window.set_archive_operation(
                archive_operation_label(ArchiveJobOperation::Extract).into(),
            );
            window.set_include_meshes(false);
            window.set_include_textures(false);
            window.set_include_animations(false);
        }
        TaskKind::CreateArchive => {
            window
                .set_archive_operation(archive_operation_label(ArchiveJobOperation::Create).into());
            window.set_include_meshes(false);
            window.set_include_textures(false);
            window.set_include_animations(false);
        }
        TaskKind::Custom => {}
    }
}

fn handle_events(
    window: &slint::Weak<MainWindow>,
    receiver: &Receiver<UiEvent>,
    sender: &Sender<UiEvent>,
    current_preview: &Rc<RefCell<Option<manager::JobPreview>>>,
    live_report: &Rc<RefCell<manager::RunReport>>,
) {
    for event in receiver.try_iter() {
        let Some(window) = window.upgrade() else {
            return;
        };
        match event {
            UiEvent::PreviewFinished(Ok(preview)) => {
                window.set_preview_summary(preview.file_summary().into());
                window.set_preview_details(preview.file_details().into());
                window.set_processing_summary(preview.processing_summary().into());
                window.set_impact_summary(preview.impact_summary().into());
                window.set_example_paths(slint::ModelRc::new(slint::VecModel::from(
                    preview
                        .example_paths()
                        .into_iter()
                        .map(SharedString::from)
                        .collect::<Vec<_>>(),
                )));
                window.set_selected_rule_summary(
                    "Select an example path to see why its rule wins.".into(),
                );
                *current_preview.borrow_mut() = Some(preview);
                window.set_busy(false);
                window.set_status_message("Preview updated from CAO's processing rules.".into());
            }
            UiEvent::PreviewFinished(Err(error)) => {
                window.set_processing_summary(format!("Preview failed: {error}").into());
                window.set_busy(false);
                window.set_status_message("Preview failed; no files were changed.".into());
            }
            UiEvent::RunPreviewReady {
                result: Err(error), ..
            } => {
                window.set_processing_summary(format!("Run was not started: {error}").into());
                window.set_busy(false);
                window.set_progress_fraction(0.0);
                window.set_status_message("Final preview failed; no files were changed.".into());
            }
            UiEvent::RunPreviewReady {
                result: Ok(preview),
                job,
                input_paths,
                runtime_profile,
            } => {
                window.set_preview_summary(preview.file_summary().into());
                window.set_preview_details(preview.file_details().into());
                window.set_processing_summary(preview.processing_summary().into());
                window.set_impact_summary(preview.impact_summary().into());
                window.set_example_paths(slint::ModelRc::new(slint::VecModel::from(
                    preview
                        .example_paths()
                        .into_iter()
                        .map(SharedString::from)
                        .collect::<Vec<_>>(),
                )));
                window.set_selected_rule_summary(
                    "Select an example path to see why its rule wins.".into(),
                );
                *current_preview.borrow_mut() = Some(preview.clone());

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
                let review = format!(
                    "Task: {}\nProfile: {}\nTarget: {}\n{}\nOperations: {}\n\n{}\n\n{}\n\nSide effects:\n{}\n\nStart processing?",
                    task_label(job.task),
                    job.profile_name,
                    game_label(job.target_game),
                    job.scope.summary(),
                    operations,
                    preview.file_summary(),
                    preview.processing_summary(),
                    preview.impact_summary()
                );
                if message_box_yes_no(
                    "Review CAO job",
                    &review,
                    MessageBoxIcon::Warning,
                    YesNo::No,
                ) != YesNo::Yes
                {
                    window.set_busy(false);
                    window.set_progress_fraction(0.0);
                    window
                        .set_status_message("Run canceled. The preview is still available.".into());
                    continue;
                }

                window.set_progress_fraction(0.0);
                window.set_processing_summary(
                    "Processing: 0 completed · 0 skipped · 0 failed".into(),
                );
                let sender = sender.clone();
                thread::spawn(move || {
                    let result = manager::run_job(&input_paths, runtime_profile, |event| {
                        let _ = sender.send(UiEvent::RunProgress(event));
                    });
                    let _ = sender.send(UiEvent::RunFinished(result));
                });
            }
            UiEvent::RunProgress(event) => match event {
                manager::RunEvent::StageChanged { mod_path, stage } => {
                    window.set_progress_fraction(if stage == manager::RunStage::Finished {
                        1.0
                    } else {
                        0.0
                    });
                    window.set_status_message(
                        format!("{} — {mod_path}", run_stage_label(stage)).into(),
                    );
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
                        window.set_progress_fraction(fraction);
                    }
                    let progress = total.map_or_else(
                        || format!("{} · item {current}", run_stage_label(stage)),
                        |total| format!("{} · {current}/{total}", run_stage_label(stage)),
                    );
                    let message =
                        path.map_or(progress.clone(), |path| format!("{progress} — {path}"));
                    window.set_status_message(message.into());
                }
                manager::RunEvent::ItemFinished(outcome) => {
                    live_report.borrow_mut().record(&outcome);
                    window.set_processing_summary(live_report.borrow().summary().into());
                    if outcome.status == manager::WorkStatus::Failed {
                        window.set_status_message(
                            format!(
                                "Failed: {} — {}",
                                outcome.path,
                                outcome.message.unwrap_or_default()
                            )
                            .into(),
                        );
                    }
                }
                manager::RunEvent::BatchOutcome {
                    path,
                    status,
                    count,
                    message,
                    ..
                } => {
                    live_report.borrow_mut().record_batch(status, count);
                    window.set_processing_summary(live_report.borrow().summary().into());
                    window.set_status_message(format!("{message} — {path}").into());
                }
            },
            UiEvent::RunFinished(Ok(report)) => {
                *live_report.borrow_mut() = report.clone();
                window.set_progress_fraction(1.0);
                window.set_processing_summary(run_report_details(&report).into());
                window.set_busy(false);
                window.set_status_message(if report.failed == 0 {
                    "Processing finished. Review the counts below.".into()
                } else {
                    "Processing finished with failures. See the failure list below.".into()
                });
            }
            UiEvent::RunFinished(Err(error)) => {
                window.set_progress_fraction(0.0);
                window.set_busy(false);
                window.set_processing_summary(format!("Run failed: {error}").into());
                window.set_status_message(
                    "Processing failed. No further folders were started.".into(),
                );
            }
        }
    }
}

pub(super) fn run() -> Result<(), String> {
    logger::init()?;
    let profile_names = profile::profile_names_for_gui()?;
    let Some(initial_profile) = profile_names.first().cloned() else {
        return Err("CAO settings contain no profiles.".to_owned());
    };

    let window = MainWindow::new().map_err(|error| error.to_string())?;
    set_profile_names(&window, profile_names);
    window.set_profile_name(initial_profile.as_str().into());
    window.set_profile_save_name(initial_profile.as_str().into());
    apply_profile_defaults(&window, &initial_profile)?;
    refresh_rules(&window)?;
    update_scope_summary(&window);

    let (sender, receiver) = mpsc::channel::<UiEvent>();
    let weak_window = window.as_weak();
    let current_preview = Rc::new(RefCell::new(None));
    let timer_preview = current_preview.clone();
    let live_report = Rc::new(RefCell::new(manager::RunReport::default()));
    let timer_report = live_report.clone();
    let timer_sender = sender.clone();
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_millis(100), move || {
        handle_events(
            &weak_window,
            &receiver,
            &timer_sender,
            &timer_preview,
            &timer_report,
        );
    });

    let preview_debounce = Rc::new(Timer::default());
    let configuration_window = window.as_weak();
    let configuration_timer = preview_debounce.clone();
    let configuration_sender = sender.clone();
    window.on_configuration_changed(move || {
        if let Some(window) = configuration_window.upgrade() {
            schedule_preview(
                &configuration_timer,
                window.as_weak(),
                configuration_sender.clone(),
            );
        }
    });

    let browse_window = window.as_weak();
    let browse_timer = preview_debounce.clone();
    let browse_sender = sender.clone();
    window.on_choose_folder(move || {
        if let Some(window) = browse_window.upgrade() {
            choose_folder(&window);
            schedule_preview(&browse_timer, window.as_weak(), browse_sender.clone());
        }
    });

    let preview_window = window.as_weak();
    let preview_sender = sender.clone();
    window.on_preview_job(move || {
        if let Some(window) = preview_window.upgrade() {
            launch_preview(&window, &preview_sender);
        }
    });

    let run_window = window.as_weak();
    let run_sender = sender.clone();
    let run_report = live_report.clone();
    window.on_run_job(move || {
        if let Some(window) = run_window.upgrade() {
            *run_report.borrow_mut() = manager::RunReport::default();
            launch_run(&window, &run_sender);
        }
    });

    let save_window = window.as_weak();
    let save_timer = preview_debounce.clone();
    let save_sender = sender.clone();
    window.on_save_profile(move || {
        if let Some(window) = save_window.upgrade() {
            save_profile(&window);
            schedule_preview(&save_timer, window.as_weak(), save_sender.clone());
        }
    });

    let delete_window = window.as_weak();
    let profile_delete_timer = preview_debounce.clone();
    let profile_delete_sender = sender.clone();
    window.on_delete_profile(move || {
        if let Some(window) = delete_window.upgrade() {
            delete_profile(&window);
            schedule_preview(
                &profile_delete_timer,
                window.as_weak(),
                profile_delete_sender.clone(),
            );
        }
    });

    let profile_window = window.as_weak();
    window.on_profile_changed(move |name| {
        if let Some(window) = profile_window.upgrade() {
            let name = name.to_string();
            window.set_profile_save_name(name.clone().into());
            window.set_selected_rule("".into());
            match apply_profile_defaults(&window, &name) {
                Ok(()) => {
                    if let Err(error) = refresh_rules(&window) {
                        window.set_status_message(error.into());
                        return;
                    }
                    window.set_status_message(format!("Loaded profile '{name}'.").into());
                }
                Err(error) => window.set_status_message(error.into()),
            }
        }
    });

    let task_window = window.as_weak();
    window.on_task_changed(move |label| {
        if let Some(window) = task_window.upgrade() {
            task_changed(&window, label.as_str());
        }
    });

    let scope_window = window.as_weak();
    window.on_scope_changed(move |_| {
        if let Some(window) = scope_window.upgrade() {
            update_scope_summary(&window);
        }
    });

    let mod_folder_window = window.as_weak();
    window.on_mod_folder_toggled(move |path| {
        if let Some(window) = mod_folder_window.upgrade() {
            toggle_mod_folder(&window, path.as_str());
        }
    });

    let remove_window = window.as_weak();
    window.on_remove_packed_files_changed(move |_| {
        if let Some(window) = remove_window.upgrade() {
            if window.get_remove_packed_files() {
                window.set_impact_summary(
                    "CAO will remove loose files that were successfully packed into a BSA.".into(),
                );
            } else {
                window.set_impact_summary("Loose files will remain after archive creation.".into());
            }
        }
    });

    let add_rule_window = window.as_weak();
    let add_rule_timer = preview_debounce.clone();
    let add_rule_sender = sender.clone();
    window.on_add_rule(move || {
        if let Some(window) = add_rule_window.upgrade() {
            match add_rule(&window) {
                Ok(()) => {
                    window.set_status_message("Rule added after the existing rules.".into());
                    schedule_preview(&add_rule_timer, window.as_weak(), add_rule_sender.clone());
                }
                Err(error) => window.set_status_message(error.into()),
            }
        }
    });

    let selected_rule_window = window.as_weak();
    window.on_rule_selected(move |label| {
        if let Some(window) = selected_rule_window.upgrade()
            && let Err(error) = show_selected_rule(&window, label.as_str())
        {
            window.set_status_message(error.into());
        }
    });

    let move_up_window = window.as_weak();
    let move_up_timer = preview_debounce.clone();
    let move_up_sender = sender.clone();
    window.on_move_rule_up(move || {
        if let Some(window) = move_up_window.upgrade() {
            match move_selected_rule(&window, RuleMove::Up) {
                Ok(()) => {
                    schedule_preview(&move_up_timer, window.as_weak(), move_up_sender.clone())
                }
                Err(error) => window.set_status_message(error.into()),
            }
        }
    });

    let move_down_window = window.as_weak();
    let move_down_timer = preview_debounce.clone();
    let move_down_sender = sender.clone();
    window.on_move_rule_down(move || {
        if let Some(window) = move_down_window.upgrade() {
            match move_selected_rule(&window, RuleMove::Down) {
                Ok(()) => {
                    schedule_preview(&move_down_timer, window.as_weak(), move_down_sender.clone())
                }
                Err(error) => window.set_status_message(error.into()),
            }
        }
    });

    let delete_rule_window = window.as_weak();
    let delete_rule_timer = preview_debounce.clone();
    let delete_rule_sender = sender.clone();
    window.on_delete_rule(move || {
        if let Some(window) = delete_rule_window.upgrade() {
            let selected = window.get_selected_rule().to_string();
            if selected.is_empty()
                || message_box_yes_no(
                    "Remove file rule",
                    &format!("Remove selected rule '{selected}'?"),
                    MessageBoxIcon::Warning,
                    YesNo::No,
                ) != YesNo::Yes
            {
                return;
            }
            match delete_selected_rule(&window) {
                Ok(()) => schedule_preview(
                    &delete_rule_timer,
                    window.as_weak(),
                    delete_rule_sender.clone(),
                ),
                Err(error) => window.set_status_message(error.into()),
            }
        }
    });

    let save_rule_window = window.as_weak();
    let save_rule_timer = preview_debounce.clone();
    let save_rule_sender = sender.clone();
    window.on_save_rule_options(move || {
        if let Some(window) = save_rule_window.upgrade() {
            match save_selected_rule_options(&window) {
                Ok(()) => {
                    window.set_status_message(
                        "Selected rule settings saved to the active profile.".into(),
                    );
                    schedule_preview(&save_rule_timer, window.as_weak(), save_rule_sender.clone());
                }
                Err(error) => window.set_status_message(error.into()),
            }
        }
    });

    let example_window = window.as_weak();
    let example_preview = current_preview.clone();
    window.on_example_selected(move |path| {
        if let Some(window) = example_window.upgrade() {
            let explanation = example_preview
                .borrow()
                .as_ref()
                .and_then(|preview| preview.explanation_for_path(path.as_str()));
            if let Some(explanation) = explanation {
                window.set_selected_rule_summary(explanation.into());
            }
        }
    });

    window.run().map_err(|error| error.to_string())?;
    drop(timer);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicUsize, Ordering},
    };

    use super::{JobScope, scope_for_input};

    struct TempDirectory(PathBuf);

    impl TempDirectory {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "cao-gui-scope-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).expect("create temp scope folder");
            Self(path)
        }
    }

    impl Drop for TempDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn parent_scope_contains_only_the_selected_child_mod_folders() {
        let parent = TempDirectory::new();
        let selected = parent.0.join("Selected Mod");
        let excluded = parent.0.join("Other Folder");
        fs::create_dir(&selected).unwrap();
        fs::create_dir(&excluded).unwrap();

        let scope = scope_for_input(
            parent.0.to_str().unwrap(),
            true,
            Some(vec![selected.clone()]),
        )
        .expect("build explicit parent scope");

        assert!(
            matches!(scope, JobScope::ParentWithModFolders { ref folders, .. } if folders == &[selected])
        );
        assert!(!scope.summary().contains("Other Folder"));
    }
}
