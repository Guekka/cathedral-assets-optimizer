use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use regex::{Regex, RegexBuilder};

use bethutil::bsa::{
    Archive, BsaSettings, PackSettings, Packer, TransformError, UnpackSettings, find_archive_name,
    list_archives, plugins_loading_archive, remake_dummy_plugins,
};

use crate::profile::{ArchiveJobOperation, FilePatternKind, OptimizationMode, QuickTask};
use crate::{RuntimePerFileSettings, RuntimeProfile};

mod archive;
mod assets;
mod packing;
mod preview;
mod preview_format;
mod rules;
mod run;
use archive::{pack_settings, process_archive, process_loose_file};
pub(crate) use assets::AssetResult;
use assets::{
    add_plugin_info, collect_files, is_archive, path_bytes, process_asset, relative_path,
};
use packing::{pack_directory, unpack_directory};
use preview::preview_job_with_progress as build_preview_with_progress;
use rules::{
    asset_kind_label, compile_rules, resolved_rule_index, rule_explanation, rule_text, settings_for,
};

const MEBIBYTE: u64 = 1024 * 1024;

pub(super) fn preview_job_with_progress(
    inputs: &[PathBuf],
    profile: &RuntimeProfile,
    quick_task: Option<QuickTask>,
    on_progress: impl FnMut(PreviewProgress),
) -> Result<JobPreview, String> {
    build_preview_with_progress(inputs, profile, quick_task, on_progress)
}

pub(super) fn validate_profile_rules(settings: Vec<RuntimePerFileSettings>) -> Result<(), String> {
    rules::validate_profile_rules(settings)
}

fn bsa_settings_for_profile(game: bethutil::Game, profile: &RuntimeProfile) -> BsaSettings {
    let mut settings = BsaSettings::for_game(game);
    if profile.bsa_max_size_mb > 0 {
        settings.max_size = u64::from(profile.bsa_max_size_mb) * MEBIBYTE;
    }
    settings
}

#[derive(Clone)]
struct CompiledRule {
    settings: RuntimePerFileSettings,
    pattern: Regex,
}

