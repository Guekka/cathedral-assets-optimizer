use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

const SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Game {
    Tes3,
    Tes4,
    Fnv,
    Sle,
    Sse,
    Fo4,
    Starfield,
    Custom,
}

impl Game {
    const fn compress_by_default(self) -> bool {
        matches!(self, Self::Sse | Self::Fo4 | Self::Starfield)
    }
}

impl From<Game> for bethutil::Game {
    fn from(game: Game) -> Self {
        match game {
            Game::Tes3 => Self::Tes3,
            Game::Tes4 => Self::Tes4,
            Game::Fnv => Self::Fnv,
            Game::Sle => Self::Sle,
            Game::Sse => Self::Sse,
            Game::Fo4 => Self::Fo4,
            Game::Starfield => Self::Starfield,
            Game::Custom => Self::Custom,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum OptimizationMode {
    #[default]
    SingleMod,
    SeveralMods,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Workspace {
    #[default]
    QuickTasks,
    Customize,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum GuiTheme {
    Dark,
    Light,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct GuiPreferences {
    pub(super) workspace: Workspace,
    pub(super) quick_target_game: Game,
    pub(super) theme: GuiTheme,
    pub(super) selected_pattern: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct GuiSettings {
    gui_theme: GuiTheme,
    selected_pattern: String,
    workspace: Workspace,
    quick_target_game: Game,
}

impl Default for GuiSettings {
    fn default() -> Self {
        Self {
            gui_theme: GuiTheme::Dark,
            selected_pattern: "*".to_owned(),
            workspace: Workspace::QuickTasks,
            quick_target_game: Game::Sse,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct RunContext {
    pub(super) input_path: String,
    pub(super) optimization_mode: OptimizationMode,
    pub(super) dry_run: bool,
}

impl Default for RunContext {
    fn default() -> Self {
        Self {
            input_path: String::new(),
            optimization_mode: OptimizationMode::SingleMod,
            dry_run: false,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Pattern {
    pattern: String,
    #[serde(rename = "type")]
    pattern_type: FilePatternKind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    folder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    extension: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "mode", rename_all = "lowercase", deny_unknown_fields)]
enum ResizeVariant {
    None,
    Ratio {
        ratio: u8,
        min_width: u32,
        min_height: u32,
    },
    Target {
        width: u32,
        height: u32,
    },
}

impl ResizeVariant {
    fn validate(&self) -> Result<(), String> {
        match self {
            Self::None => Ok(()),
            Self::Ratio { ratio: 0, .. } => {
                Err("resize ratio must be greater than zero".to_owned())
            }
            Self::Target {
                width: 0,
                height: _,
            }
            | Self::Target {
                width: _,
                height: 0,
            } => Err("fixed resize width and height must be greater than zero".to_owned()),
            Self::Ratio { .. } | Self::Target { .. } => Ok(()),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct TextureSettings {
    game: Game,
    compress: bool,
    resize: ResizeVariant,
    mipmaps: bool,
    landscape_textures: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct NifSettings {
    target_game: Game,
    rename_referenced_textures: bool,
    optimize: bool,
    #[serde(default, skip_serializing)]
    headpart_meshes: Vec<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum OptimizationLevel {
    Disabled,
    Preview,
    Optimize,
    Force,
}

impl OptimizationLevel {
    pub(super) const fn enabled(self) -> bool {
        !matches!(self, Self::Disabled)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PerFileSettings {
    pack: bool,
    tex_optimize: OptimizationLevel,
    tex: TextureSettings,
    nif_optimize: OptimizationLevel,
    nif: NifSettings,
    hkx_optimize: OptimizationLevel,
    hkx_target: Game,
    pattern: Pattern,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    bsa_operation: ArchiveJobOperation,
    bsa_make_dummy_plugins: bool,
    bsa_remove_files: bool,
    bsa_allow_compression: bool,
    bsa_make_overrides: bool,
    bsa_max_size_mb: u32,
    target_game: Game,
    base_per_file_settings: PerFileSettings,
    per_file_settings: Vec<PerFileSettings>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ProfileFile {
    schema_version: u32,
    profile: Profile,
    run_context: RunContext,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    schema_version: u32,
    gui: GuiSettings,
    run_context: RunContext,
    #[serde(rename = "profiles")]
    profiles_: Vec<(String, Profile)>,
    #[serde(rename = "current_profile_index")]
    current_profile_index_: usize,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum AssetOperation {
    Meshes,
    Textures,
    Animations,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum ArchiveJobOperation {
    #[default]
    None,
    Create,
    Extract,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum QuickTask {
    PrepareSkyrimAssets,
    ExtractBsa,
    CreateBsa,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub(super) enum FilePatternKind {
    #[default]
    #[serde(rename = "simple")]
    FolderAndExtension,
    #[serde(rename = "wildcard")]
    Glob,
    #[serde(rename = "regex")]
    RegularExpression,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum RuleMove {
    Up,
    Down,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct FileRule {
    pub(super) pattern: String,
    pub(super) kind: FilePatternKind,
    pub(super) name: String,
    pub(super) folder: String,
    pub(super) extension: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct FileRuleOptions {
    pub(super) pack: bool,
    pub(super) optimize_meshes: bool,
    pub(super) optimize_textures: bool,
    pub(super) convert_animations: bool,
    pub(super) compress_textures: bool,
    pub(super) generate_mipmaps: bool,
    pub(super) rename_texture_references: bool,
    pub(super) optimize_mesh_data: bool,
    pub(super) texture_resize: TextureResizeOptions,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct TextureResizeOptions {
    pub(super) mode: u8,
    pub(super) ratio: u8,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) min_width: u32,
    pub(super) min_height: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct FileRuleDetails {
    pub(super) options: FileRuleOptions,
    pub(super) texture_resize_summary: String,
}

#[derive(Clone, Debug, Default)]
pub(super) struct JobOperations {
    pub(super) assets: BTreeSet<AssetOperation>,
    pub(super) archive: ArchiveJobOperation,
    pub(super) bsa_max_size_mb: u32,
    pub(super) dry_run: bool,
    pub(super) pack: bool,
    pub(super) remove_packed_files: bool,
    pub(super) compress_textures: bool,
    pub(super) generate_mipmaps: bool,
    pub(super) rename_texture_references: bool,
    pub(super) optimize_mesh_data: bool,
    pub(super) compress_archives: bool,
    pub(super) make_dummy_plugins: bool,
    pub(super) make_overrides: bool,
    pub(super) texture_resize: TextureResizeOptions,
}

#[derive(Clone, Debug)]
pub(super) struct ProfileDefaults {
    pub(super) target_game: Game,
    pub(super) operations: JobOperations,
    pub(super) texture_resize: TextureResizeOptions,
    pub(super) texture_resize_summary: String,
}

mod operations;
mod patterns;
mod rules;
mod settings;

use operations::{resize_options, resize_summary, resize_variant};
use settings::{settings_from_file_checked, settings_path};

pub(super) use operations::{
    delete_profile_for_gui, profile_defaults_for_gui, quick_task_operations,
    runtime_profile_for_job, runtime_profile_for_quick_task, save_profile_for_job,
};
pub(super) use rules::{
    add_file_rule_for_gui, delete_file_rule_for_gui, file_rule_options_for_gui, file_rules_for_gui,
    make_file_rule, move_file_rule_for_gui, update_file_rule_for_gui,
    update_file_rule_options_for_gui,
};
pub(super) use settings::{
    config_directory_for_gui, current_profile_name_for_gui, export_profile_for_gui,
    gui_preferences_for_gui, import_profile_for_gui, profile_names_for_gui, run_context_for_gui,
    runtime_profile_for_name, runtime_profile_from_file, save_gui_preferences_for_gui,
    save_run_context_for_gui, select_profile_for_gui, state_directory, update_profile_game_for_gui,
};
#[cfg(test)]
pub(super) fn default_runtime_profile() -> Result<crate::RuntimeProfile, String> {
    settings::default_runtime_profile()
}

#[cfg(test)]
mod tests;
