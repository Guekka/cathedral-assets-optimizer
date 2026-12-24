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

use crate::profile::{ArchiveJobOperation, QuickTask};
use crate::{RuntimePerFileSettings, RuntimeProfile};

const MEBIBYTE: u64 = 1024 * 1024;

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

fn wildcard_regex(pattern: &str) -> String {
    let mut result = String::from("^(?:");
    let mut chars = pattern.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '*' => result.push_str(".*"),
            '?' => result.push('.'),
            '[' => {
                result.push('[');
                if matches!(chars.peek(), Some('!')) {
                    result.push('^');
                    chars.next();
                } else if matches!(chars.peek(), Some('^')) {
                    result.push('\\');
                }
                let mut closed = false;
                for member in chars.by_ref() {
                    result.push(member);
                    if member == ']' {
                        closed = true;
                        break;
                    }
                }
                if !closed {
                    result.push(']');
                }
            }
            _ => result.push_str(&regex::escape(&character.to_string())),
        }
    }
    result.push_str(")$");
    result
}

fn compile_rules(settings: Vec<RuntimePerFileSettings>) -> Result<Vec<CompiledRule>, String> {
    settings
        .into_iter()
        .map(|settings| {
            let pattern = match settings.pattern_type {
                0 => wildcard_regex(&settings.pattern),
                1 => format!("^(?:{})$", settings.pattern),
                2 => {
                    let folder = if settings.simple_folder.is_empty() {
                        "(?:.*/)?".to_owned()
                    } else {
                        format!(
                            "(?:.*/)?{}/(?:.*?/)?",
                            regex::escape(&settings.simple_folder)
                        )
                    };
                    let extension = if settings.simple_extension.is_empty() {
                        "[^/]+$".to_owned()
                    } else {
                        format!("[^/]*{}$", regex::escape(&settings.simple_extension))
                    };
                    format!("^{folder}{extension}")
                }
                other => return Err(format!("unknown file pattern type: {other}")),
            };
            let regex = RegexBuilder::new(&pattern)
                .case_insensitive(true)
                .build()
                .map_err(|error| format!("invalid file pattern {}: {error}", settings.pattern))?;
            Ok(CompiledRule {
                settings,
                pattern: regex,
            })
        })
        .collect()
}

pub(super) fn validate_profile_rules(settings: Vec<RuntimePerFileSettings>) -> Result<(), String> {
    compile_rules(settings).map(|_| ())
}

fn detect_manager(directory: &Path) -> io::Result<u8> {
    if directory.join("ForceProcess.cao").exists() {
        return Ok(2);
    }
    if directory.join("__vortex_staging_folder").exists() {
        return Ok(0);
    }
    let mut checked_directories = 0;
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        if !fs::metadata(entry.path())?.is_dir() {
            continue;
        }
        if checked_directories == 10 {
            break;
        }
        checked_directories += 1;
        if entry.path().join("meta.ini").exists() {
            return Ok(1);
        }
    }
    Ok(3)
}

fn canonical_path(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "/")
        .trim_matches(|character: char| character.is_whitespace() || character == '\0')
        .to_lowercase()
}

fn rule_index_for(rules: &[CompiledRule], path: &Path) -> Option<usize> {
    let path = canonical_path(path);
    rules.iter().position(|rule| rule.pattern.is_match(&path))
}

fn settings_for<'a>(rules: &'a [CompiledRule], path: &Path) -> Option<&'a RuntimePerFileSettings> {
    rule_index_for(rules, path)
        .and_then(|index| rules.get(index))
        .or_else(|| rules.last())
        .map(|rule| &rule.settings)
}

fn resolved_rule_index(rules: &[CompiledRule], path: &Path) -> Option<usize> {
    rule_index_for(rules, path).or_else(|| rules.len().checked_sub(1))
}

