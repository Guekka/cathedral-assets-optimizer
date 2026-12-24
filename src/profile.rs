use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Game {
    #[serde(alias = "TES3", alias = "Morrowind")]
    Tes3,
    #[serde(alias = "TES4", alias = "Oblivion")]
    Tes4,
    #[serde(alias = "FNV", alias = "Fallout: New Vegas")]
    Fnv,
    #[serde(alias = "SLE", alias = "Skyrim LE")]
    Sle,
    #[serde(alias = "SSE", alias = "Skyrim SE")]
    Sse,
    #[serde(alias = "FO4", alias = "Fallout 4")]
    Fo4,
    #[serde(alias = "Starfield")]
    Starfield,
    #[serde(alias = "Custom")]
    Custom,
}

impl Game {
    const fn code(self) -> u8 {
        match self {
            Self::Tes3 => 0,
            Self::Tes4 => 1,
            Self::Fnv => 2,
            Self::Sle => 3,
            Self::Sse => 4,
            Self::Fo4 => 5,
            Self::Starfield => 6,
            Self::Custom => 7,
        }
    }

    const fn compress_by_default(self) -> bool {
        matches!(self, Self::Sse | Self::Fo4 | Self::Starfield)
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub(super) enum OptimizationMode {
    #[default]
    #[serde(rename = "SingleMod")]
    SingleMod,
    #[serde(rename = "SeveralMods")]
    SeveralMods,
}

impl OptimizationMode {
    const fn code(self) -> u8 {
        match self {
            Self::SingleMod => 0,
            Self::SeveralMods => 1,
        }
    }
}

impl RunContext {
    fn from_profile(profile: &Profile) -> Self {
        Self {
            input_path: profile.input_path.clone(),
            optimization_mode: profile.optimization_mode,
            dry_run: profile.dry_run,
        }
    }

    fn apply_to(&self, profile: &mut Profile) {
        profile.input_path.clone_from(&self.input_path);
        profile.optimization_mode = self.optimization_mode;
        profile.dry_run = self.dry_run;
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub(super) enum Workspace {
    #[default]
    QuickTasks,
    Customize,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(super) enum GuiMode {
    QuickOptimize,
    Medium,
    Advanced,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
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
#[serde(default)]
struct GuiSettings {
    gui_theme: GuiTheme,
    remember_gui_mode: bool,
    gui_mode: GuiMode,
    first_run: bool,
    selected_pattern: String,
    workspace: Option<Workspace>,
    quick_target_game: Option<Game>,
}

impl Default for GuiSettings {
    fn default() -> Self {
        Self {
            gui_theme: GuiTheme::Dark,
            remember_gui_mode: false,
            gui_mode: GuiMode::QuickOptimize,
            first_run: true,
            selected_pattern: "*".to_owned(),
            workspace: None,
            quick_target_game: None,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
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

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum BsaOperation {
    Create,
    Extract,
}

impl BsaOperation {
    const fn code(self) -> u8 {
        match self {
            Self::Create => 1,
            Self::Extract => 2,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Pattern {
    pattern: String,
    #[serde(
        rename = "type",
        deserialize_with = "deserialize_pattern_type",
        serialize_with = "serialize_pattern_type"
    )]
    pattern_type: u8,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    folder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    extension: Option<String>,
}

fn deserialize_pattern_type<'de, D>(deserializer: D) -> Result<u8, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    match value {
        Value::Number(number) => number
            .as_u64()
            .and_then(|value| u8::try_from(value).ok())
            .ok_or_else(|| serde::de::Error::custom("invalid file-rule type")),
        Value::String(name) => match name.as_str() {
            "wildcard" => Ok(0),
            "regex" => Ok(1),
            "simple" => Ok(2),
            _ => Err(serde::de::Error::custom(format!(
                "unknown file-rule type: {name}"
            ))),
        },
        _ => Err(serde::de::Error::custom("invalid file-rule type")),
    }
}

fn serialize_pattern_type<S>(pattern_type: &u8, serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    let name = match pattern_type {
        0 => "wildcard",
        1 => "regex",
        2 => "simple",
        other => {
            return Err(serde::ser::Error::custom(format!(
                "unknown file-rule type: {other}"
            )));
        }
    };
    serde::Serialize::serialize(name, serializer)
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct ResizeVariant {
    index: u8,
    value: Value,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct TextureSettings {
    game: Game,
    compress: bool,
    resize: ResizeVariant,
    mipmaps: bool,
    landscape_textures: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct NifSettings {
    target_game: Game,
    rename_referenced_textures: bool,
    optimize: bool,
    #[serde(default, skip_serializing)]
    headpart_meshes: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct PerFileSettings {
    pack: bool,
    tex_optimize: u8,
    tex: TextureSettings,
    nif_optimize: u8,
    nif: NifSettings,
    hkx_optimize: u8,
    hkx_target: Game,
    pattern: Pattern,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Profile {
    bsa_operation: Option<BsaOperation>,
    bsa_make_dummy_plugins: bool,
    #[serde(default = "default_true", skip_serializing)]
    bsa_remove_files: bool,
    bsa_allow_compression: bool,
    bsa_make_overrides: bool,
    #[serde(default)]
    bsa_max_size_mb: u32,
    dry_run: bool,
    gpu_index: u32,
    optimization_mode: OptimizationMode,
    target_game: Game,
    input_path: String,
    mods_blacklist: Vec<String>,
    #[serde(rename = "base_per_file_settings_")]
    base_per_file_settings: PerFileSettings,
    #[serde(rename = "per_file_settings_")]
    per_file_settings: Vec<PerFileSettings>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Settings {
    #[serde(default)]
    gui: GuiSettings,
    #[serde(default)]
    run_context: Option<RunContext>,
    profiles_: Vec<(String, Profile)>,
    current_profile_index_: usize,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum AssetOperation {
    Meshes,
    Textures,
    Animations,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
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

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum FilePatternKind {
    #[default]
    FolderAndExtension,
    Glob,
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

fn default_true() -> bool {
    true
}

mod operations;
mod patterns;
mod rules;
mod settings;

use operations::{resize_options, resize_summary, resize_variant};
use settings::{save_rule_change, settings_from_file_checked, settings_path};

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