struct RunPlan<'a> {
    bsa_settings: &'a BsaSettings,
    rules: &'a [CompiledRule],
    quick_task: Option<QuickTask>,
    cancellation: &'a AtomicBool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PatternSyntax {
    Glob,
    RegularExpression,
    FolderAndExtension,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct RuleExplanation {
    pub(super) number: Option<usize>,
    pub(super) syntax: PatternSyntax,
    pub(super) pattern: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum FileSource {
    LooseFile,
    ArchiveMember,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PackSelection {
    Selected,
    NotSelected,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum AssetHandling {
    Disabled,
    NoWork,
    Planned(String),
    Error(String),
    Unsupported,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct FilePreviewEntry {
    pub(super) path: String,
    pub(super) kind: Option<crate::AssetKind>,
    pub(super) source: FileSource,
    pub(super) rule: RuleExplanation,
    pub(super) handling: AssetHandling,
    pub(super) pack_selection: Option<PackSelection>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PlannedActionKind {
    OptimizeMesh,
    OptimizeTexture,
    ConvertAnimation,
    CreateArchive,
    ExtractArchive,
    RenameOversizeArchive,
    ConvertArchiveVersion,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct PlannedAction {
    pub(super) kind: PlannedActionKind,
    pub(super) path: String,
    pub(super) details: String,
    pub(super) rule: Option<RuleExplanation>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SideEffectKind {
    ModifyAssetsInPlace,
    CreateArchives,
    RemovePackedLooseFiles,
    RemoveExtractedArchives,
    RemoveConvertedSourceArchives,
    RenameOversizeArchives,
    PreserveExistingFiles,
    CreateDummyPlugin,
    CreateOverrideMarkers,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct SideEffect {
    pub(super) kind: SideEffectKind,
    pub(super) count: Option<usize>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct PreviewIssue {
    pub(super) path: Option<String>,
    pub(super) message: String,
}

#[derive(Clone, Debug, Default)]
pub(super) struct FilePreview {
    pub(super) included_mods: Vec<String>,
    pub(super) total_files: usize,
    pub(super) archive_count: usize,
    pub(super) archive_members: usize,
    pub(super) mesh_files: usize,
    pub(super) texture_files: usize,
    pub(super) animation_files: usize,
    pub(super) enabled_assets: usize,
    pub(super) examples: Vec<FilePreviewEntry>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct ProcessingPreview {
    pub(super) planned_actions: usize,
    pub(super) skipped_assets: usize,
    pub(super) actions: Vec<PlannedAction>,
    pub(super) side_effects: Vec<SideEffect>,
    pub(super) issues: Vec<PreviewIssue>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct JobPreview {
    pub(super) files: FilePreview,
    pub(super) processing: ProcessingPreview,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct PreviewProgress {
    pub(super) mod_index: usize,
    pub(super) mod_count: usize,
    pub(super) current: usize,
    pub(super) total: usize,
    pub(super) mod_path: String,
    pub(super) path: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum RunStage {
    Preparing,
    Extracting,
    Processing,
    Packing,
    Finished,
    Cancelled,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum WorkStatus {
    Completed,
    Skipped,
    Failed,
    Planned,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum WorkItemKind {
    Asset(crate::AssetKind),
    OtherFile,
    Archive,
    ArchiveExtraction,
    ArchiveCreation,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct RunItemOutcome {
    pub(super) path: String,
    pub(super) kind: WorkItemKind,
    pub(super) status: WorkStatus,
    pub(super) message: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum RunEvent {
    StageChanged {
        mod_path: String,
        stage: RunStage,
    },
    Progress {
        mod_path: String,
        stage: RunStage,
        current: usize,
        total: Option<usize>,
        path: Option<String>,
    },
    ItemFinished(RunItemOutcome),
    BatchOutcome {
        path: String,
        kind: WorkItemKind,
        status: WorkStatus,
        count: usize,
        message: String,
    },
}

#[derive(Clone, Debug, Default)]
pub(super) struct RunReport {
    pub(super) completed: usize,
    pub(super) skipped: usize,
    pub(super) failed: usize,
    pub(super) planned: usize,
    pub(super) cancelled: bool,
    pub(super) failures: Vec<RunItemOutcome>,
}

impl RunReport {
    pub(super) fn record(&mut self, outcome: &RunItemOutcome) {
        match outcome.status {
            WorkStatus::Completed => self.completed += 1,
            WorkStatus::Skipped => self.skipped += 1,
            WorkStatus::Failed => {
                self.failed += 1;
                if self.failures.len() < 100 {
                    self.failures.push(outcome.clone());
                }
            }
            WorkStatus::Planned => self.planned += 1,
        }
    }

    pub(super) fn record_batch(&mut self, status: WorkStatus, count: usize) {
        match status {
            WorkStatus::Completed => self.completed += count,
            WorkStatus::Skipped => self.skipped += count,
            WorkStatus::Failed => self.failed += count,
            WorkStatus::Planned => self.planned += count,
        }
    }

    pub(super) fn summary(&self) -> String {
        format!(
            "{} completed · {} skipped · {} failed{}",
            self.completed,
            self.skipped,
            self.failed,
            if self.planned > 0 {
                format!(" · {} planned", self.planned)
            } else {
                String::new()
            }
        )
    }
}

fn record_outcome(
    report: &mut RunReport,
    observer: &mut dyn FnMut(RunEvent),
    outcome: RunItemOutcome,
) {
    if let Some(message) = &outcome.message {
        match outcome.status {
            WorkStatus::Failed => log(1, &format!("{}: {message}", outcome.path)),
            WorkStatus::Planned | WorkStatus::Completed => {
                log(0, &format!("{}: {message}", outcome.path));
            }
            WorkStatus::Skipped if message == "no work required" => {
                log(2, &format!("{}: {message}", outcome.path));
            }
            WorkStatus::Skipped => {}
        }
    }
    report.record(&outcome);
    observer(RunEvent::ItemFinished(outcome));
}

pub(super) fn log(level: u8, message: &str) {
    let level = match level {
        0 => 4,
        1 => 2,
        _ => 6,
    };
    crate::logger::log(level, message, module_path!(), line!());
}

pub(super) fn report_error(message: &str) {
    log(1, message);
}

pub(super) fn run(input_path: PathBuf, profile: RuntimeProfile) -> Result<(), String> {
    run::run(input_path, profile)
}

pub(super) fn run_job_cancellable(
    inputs: &[PathBuf],
    profile: RuntimeProfile,
    quick_task: Option<QuickTask>,
    cancellation: Arc<AtomicBool>,
    observer: impl FnMut(RunEvent),
) -> Result<RunReport, String> {
    run::run_job_cancellable(inputs, profile, quick_task, cancellation, observer)
}
