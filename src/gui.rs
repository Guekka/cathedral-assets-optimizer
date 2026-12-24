use std::{
    cell::RefCell,
    fs,
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::Duration,
};

use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use tinyfiledialogs::{MessageBoxIcon, YesNo, message_box_ok, message_box_yes_no};

use crate::{
    logger, manager,
    profile::{
        self, ArchiveJobOperation, AssetOperation, FilePatternKind, FileRule, Game, GuiPreferences,
        GuiTheme, JobOperations, OptimizationMode, QuickTask, RuleMove, TextureResizeOptions,
        Workspace,
    },
};

slint::include_modules!();

const DEFAULT_RULE_CONTEXT: &str = "Everything else (default)";
const DOCUMENTATION_URL: &str = "https://www.nexusmods.com/skyrimspecialedition/mods/23316";
const DISCORD_URL: &str = "https://discord.gg/SwfTzHGQcy";
const DONATION_URL: &str = "https://ko-fi.com/guekka";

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
    quick_task: Option<QuickTask>,
    profile_name: String,
    scope: JobScope,
    target_game: Game,
    operations: JobOperations,
}

enum UiEvent {
    PreviewProgress(manager::PreviewProgress),
    PreviewFinished(Result<manager::JobPreview, String>),
    RunPreviewReady {
        result: Box<Result<manager::JobPreview, String>>,
        job: JobDraft,
        input_paths: Vec<PathBuf>,
        runtime_profile: crate::RuntimeProfile,
    },
    RunProgress(manager::RunEvent),
    RunFinished(Result<manager::RunReport, String>),
}

struct UiEventState {
    current_preview: Rc<RefCell<Option<manager::JobPreview>>>,
    live_report: Rc<RefCell<manager::RunReport>>,
    run_cancellation: Rc<RefCell<Option<Arc<AtomicBool>>>>,
}

fn quick_task_from_label(label: &str) -> Option<QuickTask> {
    match label {
        "Prepare Skyrim assets" => Some(QuickTask::PrepareSkyrimAssets),
        "Extract BSAs" => Some(QuickTask::ExtractBsa),
        "Create BSAs" => Some(QuickTask::CreateBsa),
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

fn workspace_from_label(label: &str) -> Option<Workspace> {
    match label {
        "Quick tasks" => Some(Workspace::QuickTasks),
        "Customize" => Some(Workspace::Customize),
        _ => None,
    }
}

fn workspace_label(workspace: Workspace) -> &'static str {
    match workspace {
        Workspace::QuickTasks => "Quick tasks",
        Workspace::Customize => "Customize",
    }
}

fn quick_task_label(task: QuickTask) -> &'static str {
    match task {
        QuickTask::PrepareSkyrimAssets => "Prepare Skyrim assets",
        QuickTask::ExtractBsa => "Extract BSAs",
        QuickTask::CreateBsa => "Create BSAs",
    }
}

fn job_task_label(job: &JobDraft) -> &'static str {
    job.quick_task
        .map_or_else(|| task_label(job.task), quick_task_label)
}

fn gui_theme_from_toggle(dark: bool) -> GuiTheme {
    if dark {
        GuiTheme::Dark
    } else {
        GuiTheme::Light
    }
}

fn gui_theme_is_dark(theme: GuiTheme) -> bool {
    theme == GuiTheme::Dark
}

fn resize_mode_label(mode: u8) -> &'static str {
    match mode {
        0 => "No resize",
        1 => "By ratio",
        2 => "By fixed size",
        _ => "No resize",
    }
}

fn resize_options_from_values(
    mode: &str,
    ratio: i32,
    width: i32,
    height: i32,
    minimum_enabled: bool,
    min_width: i32,
    min_height: i32,
) -> Result<TextureResizeOptions, String> {
    match mode {
        "No resize" => Ok(TextureResizeOptions::default()),
        "By ratio" => Ok(TextureResizeOptions {
            mode: 1,
            ratio: u8::try_from(ratio).map_err(|error| format!("invalid resize ratio: {error}"))?,
            min_width: if minimum_enabled {
                u32::try_from(min_width)
                    .map_err(|error| format!("invalid minimum resize width: {error}"))?
            } else {
                0
            },
            min_height: if minimum_enabled {
                u32::try_from(min_height)
                    .map_err(|error| format!("invalid minimum resize height: {error}"))?
            } else {
                0
            },
            ..TextureResizeOptions::default()
        }),
        "By fixed size" => Ok(TextureResizeOptions {
            mode: 2,
            width: u32::try_from(width)
                .map_err(|error| format!("invalid resize width: {error}"))?,
            height: u32::try_from(height)
                .map_err(|error| format!("invalid resize height: {error}"))?,
            ..TextureResizeOptions::default()
        }),
        other => Err(format!("Unsupported texture resize mode: {other}")),
    }
}

fn set_default_resize_controls(window: &MainWindow, options: TextureResizeOptions) {
    window.set_resize_mode(resize_mode_label(options.mode).into());
    window.set_resize_ratio(i32::from(options.ratio.max(2)));
    window.set_resize_width(if options.width == 0 {
        2048
    } else {
        options.width.min(i32::MAX as u32) as i32
    });
    window.set_resize_height(if options.height == 0 {
        2048
    } else {
        options.height.min(i32::MAX as u32) as i32
    });
    window.set_resize_min_enabled(options.min_width > 0 || options.min_height > 0);
    window.set_resize_min_width(if options.min_width == 0 {
        4
    } else {
        options.min_width.min(i32::MAX as u32) as i32
    });
    window.set_resize_min_height(if options.min_height == 0 {
        4
    } else {
        options.min_height.min(i32::MAX as u32) as i32
    });
}

fn set_rule_resize_controls(window: &MainWindow, options: TextureResizeOptions) {
    window.set_rule_resize_mode(resize_mode_label(options.mode).into());
    window.set_rule_resize_ratio(i32::from(options.ratio.max(2)));
    window.set_rule_resize_width(if options.width == 0 {
        2048
    } else {
        options.width.min(i32::MAX as u32) as i32
    });
    window.set_rule_resize_height(if options.height == 0 {
        2048
    } else {
        options.height.min(i32::MAX as u32) as i32
    });
    window.set_rule_resize_min_enabled(options.min_width > 0 || options.min_height > 0);
    window.set_rule_resize_min_width(if options.min_width == 0 {
        4
    } else {
        options.min_width.min(i32::MAX as u32) as i32
    });
    window.set_rule_resize_min_height(if options.min_height == 0 {
        4
    } else {
        options.min_height.min(i32::MAX as u32) as i32
    });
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
        manager::RunStage::Cancelled => "Stopped",
    }
}

