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
        self, ArchiveJobOperation, AssetOperation, Game, GuiPreferences, GuiTheme, JobOperations,
        OptimizationMode, QuickTask, RuleMove, TextureResizeOptions, Workspace,
    },
};

slint::include_modules!();

mod events;
mod format;
mod jobs;
mod profiles;
mod rules;
use events::handle_events;
use format::*;
use jobs::{
    launch_preview, launch_run, operations_from_window, schedule_preview, toggle_mod_folder,
    update_scope_summary,
};
use profiles::{
    choose_folder, delete_profile, export_profile, import_profile, open_external_url,
    open_local_path, save_profile,
};
use rules::{
    add_rule, delete_selected_rule, edit_selected_rule, move_selected_rule, refresh_rules,
    rule_impact_summary, save_selected_rule_options, select_rule, selected_rule,
    selected_rule_index, set_rule_list_with_impact, show_selected_rule, update_sample_rule_preview,
};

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

struct UiContext<'a> {
    window: &'a MainWindow,
    profile_manager: &'a ProfileManagerWindow,
    workflow_window: &'a WorkflowWindow,
    sender: &'a Sender<UiEvent>,
    preview_debounce: &'a Rc<Timer>,
    current_preview: &'a Rc<RefCell<Option<manager::JobPreview>>>,
    live_report: &'a Rc<RefCell<manager::RunReport>>,
    run_cancellation: &'a Rc<RefCell<Option<Arc<AtomicBool>>>>,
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

mod app;
mod lifecycle_callbacks;
mod main_callbacks;
mod rule_callbacks;
pub(super) use app::run;

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicUsize, Ordering},
    };

    use super::jobs::scope_for_input;
    use super::{
        JobScope, quick_task_from_label, resize_options_from_values, workspace_from_label,
        workspace_label,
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