fn record_rule_impact(rules: &[CompiledRule], path: &Path, impacts: &mut [RuleImpact]) {
    let path_text = path.to_string_lossy().replace('\\', "/");
    let normalized = canonical_path(path);
    let mut first_match = None;

    for (index, rule) in rules.iter().enumerate() {
        if !rule.pattern.is_match(&normalized) {
            continue;
        }

        let Some(impact) = impacts.get_mut(index) else {
            continue;
        };
        impact.matching_files += 1;
        if first_match.is_none() {
            first_match = Some(index);
        } else if impact.overridden_example_paths.len() < 3 {
            impact.overridden_example_paths.push(path_text.clone());
        }
    }

    if let Some(index) = first_match.or_else(|| rules.len().checked_sub(1))
        && let Some(impact) = impacts.get_mut(index)
    {
        impact.applied_files += 1;
        if impact.example_paths.len() < 3 {
            impact.example_paths.push(path_text);
        }
    }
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

fn rule_explanation(rules: &[CompiledRule], index: usize) -> RuleExplanation {
    let rule = &rules[index].settings;
    let (syntax, expression) = match rule.pattern_type {
        0 => (PatternSyntax::Glob, rule.pattern.clone()),
        1 => (PatternSyntax::RegularExpression, rule.pattern.clone()),
        2 => {
            let folder = if rule.simple_folder.is_empty() {
                "any folder".to_owned()
            } else {
                format!("folder {}", rule.simple_folder)
            };
            let extension = if rule.simple_extension.is_empty() {
                "any extension".to_owned()
            } else {
                format!("*{}", rule.simple_extension)
            };
            (
                PatternSyntax::FolderAndExtension,
                format!("{folder}, {extension}"),
            )
        }
        _ => (PatternSyntax::Glob, rule.pattern.clone()),
    };
    let expression = if rule.rule_name.is_empty() {
        expression
    } else {
        format!("{} ({expression})", rule.rule_name)
    };
    RuleExplanation {
        number: (index + 1 != rules.len()).then_some(index + 1),
        syntax,
        pattern: expression,
    }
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

fn path_bytes(path: &Path) -> Vec<u8> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        path.as_os_str().as_bytes().to_vec()
    }
    #[cfg(windows)]
    {
        path.to_string_lossy().replace('\\', "/").into_bytes()
    }
}

#[derive(Debug)]
enum AssetResult {
    Skipped,
    NoWork,
    Planned {
        kind: crate::AssetKind,
        description: String,
    },
    Processed {
        description: String,
        output: Vec<u8>,
    },
}

fn process_asset(
    relative_path: &Path,
    content: &[u8],
    settings: &RuntimePerFileSettings,
    dry_run: bool,
) -> Result<AssetResult, String> {
    let path_bytes = path_bytes(relative_path);
    match crate::guess_file_type(&path_bytes) {
        Some(crate::AssetKind::Mesh) => {
            if settings.nif_optimize == 0 {
                return Ok(AssetResult::Skipped);
            }
            let optimize_type = if dry_run { 1 } else { settings.nif_optimize };
            let (status, steps, output) =
                crate::process_mesh_data(&path_bytes, content, &settings.nif, optimize_type)?;
            if status == b"dry_run" {
                return Ok(AssetResult::Planned {
                    kind: crate::AssetKind::Mesh,
                    description: steps,
                });
            }
            if status == b"no_work_required" {
                return Ok(AssetResult::NoWork);
            }
            if status != b"processed" {
                return Err(format!("unexpected mesh result status: {status:?}"));
            }
            Ok(AssetResult::Processed {
                description: steps,
                output,
            })
        }
        Some(crate::AssetKind::Texture) => {
            if settings.tex_optimize == 0 {
                return Ok(AssetResult::Skipped);
            }
            let optimize_type = if dry_run { 1 } else { settings.tex_optimize };
            let (status, steps, output) =
                crate::process_texture_data(relative_path, content, &settings.tex, optimize_type)?;
            if status == "dry_run" {
                return Ok(AssetResult::Planned {
                    kind: crate::AssetKind::Texture,
                    description: steps,
                });
            }
            if status == "no_work" {
                return Ok(AssetResult::NoWork);
            }
            if status != "processed" {
                return Err(format!("unexpected texture result status: {status}"));
            }
            Ok(AssetResult::Processed {
                description: steps,
                output,
            })
        }
        Some(crate::AssetKind::Animation) => {
            if settings.hkx_optimize == 0 {
                return Ok(AssetResult::Skipped);
            }
            let optimize_type = if dry_run { 1 } else { settings.hkx_optimize };
            let (status, steps, output) = crate::process_animation_data(
                relative_path,
                Path::new("data"),
                settings.hkx_target,
                optimize_type,
                content,
            )?;
            if status == "dry_run" {
                return Ok(AssetResult::Planned {
                    kind: crate::AssetKind::Animation,
                    description: steps,
                });
            }
            if status == "no_work" {
                return Ok(AssetResult::NoWork);
            }
            if status != "processed" {
                return Err(format!("unexpected animation result status: {status}"));
            }
            Ok(AssetResult::Processed {
                description: format!(
                    "convert animation to {}",
                    crate::game_display_name(settings.hkx_target).unwrap_or("selected game")
                ),
                output,
            })
        }
        None => Ok(AssetResult::Skipped),
    }
}