fn run_report_details(report: &manager::RunReport) -> String {
    let heading = if report.cancelled {
        "Run stopped; partial results"
    } else {
        "Run results"
    };
    let mut details = format!("{heading}: {}", report.summary());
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

fn rule_impact_summary(preview: &manager::JobPreview, selected: Option<usize>) -> String {
    let impacts = &preview.files.rule_impacts;
    let Some(default_index) = impacts.len().checked_sub(1) else {
        return "The file-rule impact preview is unavailable.".to_owned();
    };
    let index = selected.unwrap_or(default_index);
    let Some(impact) = impacts.get(index) else {
        return "The selected file rule is no longer available.".to_owned();
    };
    let shadowed = impact.matching_files.saturating_sub(impact.applied_files);
    let mut summary = if index == default_index {
        format!(
            "Default settings apply to {} file(s).",
            impact.applied_files
        )
    } else if impact.matching_files == 0 {
        "No files in the selected input match this rule.".to_owned()
    } else if impact.applied_files == 0 {
        format!(
            "This rule matches {} file(s), but earlier rules handle all of them.",
            impact.matching_files
        )
    } else {
        let mut summary = format!("This rule is used by {} file(s).", impact.applied_files);
        if shadowed > 0 {
            summary.push_str(&format!(
                " It also matches {shadowed} file(s) handled by earlier rules."
            ));
        }
        summary
    };
    if index != default_index
        && let Some(default) = impacts.get(default_index)
    {
        summary.push_str(&format!(
            "\nDefault settings apply to {} other file(s).",
            default.applied_files
        ));
    }
    if !impact.example_paths.is_empty() {
        summary.push_str(&format!("\nExamples: {}", impact.example_paths.join(", ")));
    }
    if !impact.overridden_example_paths.is_empty() {
        summary.push_str(&format!(
            "\nAlso matched but overridden: {}",
            impact.overridden_example_paths.join(", ")
        ));
    }
    summary
}

fn update_preview_windows(
    main_window: &MainWindow,
    workflow_window: &WorkflowWindow,
    preview: &manager::JobPreview,
) {
    let impact = rule_impact_summary(preview, selected_rule_index(main_window));
    if main_window.get_workspace() == "Customize" {
        set_rule_list_with_impact(main_window, preview);
    }
    main_window.set_rule_impact_summary(impact.clone().into());
    workflow_window.set_preview_summary(preview.file_summary().into());
    workflow_window.set_preview_details(preview.file_details().into());
    workflow_window.set_processing_summary(preview.processing_summary().into());
    workflow_window.set_impact_summary(preview.impact_summary().into());
    workflow_window.set_rule_impact_summary(impact.into());
    workflow_window.set_example_paths(ModelRc::new(VecModel::from(
        preview
            .example_paths()
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    )));
    workflow_window
        .set_selected_rule_summary("Select an example path to see why its rule wins.".into());
}

fn selected_rule_index(window: &MainWindow) -> Option<usize> {
    let label = window.get_selected_rule().to_string();
    if label.is_empty() {
        None
    } else {
        rule_from_label(window.get_profile_name().as_str(), &label)
            .ok()
            .map(|(index, _)| index)
    }
}

fn update_sample_rule_preview(window: &MainWindow, sample: &str) {
    if sample.trim().is_empty() {
        window.set_sample_result("Enter a relative path to preview rule matching.".into());
        return;
    }
    let profile = match profile::runtime_profile_for_name(window.get_profile_name().as_str()) {
        Ok((_, profile)) => profile,
        Err(error) => {
            window.set_sample_result(error.into());
            return;
        }
    };
    match manager::explain_rule_for_path(&profile, sample, selected_rule_index(window)) {
        Ok(explanation) => window.set_sample_result(explanation.into()),
        Err(error) => window.set_sample_result(error.into()),
    }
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

fn gui_preferences_from_window(window: &MainWindow) -> Result<GuiPreferences, String> {
    let workspace_label = window.get_workspace().to_string();
    let workspace = workspace_from_label(&workspace_label)
        .ok_or_else(|| format!("Unsupported workspace: {workspace_label}"))?;
    let target_label = window.get_quick_target_game().to_string();
    let quick_target_game = game_from_label(&target_label)
        .ok_or_else(|| format!("Unsupported quick-task game: {target_label}"))?;
    let selected_pattern = if workspace != Workspace::Customize {
        profile::gui_preferences_for_gui()?.selected_pattern
    } else if window.get_selected_rule().is_empty() {
        "*".to_owned()
    } else {
        selected_rule(window)?.1.pattern
    };
    Ok(GuiPreferences {
        workspace,
        quick_target_game,
        theme: gui_theme_from_toggle(window.get_dark_theme()),
        selected_pattern,
    })
}

fn save_gui_preferences(window: &MainWindow) -> Result<(), String> {
    profile::save_gui_preferences_for_gui(gui_preferences_from_window(window)?)
}

fn reset_selected_rule_preference(window: &MainWindow) -> Result<(), String> {
    let mut preferences = gui_preferences_from_window(window)?;
    preferences.selected_pattern = "*".to_owned();
    profile::save_gui_preferences_for_gui(preferences)
}

fn save_run_context(window: &MainWindow) -> Result<(), String> {
    let mut run_context = profile::run_context_for_gui()?;
    run_context.input_path = window.get_input_folder().to_string();
    run_context.optimization_mode = if window.get_several_mods() {
        OptimizationMode::SeveralMods
    } else {
        OptimizationMode::SingleMod
    };
    profile::save_run_context_for_gui(run_context)
}

fn restore_rule_context(window: &MainWindow, pattern: &str) -> Result<(), String> {
    if pattern.is_empty() || pattern == "*" {
        return show_selected_rule(window, DEFAULT_RULE_CONTEXT);
    }
    let rules = profile::file_rules_for_gui(window.get_profile_name().as_str())?;
    if let Some((index, rule)) = rules
        .iter()
        .enumerate()
        .find(|(_, rule)| rule.pattern == pattern)
    {
        select_rule(window, index, rule)
    } else {
        show_selected_rule(window, DEFAULT_RULE_CONTEXT)
    }
}

fn activate_workspace(window: &MainWindow, label: &str) -> Result<(), String> {
    let workspace =
        workspace_from_label(label).ok_or_else(|| format!("Unsupported workspace: {label}"))?;
    let previous_preferences = profile::gui_preferences_for_gui()?;
    window.set_workspace(workspace_label(workspace).into());
    if workspace == Workspace::Customize {
        restore_rule_context(window, &previous_preferences.selected_pattern)?;
    } else {
        show_selected_rule(window, DEFAULT_RULE_CONTEXT)?;
    }
    save_gui_preferences(window)?;
    window.set_status_message(format!("Switched to the {label} workspace.").into());
    Ok(())
}

fn rule_label(index: usize, rule: &FileRule) -> String {
    let description = match rule.kind {
        FilePatternKind::FolderAndExtension => {
            let folder = if rule.folder.is_empty() {
                "Any folder".to_owned()
            } else {
                rule.folder.clone()
            };
            let extension = if rule.extension.is_empty() {
                "any extension".to_owned()
            } else {
                format!("*{}", rule.extension)
            };
            format!("{folder} · {extension}")
        }
        FilePatternKind::Glob => format!("glob · {}", rule.pattern),
        FilePatternKind::RegularExpression => format!("regex · {}", rule.pattern),
    };
    let label = if rule.name.is_empty() {
        description
    } else {
        format!("{} · {description}", rule.name)
    };
    format!("{:02}. {label}", index + 1)
}

fn set_rule_list(window: &MainWindow, rules: &[FileRule]) {
    let labels = rules
        .iter()
        .enumerate()
        .map(|(index, rule)| rule_label(index, rule))
        .collect::<Vec<_>>();
    let entries = labels
        .iter()
        .map(|label| RuleListEntry {
            key: label.as_str().into(),
            label: label.as_str().into(),
            count: "".into(),
        })
        .collect::<Vec<_>>();
    let mut contexts = vec![SharedString::from(DEFAULT_RULE_CONTEXT)];
    contexts.extend(labels.into_iter().map(SharedString::from));
    window.set_profile_rules(ModelRc::new(VecModel::from(entries)));
    window.set_rule_contexts(ModelRc::new(VecModel::from(contexts)));
    window.set_default_rule_count("".into());
}

fn set_rule_list_with_impact(window: &MainWindow, preview: &manager::JobPreview) {
    let Ok(rules) = profile::file_rules_for_gui(window.get_profile_name().as_str()) else {
        return;
    };
    let entries = rules
        .iter()
        .enumerate()
        .map(|(index, rule)| {
            let label: SharedString = rule_label(index, rule).into();
            let count = preview
                .files
                .rule_impacts
                .get(index)
                .map_or_else(String::new, |impact| {
                    format!("{} file(s)", impact.applied_files)
                });
            RuleListEntry {
                key: label.clone(),
                label,
                count: count.into(),
            }
        })
        .collect::<Vec<_>>();
    let default_count = preview
        .files
        .rule_impacts
        .get(rules.len())
        .map_or_else(String::new, |impact| {
            format!("{} file(s)", impact.applied_files)
        });
    window.set_profile_rules(ModelRc::new(VecModel::from(entries)));
    window.set_default_rule_count(default_count.into());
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
    let label = rule_label(index, rule);
    window.set_selected_rule(label.clone().into());
    window.set_rule_copy_source(label.clone().into());
    window.set_settings_context(label.into());
    window.set_rule_name(rule.name.as_str().into());
    window.set_rule_folder(rule.folder.as_str().into());
    window.set_rule_extension(rule.extension.as_str().into());
    window.set_rule_pattern(rule.pattern.as_str().into());
    window.set_rule_kind(
        match rule.kind {
            FilePatternKind::FolderAndExtension => "Folder + extension",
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
    set_rule_resize_controls(window, options.texture_resize);
    window.set_rule_resize_summary(details.texture_resize_summary.into());
    Ok(())
}

fn rule_from_editor(window: &MainWindow) -> Result<FileRule, String> {
    let kind_label = window.get_rule_kind().to_string();
    let name = window.get_rule_name().to_string();
    match kind_label.as_str() {
        "Folder + extension" => profile::make_file_rule(
            FilePatternKind::FolderAndExtension,
            "",
            &name,
            window.get_rule_folder().as_str(),
            window.get_rule_extension().as_str(),
        ),
        "Glob" | "Regular expression" => {
            let pattern = window.get_rule_pattern().trim().to_owned();
            profile::make_file_rule(
                if kind_label == "Glob" {
                    FilePatternKind::Glob
                } else {
                    FilePatternKind::RegularExpression
                },
                &pattern,
                &name,
                "",
                "",
            )
        }
        _ => Err(format!("Unsupported file pattern editor: {kind_label}")),
    }
}

fn add_rule(window: &MainWindow) -> Result<(), String> {
    let rule = rule_from_editor(window)?;
    let copy_source = window.get_rule_copy_source().to_string();
    let copy_from = if copy_source == DEFAULT_RULE_CONTEXT {
        None
    } else {
        Some(rule_from_label(window.get_profile_name().as_str(), &copy_source)?.1)
    };
    let rules = profile::add_file_rule_for_gui(
        window.get_profile_name().as_str(),
        rule,
        copy_from.as_ref(),
    )?;
    set_rule_list(window, &rules);
    if let Some((index, first)) = rules.iter().enumerate().next() {
        select_rule(window, index, first)?;
    }
    Ok(())
}

fn edit_selected_rule(window: &MainWindow) -> Result<(), String> {
    let (_, old_rule) = selected_rule(window)?;
    let new_rule = rule_from_editor(window)?;
    let rules = profile::update_file_rule_for_gui(
        window.get_profile_name().as_str(),
        &old_rule,
        new_rule.clone(),
    )?;
    set_rule_list(window, &rules);
    if let Some((index, updated)) = rules
        .iter()
        .enumerate()
        .find(|(_, rule)| **rule == new_rule)
    {
        select_rule(window, index, updated)?;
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
    show_selected_rule(window, DEFAULT_RULE_CONTEXT)?;
    window
        .set_status_message("Rule removed. The profile default remains the final fallback.".into());
    Ok(())
}

fn show_selected_rule(window: &MainWindow, label: &str) -> Result<(), String> {
    if label == DEFAULT_RULE_CONTEXT {
        window.set_selected_rule("".into());
        window.set_rule_copy_source(DEFAULT_RULE_CONTEXT.into());
        window.set_settings_context(DEFAULT_RULE_CONTEXT.into());
        let defaults = profile::profile_defaults_for_gui(window.get_profile_name().as_str())?;
        window.set_rule_pack(defaults.operations.pack);
        window
            .set_rule_optimize_meshes(defaults.operations.assets.contains(&AssetOperation::Meshes));
        window.set_rule_optimize_textures(
            defaults
                .operations
                .assets
                .contains(&AssetOperation::Textures),
        );
        window.set_rule_convert_animations(
            defaults
                .operations
                .assets
                .contains(&AssetOperation::Animations),
        );
        window.set_rule_compress_textures(defaults.operations.compress_textures);
        window.set_rule_generate_mipmaps(defaults.operations.generate_mipmaps);
        window.set_rule_rename_texture_references(defaults.operations.rename_texture_references);
        window.set_rule_optimize_mesh_data(defaults.operations.optimize_mesh_data);
        set_rule_resize_controls(window, defaults.texture_resize);
        window.set_rule_resize_summary(defaults.texture_resize_summary.into());
        return Ok(());
    }
    let (index, rule) = rule_from_label(window.get_profile_name().as_str(), label)?;
    select_rule(window, index, &rule)
}

fn save_selected_rule_options(window: &MainWindow) -> Result<(), String> {
    if window.get_selected_rule().is_empty() {
        return Ok(());
    }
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
            texture_resize: resize_options_from_values(
                window.get_rule_resize_mode().as_str(),
                window.get_rule_resize_ratio(),
                window.get_rule_resize_width(),
                window.get_rule_resize_height(),
                window.get_rule_resize_min_enabled(),
                window.get_rule_resize_min_width(),
                window.get_rule_resize_min_height(),
            )?,
        },
    )
}

fn apply_profile_defaults(window: &MainWindow, name: &str) -> Result<(), String> {
    let defaults = profile::profile_defaults_for_gui(name)?;
    window.set_selected_rule("".into());
    window.set_settings_context(DEFAULT_RULE_CONTEXT.into());
    window.set_target_game(game_label(defaults.target_game).into());
    window.set_archive_operation(archive_operation_label(defaults.operations.archive).into());
    window.set_pack_by_default(defaults.operations.pack);
    window.set_bsa_max_size_mb(defaults.operations.bsa_max_size_mb.min(1_000_000) as i32);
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
    set_default_resize_controls(window, defaults.texture_resize);
    window.set_texture_resize_summary(
        format!(
            "Default texture resize: {}",
            defaults.texture_resize_summary
        )
        .into(),
    );
    window.set_remove_packed_files(defaults.operations.remove_packed_files);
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

fn make_job(window: &MainWindow) -> Result<JobDraft, String> {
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

fn runtime_profile(job: &JobDraft) -> Result<crate::RuntimeProfile, String> {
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

fn launch_preview(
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

fn schedule_preview(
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

fn launch_run(window: &MainWindow, workflow_window: &WorkflowWindow, sender: &Sender<UiEvent>) {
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

fn save_profile(window: &MainWindow, profile_manager: &ProfileManagerWindow) {
    if let Err(error) = save_run_context(window) {
        window.set_status_message(error.into());
        return;
    }
    if let Err(error) = save_selected_rule_options(window) {
        window.set_status_message(error.into());
        return;
    }
    let target_label = profile_manager.get_target_game().to_string();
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
    let new_name = profile_manager.get_profile_save_name().to_string();
    match profile::save_profile_for_job(
        &new_name,
        window.get_profile_name().as_str(),
        target_game,
        operations,
    ) {
        Ok(names) => {
            set_profile_names(window, names);
            window.set_profile_name(new_name.clone().into());
            window.set_target_game(game_label(target_game).into());
            profile_manager.set_current_profile(new_name.clone().into());
            profile_manager.set_profile_save_name(new_name.into());
            profile_manager.set_target_game(game_label(target_game).into());
            window.set_selected_rule("".into());
            if let Err(error) = refresh_rules(window) {
                window.set_status_message(error.into());
                return;
            }
            if let Err(error) = show_selected_rule(window, DEFAULT_RULE_CONTEXT) {
                window.set_status_message(error.into());
                return;
            }
            if let Err(error) = reset_selected_rule_preference(window) {
                window.set_status_message(error.into());
                return;
            }
            window.set_status_message(
                "Profile processing settings saved. Input path, scope, and dry run are shared across profiles.".into(),
            );
        }
        Err(error) => window.set_status_message(error.into()),
    }
}

fn delete_profile(window: &MainWindow, profile_manager: &ProfileManagerWindow) {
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
                if let Err(error) = profile::select_profile_for_gui(first) {
                    window.set_status_message(error.into());
                    return;
                }
                window.set_profile_name(first.as_str().into());
                if let Err(error) = apply_profile_defaults(window, first) {
                    window.set_status_message(error.into());
                    return;
                }
                if let Err(error) = refresh_rules(window) {
                    window.set_status_message(error.into());
                    return;
                }
                if let Err(error) = show_selected_rule(window, DEFAULT_RULE_CONTEXT) {
                    window.set_status_message(error.into());
                    return;
                }
                if let Err(error) = reset_selected_rule_preference(window) {
                    window.set_status_message(error.into());
                    return;
                }
                profile_manager.set_current_profile(first.as_str().into());
                profile_manager.set_profile_save_name(first.as_str().into());
                profile_manager.set_target_game(window.get_target_game());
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

fn open_external_url(url: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = Command::new("rundll32");
        command.arg("url.dll,FileProtocolHandler");
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = Command::new("open");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = Command::new("xdg-open");

    command
        .arg(url)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("Failed to open {url}: {error}"))
}

fn open_local_path(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let mut command = Command::new("explorer");
    #[cfg(target_os = "macos")]
    let mut command = Command::new("open");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = Command::new("xdg-open");

    command
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("Failed to open {}: {error}", path.display()))
}

fn import_profile(
    window: &MainWindow,
    profile_manager: &ProfileManagerWindow,
) -> Result<(), String> {
    let Some(path) = tinyfiledialogs::open_file_dialog(
        "Import CAO profile",
        "",
        Some((&["*.json"], "CAO profiles (*.json)")),
    ) else {
        return Ok(());
    };
    let (name, _) = profile::import_profile_for_gui(Path::new(&path))?;
    set_profile_names(window, profile::profile_names_for_gui()?);
    window.set_profile_name(name.as_str().into());
    apply_profile_defaults(window, &name)?;
    refresh_rules(window)?;
    show_selected_rule(window, DEFAULT_RULE_CONTEXT)?;
    reset_selected_rule_preference(window)?;
    profile_manager.set_current_profile(name.as_str().into());
    profile_manager.set_profile_save_name(name.as_str().into());
    profile_manager.set_target_game(window.get_target_game());
    window.set_status_message(format!("Imported profile '{name}'.").into());
    Ok(())
}

fn export_profile(window: &MainWindow) -> Result<(), String> {
    let name = window.get_profile_name().to_string();
    let default_path = format!("{name}.json");
    let Some(path) = tinyfiledialogs::save_file_dialog_with_filter(
        "Export CAO profile",
        &default_path,
        &["*.json"],
        "CAO profiles (*.json)",
    ) else {
        return Ok(());
    };
    profile::export_profile_for_gui(&name, Path::new(&path))?;
    window.set_status_message(format!("Exported profile '{name}'.").into());
    Ok(())
}

fn handle_events(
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

pub(super) fn run() -> Result<(), String> {
    logger::init()?;
    let preferences = profile::gui_preferences_for_gui()?;
    let run_context = profile::run_context_for_gui()?;
    let profile_names = profile::profile_names_for_gui()?;
    let Some(initial_profile) = profile_names.first().cloned() else {
        return Err("CAO settings contain no profiles.".to_owned());
    };
    let current_profile = profile::current_profile_name_for_gui()?;
    let initial_profile = if profile_names.contains(&current_profile) {
        current_profile.clone()
    } else {
        initial_profile
    };

    let window = MainWindow::new().map_err(|error| error.to_string())?;
    let profile_manager = ProfileManagerWindow::new().map_err(|error| error.to_string())?;
    let workflow_window = WorkflowWindow::new().map_err(|error| error.to_string())?;
    let profile_manager_weak = profile_manager.as_weak();
    let workflow_weak = workflow_window.as_weak();
    set_profile_names(&window, profile_names);
    window.set_profile_name(initial_profile.as_str().into());
    window.set_workspace(workspace_label(preferences.workspace).into());
    window.set_quick_target_game(game_label(preferences.quick_target_game).into());
    window.set_dark_theme(gui_theme_is_dark(preferences.theme));
    window
        .global::<CAOTheme>()
        .set_dark(gui_theme_is_dark(preferences.theme));
    window.global::<CAOTheme>().invoke_apply();
    profile_manager.set_current_profile(initial_profile.as_str().into());
    profile_manager.set_profile_save_name(initial_profile.as_str().into());
    profile_manager.set_dark_theme(gui_theme_is_dark(preferences.theme));
    profile_manager
        .global::<CAOTheme>()
        .set_dark(gui_theme_is_dark(preferences.theme));
    profile_manager.global::<CAOTheme>().invoke_apply();
    workflow_window.set_dark_theme(gui_theme_is_dark(preferences.theme));
    workflow_window
        .global::<CAOTheme>()
        .set_dark(gui_theme_is_dark(preferences.theme));
    workflow_window.global::<CAOTheme>().invoke_apply();
    window.set_active_tab("overview".into());
    apply_profile_defaults(&window, &initial_profile)?;
    refresh_rules(&window)?;
    profile_manager.set_target_game(window.get_target_game());
    window.set_input_folder(run_context.input_path.clone().into());
    let several_mods = run_context.optimization_mode == OptimizationMode::SeveralMods;
    window.set_several_mods(several_mods);
    window.set_scope_mode(if several_mods {
        "Several mods".into()
    } else {
        "One mod".into()
    });
    if preferences.workspace == Workspace::Customize {
        restore_rule_context(&window, &preferences.selected_pattern)?;
    } else {
        show_selected_rule(&window, DEFAULT_RULE_CONTEXT)?;
    }
    update_scope_summary(&window);

    let (sender, receiver) = mpsc::channel::<UiEvent>();
    let weak_window = window.as_weak();
    let current_preview = Rc::new(RefCell::new(None));
    let live_report = Rc::new(RefCell::new(manager::RunReport::default()));
    let run_cancellation = Rc::new(RefCell::new(None::<Arc<AtomicBool>>));
    let timer_state = UiEventState {
        current_preview: current_preview.clone(),
        live_report: live_report.clone(),
        run_cancellation: run_cancellation.clone(),
    };
    let timer_sender = sender.clone();
    let timer_workflow = workflow_weak.clone();
    let timer_profile_manager = profile_manager_weak.clone();
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_millis(100), move || {
        if let (Some(profile_manager), Some(workflow_window)) =
            (timer_profile_manager.upgrade(), timer_workflow.upgrade())
        {
            handle_events(
                &weak_window,
                &profile_manager,
                &workflow_window,
                &receiver,
                &timer_sender,
                &timer_state,
            );
        }
    });

    let preview_debounce = Rc::new(Timer::default());
    let configuration_window = window.as_weak();
    let configuration_timer = preview_debounce.clone();
    let configuration_sender = sender.clone();
    let configuration_workflow = workflow_weak.clone();
    window.on_configuration_changed(move || {
        if let Some(window) = configuration_window.upgrade() {
            if let Err(error) = save_run_context(&window) {
                window.set_status_message(error.into());
                return;
            }
            schedule_preview(
                &configuration_timer,
                window.as_weak(),
                configuration_workflow.clone(),
                configuration_sender.clone(),
            );
        }
    });

    let browse_window = window.as_weak();
    let browse_timer = preview_debounce.clone();
    let browse_sender = sender.clone();
    let browse_workflow = workflow_weak.clone();
    window.on_choose_folder(move || {
        if let Some(window) = browse_window.upgrade() {
            choose_folder(&window);
            if let Err(error) = save_run_context(&window) {
                window.set_status_message(error.into());
                return;
            }
            schedule_preview(
                &browse_timer,
                window.as_weak(),
                browse_workflow.clone(),
                browse_sender.clone(),
            );
        }
    });

    let preview_window = window.as_weak();
    let preview_sender = sender.clone();
    let preview_workflow = workflow_weak.clone();
    window.on_preview_job(move || {
        if let (Some(window), Some(workflow_window)) =
            (preview_window.upgrade(), preview_workflow.upgrade())
        {
            launch_preview(&window, &workflow_window, &preview_sender, true);
        }
    });

    let run_window = window.as_weak();
    let run_sender = sender.clone();
    let run_report = live_report.clone();
    let run_workflow = workflow_weak.clone();
    window.on_run_job(move || {
        if let (Some(window), Some(workflow_window)) =
            (run_window.upgrade(), run_workflow.upgrade())
        {
            *run_report.borrow_mut() = manager::RunReport::default();
            launch_run(&window, &workflow_window, &run_sender);
        }
    });

    let show_workflow = workflow_weak.clone();
    window.on_show_workflow(move || {
        if let Some(workflow_window) = show_workflow.upgrade() {
            let _ = workflow_window.show();
        }
    });

    let manage_window = window.as_weak();
    let manage_profile_manager = profile_manager_weak.clone();
    profile_manager.set_current_profile(window.get_profile_name());
    profile_manager.set_profile_save_name(window.get_profile_name());
    profile_manager.set_target_game(window.get_target_game());
    window.on_manage_profiles(move || {
        if let (Some(window), Some(profile_manager)) =
            (manage_window.upgrade(), manage_profile_manager.upgrade())
        {
            profile_manager.set_current_profile(window.get_profile_name());
            profile_manager.set_profile_save_name(window.get_profile_name());
            profile_manager.set_target_game(window.get_target_game());
            let _ = profile_manager.show();
        }
    });

    let close_profile_manager = profile_manager_weak.clone();
    profile_manager.on_close_window(move || {
        if let Some(profile_manager) = close_profile_manager.upgrade() {
            let _ = profile_manager.hide();
        }
    });

    let profile_save_main = window.as_weak();
    let profile_save_manager = profile_manager_weak.clone();
    let profile_save_timer = preview_debounce.clone();
    let profile_save_sender = sender.clone();
    let profile_save_workflow = workflow_weak.clone();
    profile_manager.on_save_profile(move || {
        if let (Some(window), Some(profile_manager)) =
            (profile_save_main.upgrade(), profile_save_manager.upgrade())
        {
            save_profile(&window, &profile_manager);
            schedule_preview(
                &profile_save_timer,
                window.as_weak(),
                profile_save_workflow.clone(),
                profile_save_sender.clone(),
            );
        }
    });

    let profile_delete_main = window.as_weak();
    let profile_delete_manager = profile_manager_weak.clone();
    let profile_delete_timer = preview_debounce.clone();
    let profile_delete_sender = sender.clone();
    let profile_delete_workflow = workflow_weak.clone();
    profile_manager.on_delete_profile(move || {
        if let (Some(window), Some(profile_manager)) = (
            profile_delete_main.upgrade(),
            profile_delete_manager.upgrade(),
        ) {
            delete_profile(&window, &profile_manager);
            schedule_preview(
                &profile_delete_timer,
                window.as_weak(),
                profile_delete_workflow.clone(),
                profile_delete_sender.clone(),
            );
        }
    });

    let profile_import_main = window.as_weak();
    let profile_import_manager = profile_manager_weak.clone();
    let profile_import_timer = preview_debounce.clone();
    let profile_import_sender = sender.clone();
    let profile_import_workflow = workflow_weak.clone();
    profile_manager.on_import_profile(move || {
        if let (Some(window), Some(profile_manager)) = (
            profile_import_main.upgrade(),
            profile_import_manager.upgrade(),
        ) {
            match import_profile(&window, &profile_manager) {
                Ok(()) => schedule_preview(
                    &profile_import_timer,
                    window.as_weak(),
                    profile_import_workflow.clone(),
                    profile_import_sender.clone(),
                ),
                Err(error) => window.set_status_message(error.into()),
            }
        }
    });

    let profile_export_main = window.as_weak();
    let profile_export_manager = profile_manager_weak.clone();
    profile_manager.on_export_profile(move || {
        if let (Some(window), Some(_profile_manager)) = (
            profile_export_main.upgrade(),
            profile_export_manager.upgrade(),
        ) && let Err(error) = save_run_context(&window).and_then(|()| export_profile(&window))
        {
            window.set_status_message(error.into());
        }
    });

    let game_change_main = window.as_weak();
    let game_change_manager = profile_manager_weak.clone();
    let game_change_timer = preview_debounce.clone();
    let game_change_sender = sender.clone();
    let game_change_workflow = workflow_weak.clone();
    profile_manager.on_target_changed(move |label| {
        if let Some(window) = game_change_main.upgrade() {
            let label = label.to_string();
            match game_from_label(&label) {
                Some(game) => {
                    match profile::update_profile_game_for_gui(
                        window.get_profile_name().as_str(),
                        game,
                    ) {
                        Ok(()) => {
                            window.set_target_game(label.clone().into());
                            let _ = save_gui_preferences(&window);
                            window.set_status_message(
                                format!(
                                    "Updated the game for profile '{}'.",
                                    window.get_profile_name()
                                )
                                .into(),
                            );
                            schedule_preview(
                                &game_change_timer,
                                window.as_weak(),
                                game_change_workflow.clone(),
                                game_change_sender.clone(),
                            );
                        }
                        Err(error) => {
                            if let Some(profile_manager) = game_change_manager.upgrade() {
                                profile_manager.set_target_game(window.get_target_game());
                            }
                            window.set_status_message(error.into());
                        }
                    }
                }
                None => {
                    if let Some(profile_manager) = game_change_manager.upgrade() {
                        profile_manager.set_target_game(window.get_target_game());
                    }
                    window.set_status_message(format!("Unsupported target game: {label}").into());
                }
            }
        }
    });

    let workflow_close = workflow_weak.clone();
    workflow_window.on_close_window(move || {
        if let Some(workflow) = workflow_close.upgrade() {
            let _ = workflow.hide();
        }
    });

    let cancel_from_button = run_cancellation.clone();
    let cancel_button_workflow = workflow_weak.clone();
    workflow_window.on_cancel_run(move || {
        if let Some(cancellation) = cancel_from_button.borrow().as_ref() {
            cancellation.store(true, Ordering::Release);
            if let Some(workflow) = cancel_button_workflow.upgrade() {
                workflow.set_status_message("Stopping after the current file or archive…".into());
            }
        }
    });

    let cancel_from_close = run_cancellation.clone();
    let close_request_workflow = workflow_weak.clone();
    workflow_window.window().on_close_requested(move || {
        if let Some(workflow) = close_request_workflow.upgrade()
            && workflow.get_in_run()
            && let Some(cancellation) = cancel_from_close.borrow().as_ref()
        {
            cancellation.store(true, Ordering::Release);
        }
        slint::CloseRequestResponse::HideWindow
    });

    let workflow_example_main = window.as_weak();
    let workflow_example_preview = current_preview.clone();
    let workflow_example = workflow_weak.clone();
    workflow_window.on_example_selected(move |path| {
        if let Some(window) = workflow_example_main.upgrade() {
            let explanation = workflow_example_preview
                .borrow()
                .as_ref()
                .and_then(|preview| preview.explanation_for_path(path.as_str()));
            if let (Some(explanation), Some(workflow)) = (explanation, workflow_example.upgrade()) {
                workflow.set_selected_rule_summary(explanation.clone().into());
                window.set_status_message(explanation.into());
            }
        }
    });

    let config_window = window.as_weak();
    window.on_open_config_dir(move || {
        if let Some(window) = config_window.upgrade()
            && let Err(error) = open_local_path(&profile::config_directory_for_gui())
        {
            window.set_status_message(error.into());
        }
    });

    let docs_window = window.as_weak();
    window.on_open_docs(move || {
        if let Some(window) = docs_window.upgrade()
            && let Err(error) = open_external_url(DOCUMENTATION_URL)
        {
            window.set_status_message(error.into());
        }
    });

    let discord_window = window.as_weak();
    window.on_open_discord(move || {
        if let Some(window) = discord_window.upgrade()
            && let Err(error) = open_external_url(DISCORD_URL)
        {
            window.set_status_message(error.into());
        }
    });

    let donate_window = window.as_weak();
    window.on_open_donate(move || {
        if let Some(window) = donate_window.upgrade()
            && let Err(error) = open_external_url(DONATION_URL)
        {
            window.set_status_message(error.into());
        }
    });

    let about_window = window.as_weak();
    window.on_show_about(move || {
        if about_window.upgrade().is_some() {
            message_box_ok(
                "About Cathedral Assets Optimizer",
                "Cathedral Assets Optimizer\nLicensed under GNU GPL version 3 only.",
                MessageBoxIcon::Info,
            );
        }
    });

    let profile_window = window.as_weak();
    let profile_manager_on_change = profile_manager_weak.clone();
    window.on_profile_changed(move |name| {
        if let Some(window) = profile_window.upgrade() {
            let name = name.to_string();
            if let Err(error) = profile::select_profile_for_gui(&name) {
                window.set_status_message(error.into());
                return;
            }
            match apply_profile_defaults(&window, &name) {
                Ok(()) => {
                    if let Err(error) = refresh_rules(&window) {
                        window.set_status_message(error.into());
                        return;
                    }
                    if let Err(error) = show_selected_rule(&window, DEFAULT_RULE_CONTEXT) {
                        window.set_status_message(error.into());
                        return;
                    }
                    if let Err(error) = reset_selected_rule_preference(&window) {
                        window.set_status_message(error.into());
                        return;
                    }
                    if let Some(profile_manager) = profile_manager_on_change.upgrade() {
                        profile_manager.set_current_profile(name.as_str().into());
                        profile_manager.set_profile_save_name(name.as_str().into());
                        profile_manager.set_target_game(window.get_target_game());
                    }
                    window.set_status_message(format!("Loaded profile '{name}'.").into());
                }
                Err(error) => window.set_status_message(error.into()),
            }
        }
    });

    let workspace_window = window.as_weak();
    let workspace_timer = preview_debounce.clone();
    let workspace_sender = sender.clone();
    let workspace_workflow = workflow_weak.clone();
    window.on_workspace_changed(move |label| {
        if let Some(window) = workspace_window.upgrade() {
            match activate_workspace(&window, label.as_str()) {
                Ok(()) => schedule_preview(
                    &workspace_timer,
                    window.as_weak(),
                    workspace_workflow.clone(),
                    workspace_sender.clone(),
                ),
                Err(error) => window.set_status_message(error.into()),
            }
        }
    });

    let quick_task_window = window.as_weak();
    window.on_quick_task_changed(move |label| {
        if let Some(window) = quick_task_window.upgrade() {
            if quick_task_from_label(label.as_str()).is_some() {
                window.set_status_message(format!("Selected quick task: {}.", label).into());
            } else {
                window.set_status_message(format!("Unsupported quick task: {label}").into());
            }
        }
    });

    let quick_target_window = window.as_weak();
    let quick_target_timer = preview_debounce.clone();
    let quick_target_sender = sender.clone();
    let quick_target_workflow = workflow_weak.clone();
    window.on_quick_target_game_changed(move |label| {
        if let Some(window) = quick_target_window.upgrade() {
            if matches!(game_from_label(label.as_str()), Some(Game::Sle | Game::Sse)) {
                match save_gui_preferences(&window) {
                    Ok(()) => schedule_preview(
                        &quick_target_timer,
                        window.as_weak(),
                        quick_target_workflow.clone(),
                        quick_target_sender.clone(),
                    ),
                    Err(error) => window.set_status_message(error.into()),
                }
            } else {
                window
                    .set_status_message("Quick tasks support Skyrim LE and Skyrim SE only.".into());
            }
        }
    });

    let theme_window = window.as_weak();
    let theme_profile_manager = profile_manager_weak.clone();
    let theme_workflow = workflow_weak.clone();
    window.on_dark_theme_changed(move |dark| {
        if let Some(window) = theme_window.upgrade() {
            window.global::<CAOTheme>().set_dark(dark);
            window.global::<CAOTheme>().invoke_apply();
            if let Some(profile_manager) = theme_profile_manager.upgrade() {
                profile_manager.set_dark_theme(dark);
                profile_manager.global::<CAOTheme>().set_dark(dark);
                profile_manager.global::<CAOTheme>().invoke_apply();
            }
            if let Some(workflow) = theme_workflow.upgrade() {
                workflow.set_dark_theme(dark);
                workflow.global::<CAOTheme>().set_dark(dark);
                workflow.global::<CAOTheme>().invoke_apply();
            }
            if let Err(error) = save_gui_preferences(&window) {
                window.set_status_message(error.into());
            }
        }
    });

    let scope_mode_window = window.as_weak();
    window.on_scope_mode_changed(move |label| {
        if let Some(window) = scope_mode_window.upgrade() {
            let several = label == "Several mods";
            window.set_several_mods(several);
            update_scope_summary(&window);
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
                window.set_status_message(
                    "Loose files successfully packed into a BSA will be removed.".into(),
                );
            } else {
                window.set_status_message("Packed loose files will be kept.".into());
            }
        }
    });

    let quick_remove_window = window.as_weak();
    window.on_quick_remove_packed_files_changed(move |remove| {
        if let Some(window) = quick_remove_window.upgrade() {
            window.set_status_message(if remove {
                "A real Create BSAs run will remove loose files after their archives are verified."
                    .into()
            } else {
                "Quick Create BSAs will preserve loose source files.".into()
            });
        }
    });

    let add_rule_window = window.as_weak();
    let add_rule_timer = preview_debounce.clone();
    let add_rule_sender = sender.clone();
    let add_rule_workflow = workflow_weak.clone();
    window.on_add_rule(move || {
        if let Some(window) = add_rule_window.upgrade() {
            match add_rule(&window) {
                Ok(()) => {
                    if let Err(error) = save_gui_preferences(&window) {
                        window.set_status_message(error.into());
                        return;
                    }
                    window.set_status_message(
                        "Rule added at the top; earlier rules take precedence.".into(),
                    );
                    schedule_preview(
                        &add_rule_timer,
                        window.as_weak(),
                        add_rule_workflow.clone(),
                        add_rule_sender.clone(),
                    );
                }
                Err(error) => window.set_status_message(error.into()),
            }
        }
    });

    let selected_rule_window = window.as_weak();
    let selected_rule_preview = current_preview.clone();
    window.on_rule_selected(move |label| {
        if let Some(window) = selected_rule_window.upgrade() {
            match show_selected_rule(&window, label.as_str()) {
                Ok(()) => {
                    if let Some(preview) = selected_rule_preview.borrow().as_ref() {
                        window.set_rule_impact_summary(
                            rule_impact_summary(preview, selected_rule_index(&window)).into(),
                        );
                    }
                    update_sample_rule_preview(&window, window.get_sample_path().as_str());
                    if let Err(error) = save_gui_preferences(&window) {
                        window.set_status_message(error.into());
                    }
                }
                Err(error) => window.set_status_message(error.into()),
            }
        }
    });

    let rule_context_window = window.as_weak();
    let rule_context_preview = current_preview.clone();
    let rule_context_timer = preview_debounce.clone();
    let rule_context_sender = sender.clone();
    let rule_context_workflow = workflow_weak.clone();
    window.on_rule_context_changed(move |label| {
        if let Some(window) = rule_context_window.upgrade() {
            match show_selected_rule(&window, label.as_str()) {
                Ok(()) => {
                    if let Some(preview) = rule_context_preview.borrow().as_ref() {
                        window.set_rule_impact_summary(
                            rule_impact_summary(preview, selected_rule_index(&window)).into(),
                        );
                    }
                    update_sample_rule_preview(&window, window.get_sample_path().as_str());
                    if let Err(error) = save_gui_preferences(&window) {
                        window.set_status_message(error.into());
                    }
                    schedule_preview(
                        &rule_context_timer,
                        window.as_weak(),
                        rule_context_workflow.clone(),
                        rule_context_sender.clone(),
                    );
                }
                Err(error) => window.set_status_message(error.into()),
            }
        }
    });

    let sample_window = window.as_weak();
    window.on_sample_path_changed(move |sample| {
        if let Some(window) = sample_window.upgrade() {
            update_sample_rule_preview(&window, sample.as_str());
        }
    });

    let edit_rule_window = window.as_weak();
    let edit_rule_timer = preview_debounce.clone();
    let edit_rule_sender = sender.clone();
    let edit_rule_workflow = workflow_weak.clone();
    window.on_edit_rule(move || {
        if let Some(window) = edit_rule_window.upgrade() {
            match edit_selected_rule(&window) {
                Ok(()) => {
                    if let Err(error) = save_gui_preferences(&window) {
                        window.set_status_message(error.into());
                        return;
                    }
                    schedule_preview(
                        &edit_rule_timer,
                        window.as_weak(),
                        edit_rule_workflow.clone(),
                        edit_rule_sender.clone(),
                    );
                    window.set_status_message("File rule updated.".into());
                }
                Err(error) => window.set_status_message(error.into()),
            }
        }
    });

    let move_up_window = window.as_weak();
    let move_up_timer = preview_debounce.clone();
    let move_up_sender = sender.clone();
    let move_up_workflow = workflow_weak.clone();
    window.on_move_rule_up(move || {
        if let Some(window) = move_up_window.upgrade() {
            match move_selected_rule(&window, RuleMove::Up) {
                Ok(()) => {
                    if let Err(error) = save_gui_preferences(&window) {
                        window.set_status_message(error.into());
                        return;
                    }
                    schedule_preview(
                        &move_up_timer,
                        window.as_weak(),
                        move_up_workflow.clone(),
                        move_up_sender.clone(),
                    )
                }
                Err(error) => window.set_status_message(error.into()),
            }
        }
    });

    let move_down_window = window.as_weak();
    let move_down_timer = preview_debounce.clone();
    let move_down_sender = sender.clone();
    let move_down_workflow = workflow_weak.clone();
    window.on_move_rule_down(move || {
        if let Some(window) = move_down_window.upgrade() {
            match move_selected_rule(&window, RuleMove::Down) {
                Ok(()) => {
                    if let Err(error) = save_gui_preferences(&window) {
                        window.set_status_message(error.into());
                        return;
                    }
                    schedule_preview(
                        &move_down_timer,
                        window.as_weak(),
                        move_down_workflow.clone(),
                        move_down_sender.clone(),
                    )
                }
                Err(error) => window.set_status_message(error.into()),
            }
        }
    });

    let delete_rule_window = window.as_weak();
    let delete_rule_timer = preview_debounce.clone();
    let delete_rule_sender = sender.clone();
    let delete_rule_workflow = workflow_weak.clone();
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
                Ok(()) => {
                    if let Err(error) = save_gui_preferences(&window) {
                        window.set_status_message(error.into());
                        return;
                    }
                    schedule_preview(
                        &delete_rule_timer,
                        window.as_weak(),
                        delete_rule_workflow.clone(),
                        delete_rule_sender.clone(),
                    )
                }
                Err(error) => window.set_status_message(error.into()),
            }
        }
    });

    let save_rule_window = window.as_weak();
    let save_rule_timer = preview_debounce.clone();
    let save_rule_sender = sender.clone();
    let save_rule_workflow = workflow_weak.clone();
    window.on_save_rule_options(move || {
        if let Some(window) = save_rule_window.upgrade() {
            match save_selected_rule_options(&window) {
                Ok(()) => {
                    window.set_status_message(
                        "Selected rule settings saved to the active profile.".into(),
                    );
                    schedule_preview(
                        &save_rule_timer,
                        window.as_weak(),
                        save_rule_workflow.clone(),
                        save_rule_sender.clone(),
                    );
                }
                Err(error) => window.set_status_message(error.into()),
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

    use super::{
        JobScope, quick_task_from_label, resize_options_from_values, scope_for_input,
        workspace_from_label, workspace_label,
    };
    use crate::profile::{Game, GuiPreferences, GuiTheme, QuickTask, Workspace};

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

    #[test]
    fn workspace_and_quick_task_labels_round_trip() {
        let preferences = GuiPreferences {
            workspace: Workspace::Customize,
            quick_target_game: Game::Sse,
            theme: GuiTheme::Dark,
            selected_pattern: "*.dds".to_owned(),
        };
        assert_eq!(
            workspace_from_label(workspace_label(preferences.workspace)),
            Some(Workspace::Customize)
        );
        assert_eq!(
            quick_task_from_label("Create BSAs"),
            Some(QuickTask::CreateBsa)
        );
        assert_eq!(quick_task_from_label("Unknown"), None);
    }

    #[test]
    fn resize_controls_build_valid_ratio_and_fixed_size_settings() {
        let ratio = resize_options_from_values("By ratio", 4, 2048, 2048, true, 512, 256)
            .expect("valid ratio settings");
        assert_eq!(ratio.mode, 1);
        assert_eq!(ratio.ratio, 4);
        assert_eq!((ratio.min_width, ratio.min_height), (512, 256));

        let fixed = resize_options_from_values("By fixed size", 4, 1024, 512, false, 4, 4)
            .expect("valid fixed-size settings");
        assert_eq!(fixed.mode, 2);
        assert_eq!((fixed.width, fixed.height), (1024, 512));
        assert!(resize_options_from_values("By ratio", -1, 0, 0, false, 0, 0).is_err());
    }
}
