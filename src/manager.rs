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
use archive::{pack_settings, process_archive, process_loose_file, write_archive_atomic};
pub(crate) use assets::AssetResult;
use assets::{
    add_plugin_info, collect_files, is_archive, path_bytes, process_asset, relative_path,
};
use packing::{pack_directory, unpack_directory};
use preview::preview_job_with_progress as build_preview_with_progress;
use rules::{
    asset_kind_label, compile_rules, record_rule_impact, resolved_rule_index, rule_explanation,
    rule_text, settings_for,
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

pub(super) fn explain_rule_for_path(
    profile: &RuntimeProfile,
    path: &str,
    selected_rule: Option<usize>,
) -> Result<String, String> {
    rules::explain_rule_for_path(profile, path, selected_rule)
}

fn bsa_settings_for_profile(game: bethutil::Game, profile: &RuntimeProfile) -> BsaSettings {
    let mut settings = BsaSettings::for_game(game);
    if profile.bsa_max_size_mb > 0 {
        settings.max_size = u64::from(profile.bsa_max_size_mb) * MEBIBYTE;
    }
    settings
}

fn compile_job_rules(profile: &RuntimeProfile) -> Result<Vec<CompiledRule>, String> {
    let rules = compile_rules(profile.per_file_settings.clone())?;
    if rules.is_empty() {
        return Err("CAO run config must include a base per-file rule".to_owned());
    }
    Ok(rules)
}

fn prepare_job(profile: &RuntimeProfile) -> Result<(BsaSettings, Vec<CompiledRule>), String> {
    Ok((
        bsa_settings_for_profile(profile.target_game, profile),
        compile_job_rules(profile)?,
    ))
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
    pub(super) rule_impacts: Vec<RuleImpact>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct RuleImpact {
    pub(super) matching_files: usize,
    pub(super) applied_files: usize,
    pub(super) example_paths: Vec<String>,
    pub(super) overridden_example_paths: Vec<String>,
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

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{
        BsaSettings, RuleImpact, WorkStatus, bsa_settings_for_profile, compile_rules,
        explain_rule_for_path, process_archive, record_rule_impact,
    };

    #[test]
    fn archive_size_override_uses_game_default_for_zero_and_mebibytes_otherwise() {
        let mut profile = crate::profile::default_runtime_profile().unwrap();
        let game = bethutil::Game::Sse;
        let game_default = BsaSettings::for_game(game).max_size;
        assert_eq!(
            bsa_settings_for_profile(game, &profile).max_size,
            game_default
        );

        profile.bsa_max_size_mb = 1536;
        assert_eq!(
            bsa_settings_for_profile(game, &profile).max_size,
            1536 * 1024 * 1024
        );
    }

    #[test]
    fn archive_member_failure_does_not_commit_partial_changes() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("broken.bsa");
        let version = bethutil::bsa::ArchiveVersion::Sse;
        let kind = bethutil::bsa::ArchiveType::Standard;
        let mut archive = bethutil::bsa::Archive::new(version, kind);
        archive
            .insert(
                b"meshes/broken.nif",
                bethutil::bsa::ArchiveFile::from_contents(version, kind, b"not a nif").unwrap(),
            )
            .unwrap();
        archive.write_to_path(&path).unwrap();
        let original = std::fs::read(&path).unwrap();

        let mut profile = crate::profile::default_runtime_profile().unwrap();
        let mut fallback = profile.per_file_settings.pop().unwrap();
        fallback.nif_optimize = crate::OptimizationLevel::Optimize;
        profile.per_file_settings = vec![fallback];
        let rules = compile_rules(profile.per_file_settings.clone()).unwrap();
        let outcome = process_archive(
            &path,
            &profile,
            &bsa_settings_for_profile(bethutil::Game::Sse, &profile),
            &rules,
        );

        assert_eq!(outcome.status, WorkStatus::Failed);
        assert_eq!(std::fs::read(path).unwrap(), original);
    }

    #[test]
    fn sample_rule_preview_explains_order_and_rejects_parent_paths() {
        let profile = crate::profile::default_runtime_profile().unwrap();

        let winner = explain_rule_for_path(&profile, "textures/interface/menu.dds", Some(2))
            .expect("matching rule explanation");
        assert!(winner.contains("first matching rule"));

        let overridden = explain_rule_for_path(&profile, "textures/interface/menu.dds", Some(3))
            .expect("overridden rule explanation");
        assert!(overridden.contains("comes first and applies instead"));
        assert!(explain_rule_for_path(&profile, "../outside.dds", None).is_err());
    }

    #[test]
    fn rule_impact_counts_all_matches_and_assigns_each_file_to_first_match() {
        let profile = crate::profile::default_runtime_profile().unwrap();
        let rules = compile_rules(profile.per_file_settings).unwrap();
        let mut impacts = vec![RuleImpact::default(); rules.len()];

        record_rule_impact(
            &rules,
            Path::new("textures/interface/menu.dds"),
            &mut impacts,
        );

        assert_eq!(impacts[2].matching_files, 1);
        assert_eq!(impacts[2].applied_files, 1);
        assert_eq!(impacts[3].matching_files, 1);
        assert_eq!(impacts[3].applied_files, 0);
        assert_eq!(impacts[7].applied_files, 0);
    }
}