fn collect_files(directory: &Path, output: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            collect_files(&path, output)?;
        } else if fs::metadata(&path).is_ok_and(|metadata| metadata.is_file()) {
            output.push(path);
        }
    }
    Ok(())
}

fn is_archive(path: &Path, settings: &BsaSettings) -> bool {
    bethutil::bsa::archive_extension_matches(path, settings)
}

fn relative_path(root: &Path, path: &Path) -> PathBuf {
    path.strip_prefix(root).unwrap_or(path).to_path_buf()
}

fn add_plugin_info(
    root: &Path,
    profile: &mut RuntimeProfile,
    bsa_settings: &BsaSettings,
) -> Result<(), String> {
    let plugin_extensions = bsa_settings
        .plugin_extensions
        .iter()
        .map(|extension| extension.to_lowercase())
        .collect::<Vec<_>>();
    let mut files = Vec::new();
    collect_files(root, &mut files).map_err(|error| format!("failed to scan plugins: {error}"))?;
    let mut headparts = Vec::new();
    let mut landscapes = Vec::new();
    for path in files {
        if !path.extension().is_some_and(|extension| {
            let extension = format!(".{}", extension.to_string_lossy()).to_lowercase();
            plugin_extensions.contains(&extension)
        }) {
            continue;
        }
        let contents = fs::read(&path)
            .map_err(|error| format!("failed to read plugin {}: {error}", path.display()))?;
        headparts.extend(crate::esp::list_headparts_bytes(&contents));
        landscapes.extend(crate::esp::list_landscape_textures_bytes(&contents));
    }
    headparts.sort_unstable();
    headparts.dedup();
    landscapes.sort_unstable();
    landscapes.dedup();
    for rule in &mut profile.per_file_settings {
        rule.nif.headpart_meshes.extend(headparts.iter().cloned());
        rule.nif.headpart_meshes.sort_unstable();
        rule.nif.headpart_meshes.dedup();
        rule.tex
            .landscape_textures
            .extend(landscapes.iter().cloned());
        rule.tex.landscape_textures.sort_unstable();
        rule.tex.landscape_textures.dedup();
    }
    Ok(())
}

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

fn write_archive_atomic(archive: &Archive, path: &Path) -> Result<(), String> {
    let mut temp = path.file_name().unwrap_or_default().to_os_string();
    temp.push(".tmp");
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
    if cfg!(windows) && path.exists() {
        fs::remove_file(path).map_err(|error| error.to_string())?;
    }
    fs::rename(&temp_path, path).map_err(|error| error.to_string())
}

fn process_archive(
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
    if failed_assets > 0 {
        RunItemOutcome {
            path,
            kind,
            status: WorkStatus::Failed,
            message: Some(format!(
                "archive handled, but {failed_assets} member(s) failed; {processed_assets} member(s) changed"
            )),
        }
    } else if changed {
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

fn process_loose_file(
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

fn pack_settings(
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

fn pack_directory(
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

fn unpack_directory(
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

fn asset_kind_label(kind: crate::AssetKind) -> &'static str {
    match kind {
        crate::AssetKind::Mesh => "mesh",
        crate::AssetKind::Texture => "texture",
        crate::AssetKind::Animation => "animation",
    }
}

fn rule_text(rule: &RuleExplanation) -> String {
    let syntax = match rule.syntax {
        PatternSyntax::Glob => "glob",
        PatternSyntax::RegularExpression => "regular expression",
        PatternSyntax::FolderAndExtension => "folder and extension",
    };
    match rule.number {
        Some(number) => format!("rule {number} ({syntax}: {})", rule.pattern),
        None => format!("default settings ({syntax}: {})", rule.pattern),
    }
}

pub(super) fn explain_rule_for_path(
    profile: &RuntimeProfile,
    relative_path: &str,
    selected_rule_index: Option<usize>,
) -> Result<String, String> {
    let normalized = relative_path.trim().replace('\\', "/");
    if normalized.is_empty() {
        return Err("Enter a relative file path to preview rule matching.".to_owned());
    }
    if Path::new(&normalized).is_absolute()
        || (normalized.len() > 1 && normalized.as_bytes()[1] == b':')
        || Path::new(&normalized)
            .components()
            .any(|component| component == std::path::Component::ParentDir)
    {
        return Err("Use a relative path that stays within the input folder.".to_owned());
    }

    let rules = compile_rules(profile.per_file_settings.clone())?;
    let relative_path = Path::new(&normalized);
    let matching = rules
        .iter()
        .enumerate()
        .filter_map(|(index, rule)| {
            rule.pattern
                .is_match(&canonical_path(relative_path))
                .then_some(index)
        })
        .collect::<Vec<_>>();
    let default_index = rules
        .len()
        .checked_sub(1)
        .ok_or_else(|| "No file rules or default settings are available.".to_owned())?;
    let winner = matching.first().copied().unwrap_or(default_index);
    let selected = selected_rule_index.unwrap_or(default_index);
    let selected_rule = rules
        .get(selected)
        .ok_or_else(|| "The selected rule is no longer available.".to_owned())?;
    if rules.get(winner).is_none() {
        return Err("No matching rule or default settings are available.".to_owned());
    }

    if selected == winner {
        Ok(format!(
            "{} is the first matching rule and its settings apply.",
            rule_text(&rule_explanation(&rules, selected))
        ))
    } else if selected_rule
        .pattern
        .is_match(&canonical_path(relative_path))
    {
        Ok(format!(
            "This rule matches, but {} comes first and applies instead.",
            rule_text(&rule_explanation(&rules, winner))
        ))
    } else {
        Ok(format!(
            "This rule does not match. {} applies instead.",
            rule_text(&rule_explanation(&rules, winner))
        ))
    }
}

impl JobPreview {
    pub(super) fn example_paths(&self) -> Vec<String> {
        self.files
            .examples
            .iter()
            .map(|entry| entry.path.clone())
            .collect()
    }

    pub(super) fn explanation_for_path(&self, path: &str) -> Option<String> {
        self.files
            .examples
            .iter()
            .find(|entry| entry.path == path)
            .map(|entry| {
                let handling = match &entry.handling {
                    AssetHandling::Disabled => "the matching operation is disabled",
                    AssetHandling::NoWork => "CAO found no change to make",
                    AssetHandling::Planned(_) => "the backend planned an operation",
                    AssetHandling::Error(_) => "the backend could not preview this file",
                    AssetHandling::Unsupported => "no supported asset operation applies",
                };
                format!(
                    "{} is a {}. {} applies because CAO uses the first matching rule; rule settings do not merge. {}",
                    entry.path,
                    entry.kind.map_or("file", asset_kind_label),
                    rule_text(&entry.rule),
                    handling
                )
            })
    }

    pub(super) fn file_summary(&self) -> String {
        format!(
            "{} folder(s) · {} loose files · {} archive(s) / {} archive members\n{} meshes · {} textures · {} animations matched",
            self.files.included_mods.len(),
            self.files.total_files,
            self.files.archive_count,
            self.files.archive_members,
            self.files.mesh_files,
            self.files.texture_files,
            self.files.animation_files,
        )
    }

    pub(super) fn file_details(&self) -> String {
        let folders = self
            .files
            .included_mods
            .iter()
            .map(|path| format!("• {path}"))
            .collect::<Vec<_>>()
            .join("\n");
        let examples = self
            .files
            .examples
            .iter()
            .map(|entry| {
                let source = match entry.source {
                    FileSource::LooseFile => "loose",
                    FileSource::ArchiveMember => "archive member",
                };
                let handling = match &entry.handling {
                    AssetHandling::Disabled => "operation disabled".to_owned(),
                    AssetHandling::NoWork => "no changes needed".to_owned(),
                    AssetHandling::Planned(details) => details.clone(),
                    AssetHandling::Error(error) => format!("error: {error}"),
                    AssetHandling::Unsupported => "no selected asset operation applies".to_owned(),
                };
                let packing = match entry.pack_selection {
                    Some(PackSelection::Selected) => "; selected for the new archive",
                    Some(PackSelection::NotSelected) => "; not selected for the new archive",
                    None => "",
                };
                format!(
                    "• {} — {} {source}; {}; {handling}{packing}",
                    entry.path,
                    entry.kind.map_or("file", asset_kind_label),
                    rule_text(&entry.rule)
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        if examples.is_empty() {
            format!(
                "Included folders:\n{folders}\n\nNo supported mesh, texture, or animation files found."
            )
        } else {
            format!("Included folders:\n{folders}\n\nExamples and winning rules:\n{examples}")
        }
    }

    pub(super) fn processing_summary(&self) -> String {
        let actions = self
            .processing
            .actions
            .iter()
            .take(8)
            .map(|action| format!("• {} — {}", action.path, action.details))
            .collect::<Vec<_>>()
            .join("\n");
        let issues = self
            .processing
            .issues
            .iter()
            .take(4)
            .map(|issue| match &issue.path {
                Some(path) => format!("• {path}: {}", issue.message),
                None => format!("• {}", issue.message),
            })
            .collect::<Vec<_>>()
            .join("\n");
        let mut summary = format!(
            "{} action(s) planned · {} asset(s) skipped or unchanged",
            self.processing.planned_actions, self.processing.skipped_assets
        );
        if !actions.is_empty() {
            summary.push_str("\n\nPlanned actions:\n");
            summary.push_str(&actions);
        }
        if !issues.is_empty() {
            summary.push_str("\n\nPreview issues:\n");
            summary.push_str(&issues);
        }
        summary
    }

    pub(super) fn impact_summary(&self) -> String {
        if self.processing.side_effects.is_empty() {
            return "No archive creation, extraction, or loose-file removal selected.".to_owned();
        }
        self.processing
            .side_effects
            .iter()
            .map(|effect| {
                let detail = match effect.kind {
                    SideEffectKind::ModifyAssetsInPlace => "modify supported assets in place",
                    SideEffectKind::CreateArchives => "create BSA archive(s)",
                    SideEffectKind::RemovePackedLooseFiles => {
                        "remove loose files successfully packed into archives"
                    }
                    SideEffectKind::RemoveExtractedArchives => {
                        "delete source archives after successful extraction"
                    }
                    SideEffectKind::RemoveConvertedSourceArchives => {
                        "remove old-format archives after writing converted replacements"
                    }
                    SideEffectKind::RenameOversizeArchives => {
                        "rename archives that exceed the target game's size limit"
                    }
                    SideEffectKind::PreserveExistingFiles => {
                        "keep existing loose files; archive entries at those paths are skipped"
                    }
                    SideEffectKind::CreateDummyPlugin => {
                        "run dummy-plugin maintenance (size-matched plugin files may be removed)"
                    }
                    SideEffectKind::CreateOverrideMarkers => "create archive override markers",
                };
                match effect.count {
                    Some(count) => format!("• {detail} ({count})"),
                    None => format!("• {detail}"),
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

struct PreviewAccumulator<'a> {
    rules: &'a [CompiledRule],
    files: &'a mut FilePreview,
    processing: &'a mut ProcessingPreview,
}

fn record_asset_preview(
    display_path: String,
    relative_path: &Path,
    source: FileSource,
    content: Option<&[u8]>,
    pack_selection: Option<PackSelection>,
    accumulator: &mut PreviewAccumulator<'_>,
) {
    record_rule_impact(
        accumulator.rules,
        relative_path,
        &mut accumulator.files.rule_impacts,
    );
    let Some(rule_index) = resolved_rule_index(accumulator.rules, relative_path) else {
        accumulator.processing.issues.push(PreviewIssue {
            path: Some(display_path.clone()),
            message: "no file rule or default settings are available".to_owned(),
        });
        return;
    };
    let rule = rule_explanation(accumulator.rules, rule_index);
    let settings = &accumulator.rules[rule_index].settings;
    let kind = crate::guess_file_type(&path_bytes(relative_path));
    let handling = if let Some(kind) = kind {
        match kind {
            crate::AssetKind::Mesh => accumulator.files.mesh_files += 1,
            crate::AssetKind::Texture => accumulator.files.texture_files += 1,
            crate::AssetKind::Animation => accumulator.files.animation_files += 1,
        }
        match content
            .ok_or_else(|| "asset content was not loaded for preview".to_owned())
            .and_then(|content| process_asset(relative_path, content, settings, true))
        {
            Ok(AssetResult::Skipped) => {
                accumulator.processing.skipped_assets += 1;
                AssetHandling::Disabled
            }
            Ok(AssetResult::NoWork) => {
                accumulator.processing.skipped_assets += 1;
                AssetHandling::NoWork
            }
            Ok(AssetResult::Planned { kind, description }) => {
                accumulator.files.enabled_assets += 1;
                accumulator.processing.planned_actions += 1;
                if accumulator.processing.actions.len() < 128 {
                    let action_kind = match kind {
                        crate::AssetKind::Mesh => PlannedActionKind::OptimizeMesh,
                        crate::AssetKind::Texture => PlannedActionKind::OptimizeTexture,
                        crate::AssetKind::Animation => PlannedActionKind::ConvertAnimation,
                    };
                    accumulator.processing.actions.push(PlannedAction {
                        kind: action_kind,
                        path: display_path.clone(),
                        details: description.clone(),
                        rule: Some(rule.clone()),
                    });
                }
                AssetHandling::Planned(description)
            }
            Ok(AssetResult::Processed { .. }) => {
                accumulator.processing.issues.push(PreviewIssue {
                    path: Some(display_path.clone()),
                    message: "the backend returned output during a read-only preview".to_owned(),
                });
                AssetHandling::Error("unexpected write result during preview".to_owned())
            }
            Err(error) => {
                accumulator.processing.issues.push(PreviewIssue {
                    path: Some(display_path.clone()),
                    message: error.clone(),
                });
                AssetHandling::Error(error)
            }
        }
    } else {
        AssetHandling::Unsupported
    };

    if accumulator.files.examples.len() < 12 {
        accumulator.files.examples.push(FilePreviewEntry {
            path: display_path,
            kind,
            source,
            rule,
            handling,
            pack_selection,
        });
    }
}

#[cfg(test)]
pub(super) fn preview_job(
    inputs: &[PathBuf],
    profile: &RuntimeProfile,
    quick_task: Option<QuickTask>,
) -> Result<JobPreview, String> {
    preview_job_with_progress(inputs, profile, quick_task, |_| {})
}

pub(super) fn preview_job_with_progress(
    inputs: &[PathBuf],
    profile: &RuntimeProfile,
    _quick_task: Option<QuickTask>,
    mut on_progress: impl FnMut(PreviewProgress),
) -> Result<JobPreview, String> {
    if inputs.is_empty() {
        return Err("Choose at least one mod folder before previewing.".to_owned());
    }
    let game = crate::game_from_code(profile.target_game)
        .ok_or_else(|| format!("unknown target game: {}", profile.target_game))?;
    let bsa_settings = bsa_settings_for_profile(game, profile);
    let rules = compile_rules(profile.per_file_settings.clone())?;
    if rules.is_empty() {
        return Err("CAO run config must include a base per-file rule".to_owned());
    }

    let mut preview = JobPreview::default();
    preview
        .files
        .rule_impacts
        .resize_with(rules.len(), RuleImpact::default);
    for (mod_index, root) in inputs.iter().enumerate() {
        if !root.is_dir() {
            return Err(format!("Input folder does not exist: {}", root.display()));
        }
        let mod_path = root.display().to_string();
        on_progress(PreviewProgress {
            mod_index: mod_index + 1,
            mod_count: inputs.len(),
            current: 0,
            total: 0,
            mod_path: mod_path.clone(),
            path: mod_path.clone(),
        });
        preview.files.included_mods.push(root.display().to_string());
        let pack_preview = if profile.bsa_operation == 1 {
            Some(
                bethutil::bsa::preview(&pack_settings(root, profile, &bsa_settings, &rules))
                    .map_err(|error| {
                        format!(
                            "failed to preview archive creation in {}: {error}",
                            root.display()
                        )
                    })?,
            )
        } else {
            None
        };
        let selected_pack_paths = pack_preview.as_ref().map(|pack_preview| {
            pack_preview
                .standard_files
                .iter()
                .chain(&pack_preview.texture_files)
                .cloned()
                .collect::<std::collections::HashSet<_>>()
        });
        let archives_to_extract = if profile.bsa_operation == 2 {
            list_archives(root, &bsa_settings)
                .into_iter()
                .collect::<std::collections::HashSet<_>>()
        } else {
            std::collections::HashSet::new()
        };
        let mut paths = Vec::new();
        collect_files(root, &mut paths)
            .map_err(|error| format!("failed to scan {}: {error}", root.display()))?;
        let total_paths = paths.len();
        on_progress(PreviewProgress {
            mod_index: mod_index + 1,
            mod_count: inputs.len(),
            current: 0,
            total: total_paths,
            mod_path: mod_path.clone(),
            path: mod_path.clone(),
        });
        let mut existing_extraction_skips = 0;

        for (path_index, path) in paths.into_iter().enumerate() {
            let current = path_index + 1;
            if current == 1 || current == total_paths || current % 64 == 0 {
                on_progress(PreviewProgress {
                    mod_index: mod_index + 1,
                    mod_count: inputs.len(),
                    current,
                    total: total_paths,
                    mod_path: mod_path.clone(),
                    path: path.display().to_string(),
                });
            }
            preview.files.total_files += 1;
            if is_archive(&path, &bsa_settings) {
                preview.files.archive_count += 1;
                let extracting = archives_to_extract.contains(&path);
                let metadata = fs::metadata(&path).map_err(|error| {
                    format!("failed to inspect archive {}: {error}", path.display())
                })?;
                if !extracting && metadata.len() > bsa_settings.max_size {
                    let mut bad_name = path.file_name().unwrap_or_default().to_os_string();
                    bad_name.push(".caobad");
                    let bad_path = path.with_file_name(bad_name);
                    preview.processing.planned_actions += 1;
                    if preview.processing.actions.len() < 128 {
                        preview.processing.actions.push(PlannedAction {
                            kind: PlannedActionKind::RenameOversizeArchive,
                            path: path.display().to_string(),
                            details: format!("rename to {}", bad_path.display()),
                            rule: None,
                        });
                    }
                    preview.processing.side_effects.push(SideEffect {
                        kind: SideEffectKind::RenameOversizeArchives,
                        count: Some(1),
                    });
                    continue;
                }
                let archive = match Archive::open(&path) {
                    Ok(archive) => archive,
                    Err(error) => {
                        preview.processing.issues.push(PreviewIssue {
                            path: Some(path.display().to_string()),
                            message: format!("failed to read archive: {error}"),
                        });
                        continue;
                    }
                };
                if extracting {
                    let unpack_plan = bethutil::bsa::preview_unpack(&UnpackSettings {
                        archive_path: path.clone(),
                        extract_to_dir: None,
                        remove_archive: true,
                        overwrite_existing: false,
                    });
                    let skipped_existing = match unpack_plan {
                        Ok(unpack_plan) => unpack_plan.skipped_existing.len(),
                        Err(error) => {
                            preview.processing.issues.push(PreviewIssue {
                                path: Some(path.display().to_string()),
                                message: format!("failed to preview extraction: {error}"),
                            });
                            0
                        }
                    };
                    existing_extraction_skips += skipped_existing;
                    preview.processing.planned_actions += 1;
                    if preview.processing.actions.len() < 128 {
                        preview.processing.actions.push(PlannedAction {
                            kind: PlannedActionKind::ExtractArchive,
                            path: path.display().to_string(),
                            details: format!(
                                "extract {} member(s); preserve {} existing file(s); remove source after success",
                                archive.entries().len(),
                                skipped_existing
                            ),
                            rule: None,
                        });
                    }
                } else if archive.version() != bsa_settings.version {
                    preview.processing.planned_actions += 1;
                    if preview.processing.actions.len() < 128 {
                        preview.processing.actions.push(PlannedAction {
                            kind: PlannedActionKind::ConvertArchiveVersion,
                            path: path.display().to_string(),
                            details: format!(
                                "convert archive format from {:?} to {:?}",
                                archive.version(),
                                bsa_settings.version
                            ),
                            rule: None,
                        });
                    }
                    let mut converted_path = path.clone();
                    converted_path.set_extension(bsa_settings.extension.trim_start_matches('.'));
                    if converted_path != path {
                        preview.processing.side_effects.push(SideEffect {
                            kind: SideEffectKind::RemoveConvertedSourceArchives,
                            count: Some(1),
                        });
                    }
                }
                for entry in archive.entries() {
                    preview.files.archive_members += 1;
                    let relative =
                        PathBuf::from(String::from_utf8_lossy(entry.path()).replace('\\', "/"));
                    let member_content = match entry.file().contents() {
                        Ok(contents) => contents,
                        Err(error) => {
                            preview.processing.issues.push(PreviewIssue {
                                path: Some(format!("{}::{}", path.display(), relative.display())),
                                message: format!("failed to read archive member: {error}"),
                            });
                            continue;
                        }
                    };
                    let display_path = if extracting {
                        format!("{} → {}", path.display(), relative.display())
                    } else {
                        format!("{}::{}", path.display(), relative.display())
                    };
                    record_asset_preview(
                        display_path,
                        &relative,
                        FileSource::ArchiveMember,
                        Some(&member_content),
                        None,
                        &mut PreviewAccumulator {
                            rules: &rules,
                            files: &mut preview.files,
                            processing: &mut preview.processing,
                        },
                    );
                }
                continue;
            }

            let relative = relative_path(root, &path);
            let content = if crate::guess_file_type(&path_bytes(&relative)).is_some() {
                match fs::read(&path) {
                    Ok(content) => Some(content),
                    Err(error) => {
                        preview.processing.issues.push(PreviewIssue {
                            path: Some(relative.display().to_string()),
                            message: format!("failed to read file: {error}"),
                        });
                        None
                    }
                }
            } else {
                None
            };
            let pack_selection = selected_pack_paths.as_ref().map(|paths| {
                if paths.contains(&relative) {
                    PackSelection::Selected
                } else {
                    PackSelection::NotSelected
                }
            });
            record_asset_preview(
                relative.display().to_string(),
                &relative,
                FileSource::LooseFile,
                content.as_deref(),
                pack_selection,
                &mut PreviewAccumulator {
                    rules: &rules,
                    files: &mut preview.files,
                    processing: &mut preview.processing,
                },
            );
        }

        if profile.bsa_operation == 1 {
            let pack_preview = pack_preview
                .as_ref()
                .expect("pack preview exists for archive creation jobs");
            let standard_count = pack_preview.standard_files.len();
            let texture_count = pack_preview.texture_files.len();
            let packed_count = standard_count + texture_count;
            let mut archive_count = 0;
            for (file_count, kind) in [
                (standard_count, bethutil::bsa::ArchiveType::Standard),
                (texture_count, bethutil::bsa::ArchiveType::Textures),
            ] {
                if file_count == 0 {
                    continue;
                }
                let output = find_archive_name(root, &bsa_settings, kind)
                    .ok_or_else(|| "no unique archive name is available".to_owned())?;
                archive_count += 1;
                preview.processing.planned_actions += 1;
                if preview.processing.actions.len() < 128 {
                    preview.processing.actions.push(PlannedAction {
                        kind: PlannedActionKind::CreateArchive,
                        path: output.display().to_string(),
                        details: format!("pack {file_count} selected loose file(s)"),
                        rule: None,
                    });
                }
            }
            if archive_count > 0 {
                preview.processing.side_effects.push(SideEffect {
                    kind: SideEffectKind::CreateArchives,
                    count: Some(archive_count),
                });
                if profile.bsa_remove_files {
                    preview.processing.side_effects.push(SideEffect {
                        kind: SideEffectKind::RemovePackedLooseFiles,
                        count: Some(packed_count),
                    });
                }
                if profile.bsa_make_overrides {
                    preview.processing.side_effects.push(SideEffect {
                        kind: SideEffectKind::CreateOverrideMarkers,
                        count: Some(archive_count),
                    });
                }
            }
            if profile.bsa_make_dummy_plugins {
                preview.processing.side_effects.push(SideEffect {
                    kind: SideEffectKind::CreateDummyPlugin,
                    count: None,
                });
            }
        }

        if profile.bsa_operation == 2 && !archives_to_extract.is_empty() {
            preview.processing.side_effects.push(SideEffect {
                kind: SideEffectKind::RemoveExtractedArchives,
                count: Some(archives_to_extract.len()),
            });
            if existing_extraction_skips > 0 {
                preview.processing.side_effects.push(SideEffect {
                    kind: SideEffectKind::PreserveExistingFiles,
                    count: Some(existing_extraction_skips),
                });
            }
        }
    }

    if preview.files.enabled_assets > 0 {
        preview.processing.side_effects.push(SideEffect {
            kind: SideEffectKind::ModifyAssetsInPlace,
            count: Some(preview.files.enabled_assets),
        });
    }
    Ok(preview)
}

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
    let archive_operation = match profile.bsa_operation {
        0 => ArchiveJobOperation::None,
        1 => ArchiveJobOperation::Create,
        2 => ArchiveJobOperation::Extract,
        other => return Err(format!("unknown BSA operation: {other}")),
    };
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
        let game = crate::game_from_code(profile.target_game)
            .ok_or_else(|| format!("unknown target game: {}", profile.target_game))?;
        let bsa_settings = bsa_settings_for_profile(game, &profile);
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
            0 => run_mod(&input_path, &mut profile, &plan, &mut report, &mut observer),
            1 => {
                let manager = detect_manager(&input_path)
                    .map_err(|error| format!("failed to detect mod manager: {error}"))?;
                log(
                    0,
                    &format!(
                        "Processing several mods in {} (manager {manager})",
                        input_path.display()
                    ),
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
            _ => Err(format!(
                "unknown CAO optimization mode: {}",
                profile.optimization_mode
            )),
        }
    })();
    log(
        0,
        &format!("Finished. Elapsed time: {}s", started.elapsed().as_secs()),
    );
    result
}

#[cfg(test)]
pub(super) fn run_job(
    inputs: &[PathBuf],
    profile: RuntimeProfile,
    quick_task: Option<QuickTask>,
    observer: impl FnMut(RunEvent),
) -> Result<RunReport, String> {
    run_job_cancellable(
        inputs,
        profile,
        quick_task,
        Arc::new(AtomicBool::new(false)),
        observer,
    )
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
    let game = crate::game_from_code(profile.target_game)
        .ok_or_else(|| format!("unknown target game: {}", profile.target_game))?;
    let bsa_settings = bsa_settings_for_profile(game, &profile);
    let rules = compile_rules(profile.per_file_settings.clone())?;
    if rules.is_empty() {
        return Err("CAO run config must include a base per-file rule".to_owned());
    }

    let started = std::time::Instant::now();
    let mut report = RunReport::default();
    profile.optimization_mode = 0;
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

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{
        BsaSettings, RuleImpact, bsa_settings_for_profile, compile_rules, explain_rule_for_path,
        record_rule_impact,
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
