use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{RuntimeMeshSettings, RuntimePerFileSettings, RuntimeProfile, RuntimeTextureSettings};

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

impl Settings {
    fn current_profile(&self) -> &(String, Profile) {
        &self.profiles_[self.current_profile_index_]
    }

    fn migrate_legacy_settings(&mut self) -> Result<(), String> {
        self.validate()?;
        if self.run_context.is_none() {
            self.run_context = Some(RunContext::from_profile(&self.current_profile().1));
        }
        if self.gui.workspace.is_none() {
            self.gui.workspace = Some(if self.gui.gui_mode == GuiMode::QuickOptimize {
                Workspace::QuickTasks
            } else {
                Workspace::Customize
            });
        }
        if self.gui.quick_target_game.is_none() {
            self.gui.quick_target_game = Some(match self.current_profile().1.target_game {
                Game::Sle | Game::Sse => self.current_profile().1.target_game,
                _ => Game::Sse,
            });
        }
        Ok(())
    }

    fn synchronize_legacy_fields(&mut self) {
        if let Some(run_context) = self.run_context.as_ref()
            && let Some((_, profile)) = self.profiles_.get_mut(self.current_profile_index_)
        {
            run_context.apply_to(profile);
        }
        if let Some(workspace) = self.gui.workspace {
            self.gui.gui_mode = match workspace {
                Workspace::QuickTasks => GuiMode::QuickOptimize,
                Workspace::Customize => GuiMode::Advanced,
            };
        }
    }

    fn run_context(&self) -> &RunContext {
        self.run_context
            .as_ref()
            .expect("settings must be migrated after loading")
    }

    fn workspace(&self) -> Workspace {
        self.gui.workspace.unwrap_or_else(|| {
            if self.gui.gui_mode == GuiMode::QuickOptimize {
                Workspace::QuickTasks
            } else {
                Workspace::Customize
            }
        })
    }

    fn quick_target_game(&self) -> Game {
        self.gui
            .quick_target_game
            .unwrap_or_else(|| match self.current_profile().1.target_game {
                Game::Sle | Game::Sse => self.current_profile().1.target_game,
                _ => Game::Sse,
            })
    }

    fn validate(&self) -> Result<(), String> {
        if self.profiles_.is_empty() {
            return Err("CAO settings must contain at least one profile".to_owned());
        }
        if self.current_profile_index_ >= self.profiles_.len() {
            return Err("CAO settings current profile index is out of range".to_owned());
        }
        Ok(())
    }

    fn validate_profiles(&self) -> Result<(), String> {
        for (_, profile) in &self.profiles_ {
            profile.validate()?;
        }
        Ok(())
    }
}

fn default_true() -> bool {
    true
}

impl Pattern {
    fn wildcard(pattern: &str) -> Self {
        Self {
            pattern: pattern.to_owned(),
            pattern_type: 0,
            name: String::new(),
            folder: None,
            extension: None,
        }
    }

    fn regex(pattern: &str) -> Self {
        Self {
            pattern: pattern.to_owned(),
            pattern_type: 1,
            name: String::new(),
            folder: None,
            extension: None,
        }
    }

    fn simple_rule(folder: &str, extension: &str, name: &str) -> Result<Self, String> {
        let folder = normalize_rule_folder(folder)?;
        let extension = normalize_rule_extension(extension)?;
        if folder.is_empty() && extension.is_empty() {
            return Err("A folder-and-extension rule needs a folder or an extension.".to_owned());
        }
        Ok(Self {
            pattern: simple_rule_key(&folder, &extension),
            pattern_type: 2,
            name: name.trim().to_owned(),
            folder: Some(folder),
            extension: Some(extension),
        })
    }
}

fn normalize_rule_folder(folder: &str) -> Result<String, String> {
    let folder = folder.trim().replace('\\', "/");
    if folder
        .chars()
        .any(|character| matches!(character, '*' | '?' | '[' | ']'))
    {
        return Err("Folder paths cannot contain wildcard characters.".to_owned());
    }
    if folder.starts_with('/') || (folder.len() > 1 && folder.as_bytes()[1] == b':') {
        return Err("The folder must be relative to the input files.".to_owned());
    }
    let path = Path::new(&folder);
    let mut components = Vec::new();
    for component in path.components() {
        match component {
            std::path::Component::Normal(component) => {
                components.push(component.to_string_lossy().into_owned());
            }
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir | std::path::Component::RootDir => {
                return Err("The folder cannot go above the input files.".to_owned());
            }
            std::path::Component::Prefix(_) => {
                return Err("The folder must be relative to the input files.".to_owned());
            }
        }
    }
    Ok(components.join("/"))
}

fn normalize_rule_extension(extension: &str) -> Result<String, String> {
    let mut extension = extension.trim().to_owned();
    if extension.is_empty() {
        return Ok(extension);
    }
    if !extension.starts_with('.') {
        extension.insert(0, '.');
    }
    if extension.len() == 1
        || extension.chars().any(|character| {
            matches!(
                character,
                '/' | '\\' | '*' | '?' | '[' | ']' | ' ' | '\t' | '\r' | '\n'
            )
        })
    {
        return Err(
            "The extension must be a suffix without path or wildcard characters.".to_owned(),
        );
    }
    Ok(extension)
}

fn simple_rule_key(folder: &str, extension: &str) -> String {
    format!(
        "@simple-rule:{}:{folder}:{}:{extension}",
        folder.len(),
        extension.len()
    )
}

impl TextureSettings {
    fn for_game(game: Game) -> Self {
        Self {
            game,
            compress: game.compress_by_default(),
            resize: ResizeVariant {
                index: 0,
                value: Value::Null,
            },
            mipmaps: true,
            landscape_textures: Vec::new(),
        }
    }

    fn into_runtime(self) -> Result<RuntimeTextureSettings, String> {
        let mut settings = RuntimeTextureSettings {
            game: self.game.code(),
            compress: self.compress,
            mipmaps: self.mipmaps,
            resize_kind: self.resize.index,
            width: 0,
            height: 0,
            ratio: 0,
            min_width: 0,
            min_height: 0,
            landscape_textures: self.landscape_textures,
        };

        match self.resize.index {
            0 => {}
            1 => {
                let ratio: ResizeRatio = serde_json::from_value(self.resize.value)
                    .map_err(|error| format!("invalid texture resize ratio: {error}"))?;
                settings.ratio = ratio.ratio;
                settings.min_width = ratio.min.w;
                settings.min_height = ratio.min.h;
            }
            2 => {
                let dimension: Dimension = serde_json::from_value(self.resize.value)
                    .map_err(|error| format!("invalid texture resize dimensions: {error}"))?;
                settings.width = dimension.w;
                settings.height = dimension.h;
            }
            kind => return Err(format!("unknown texture resize kind: {kind}")),
        }

        Ok(settings)
    }
}

#[derive(Deserialize)]
struct Dimension {
    w: usize,
    h: usize,
}

#[derive(Deserialize)]
struct ResizeRatio {
    ratio: u8,
    min: Dimension,
}

fn resize_options(resize: &ResizeVariant) -> Result<TextureResizeOptions, String> {
    match resize.index {
        0 => Ok(TextureResizeOptions::default()),
        1 => {
            let ratio: ResizeRatio = serde_json::from_value(resize.value.clone())
                .map_err(|error| format!("invalid texture resize ratio: {error}"))?;
            Ok(TextureResizeOptions {
                mode: 1,
                ratio: ratio.ratio,
                min_width: u32::try_from(ratio.min.w)
                    .map_err(|error| format!("invalid minimum resize width: {error}"))?,
                min_height: u32::try_from(ratio.min.h)
                    .map_err(|error| format!("invalid minimum resize height: {error}"))?,
                ..TextureResizeOptions::default()
            })
        }
        2 => {
            let dimension: Dimension = serde_json::from_value(resize.value.clone())
                .map_err(|error| format!("invalid texture resize dimensions: {error}"))?;
            Ok(TextureResizeOptions {
                mode: 2,
                width: u32::try_from(dimension.w)
                    .map_err(|error| format!("invalid resize width: {error}"))?,
                height: u32::try_from(dimension.h)
                    .map_err(|error| format!("invalid resize height: {error}"))?,
                ..TextureResizeOptions::default()
            })
        }
        kind => Err(format!("unknown texture resize mode: {kind}")),
    }
}

fn resize_variant(options: TextureResizeOptions) -> Result<ResizeVariant, String> {
    let value = match options.mode {
        0 => Value::Null,
        1 if options.ratio > 0 => json!({
            "ratio": options.ratio,
            "min": { "w": options.min_width, "h": options.min_height },
        }),
        1 => return Err("resize ratio must be greater than zero".to_owned()),
        2 if options.width > 0 && options.height > 0 => {
            json!({ "w": options.width, "h": options.height })
        }
        2 => return Err("fixed resize width and height must be greater than zero".to_owned()),
        mode => return Err(format!("unknown texture resize mode: {mode}")),
    };
    Ok(ResizeVariant {
        index: options.mode,
        value,
    })
}

impl NifSettings {
    fn into_runtime(self) -> RuntimeMeshSettings {
        RuntimeMeshSettings {
            target_game: self.target_game.code(),
            rename_referenced_textures: self.rename_referenced_textures,
            optimize: self.optimize,
            headpart_meshes: self.headpart_meshes,
        }
    }
}

impl PerFileSettings {
    fn for_game(game: Game) -> Self {
        Self {
            pack: true,
            tex_optimize: 2,
            tex: TextureSettings::for_game(game),
            nif_optimize: 2,
            nif: NifSettings {
                target_game: game,
                rename_referenced_textures: true,
                optimize: false,
                headpart_meshes: Vec::new(),
            },
            hkx_optimize: 2,
            hkx_target: game,
            pattern: Pattern::wildcard("*"),
        }
    }

    fn into_runtime(self) -> Result<RuntimePerFileSettings, String> {
        if self.pattern.pattern_type > 2 {
            return Err(format!(
                "unknown file pattern type: {}",
                self.pattern.pattern_type
            ));
        }
        let (simple_folder, simple_extension) =
            if self.pattern.pattern_type == 2 {
                let folder =
                    self.pattern.folder.as_deref().ok_or_else(|| {
                        "simple file rules must include a folder field".to_owned()
                    })?;
                let extension = self.pattern.extension.as_deref().ok_or_else(|| {
                    "simple file rules must include an extension field".to_owned()
                })?;
                let normalized = Pattern::simple_rule(folder, extension, &self.pattern.name)?;
                if normalized.pattern != self.pattern.pattern {
                    return Err(
                        "simple file rule key does not match its folder and extension".to_owned(),
                    );
                }
                (
                    normalized.folder.unwrap_or_default(),
                    normalized.extension.unwrap_or_default(),
                )
            } else {
                (String::new(), String::new())
            };

        Ok(RuntimePerFileSettings {
            pack: self.pack,
            pattern: self.pattern.pattern,
            pattern_type: self.pattern.pattern_type,
            rule_name: self.pattern.name,
            simple_folder,
            simple_extension,
            tex_optimize: self.tex_optimize,
            tex: self.tex.into_runtime()?,
            nif_optimize: self.nif_optimize,
            nif: self.nif.into_runtime(),
            hkx_optimize: self.hkx_optimize,
            hkx_target: self.hkx_target.code(),
        })
    }
}

impl Profile {
    fn for_game(game: Game) -> Self {
        let mut profile = Self {
            bsa_operation: None,
            bsa_make_dummy_plugins: true,
            bsa_remove_files: true,
            bsa_allow_compression: true,
            bsa_make_overrides: false,
            bsa_max_size_mb: 0,
            dry_run: false,
            gpu_index: 0,
            optimization_mode: OptimizationMode::SingleMod,
            target_game: game,
            input_path: String::new(),
            mods_blacklist: Vec::new(),
            base_per_file_settings: PerFileSettings::for_game(game),
            per_file_settings: Vec::new(),
        };

        if game == Game::Fnv {
            profile.bsa_allow_compression = false;
            profile.bsa_make_overrides = true;
            profile.base_per_file_settings.pack = false;

            let mut lod_atlases = PerFileSettings::for_game(game);
            lod_atlases.pattern = Pattern::wildcard("textures/landscape/lod/*.dds");
            lod_atlases.tex_optimize = 0;

            let mut lod_textures = PerFileSettings::for_game(game);
            lod_textures.pattern = Pattern::regex(r".*lod(_[nsdgpe])?\.dds");
            lod_textures.tex_optimize = 0;

            let mut ui_textures = PerFileSettings::for_game(game);
            ui_textures.pattern = Pattern::regex(r"textures/interface/.*\.dds");
            ui_textures.tex_optimize = 0;

            let mut dds = PerFileSettings::for_game(game);
            dds.pattern = Pattern::wildcard("*.dds");
            dds.tex.compress = true;
            dds.tex.resize = ResizeVariant {
                index: 2,
                value: json!({"w": 2048, "h": 2048}),
            };

            let mut tga = PerFileSettings::for_game(game);
            tga.pattern = Pattern::wildcard("*.tga");
            tga.tex_optimize = 0;

            let mut meshes = PerFileSettings::for_game(game);
            meshes.pattern = Pattern::wildcard("*.nif");
            meshes.nif_optimize = 0;

            let mut sounds = PerFileSettings::for_game(game);
            sounds.pattern = Pattern::wildcard("*.[ow][ga][gv]");

            profile.per_file_settings = vec![
                lod_atlases,
                lod_textures,
                ui_textures,
                dds,
                tga,
                meshes,
                sounds,
            ];
        }

        profile
    }

    fn into_runtime(self) -> Result<RuntimeProfile, String> {
        let mut per_file_settings = self
            .per_file_settings
            .into_iter()
            .map(PerFileSettings::into_runtime)
            .collect::<Result<Vec<_>, _>>()?;
        per_file_settings.push(self.base_per_file_settings.into_runtime()?);

        Ok(RuntimeProfile {
            optimization_mode: self.optimization_mode.code(),
            bsa_operation: self.bsa_operation.map_or(0, BsaOperation::code),
            bsa_make_dummy_plugins: self.bsa_make_dummy_plugins,
            bsa_remove_files: self.bsa_remove_files,
            bsa_allow_compression: self.bsa_allow_compression,
            bsa_make_overrides: self.bsa_make_overrides,
            bsa_max_size_mb: self.bsa_max_size_mb,
            dry_run: self.dry_run,
            target_game: self.target_game.code(),
            per_file_settings,
        })
    }

    fn validate(&self) -> Result<(), String> {
        let runtime = self.clone().into_runtime()?;
        crate::manager::validate_profile_rules(runtime.per_file_settings)
    }
}

fn default_settings() -> Settings {
    let gui = GuiSettings {
        workspace: Some(Workspace::QuickTasks),
        quick_target_game: Some(Game::Sse),
        ..GuiSettings::default()
    };
    let profiles = vec![
        ("FNV".to_owned(), Profile::for_game(Game::Fnv)),
        ("SSE".to_owned(), Profile::for_game(Game::Sse)),
        ("SLE".to_owned(), Profile::for_game(Game::Sle)),
        ("FO4NG".to_owned(), Profile::for_game(Game::Fo4)),
        ("Starfield".to_owned(), Profile::for_game(Game::Starfield)),
    ];
    let run_context = RunContext::from_profile(&profiles[0].1);
    Settings {
        gui,
        run_context: Some(run_context),
        profiles_: profiles,
        current_profile_index_: 0,
    }
}

#[cfg(test)]
pub(super) fn default_runtime_profile() -> Result<RuntimeProfile, String> {
    let settings = default_settings();
    settings.profiles_[settings.current_profile_index_]
        .1
        .clone()
        .into_runtime()
}

const APP_NAME: &str = "cathedral_assets_optimizer";

fn env_path(variable: &str) -> Option<PathBuf> {
    let value = env::var_os(variable)?;
    (!value.is_empty()).then(|| PathBuf::from(value))
}

#[cfg(windows)]
fn home_directory() -> Option<PathBuf> {
    env_path("USERPROFILE").or_else(|| {
        Some(PathBuf::from(format!(
            "{}{}",
            env::var_os("HOMEDRIVE")?.to_string_lossy(),
            env::var_os("HOMEPATH")?.to_string_lossy()
        )))
    })
}

#[cfg(unix)]
fn home_directory() -> Option<PathBuf> {
    use std::{ffi::CStr, os::unix::ffi::OsStrExt};

    let uid = unsafe { libc::getuid() };
    if uid != 0
        && let Some(home) = env_path("HOME")
    {
        return Some(home);
    }

    let user = unsafe { libc::getpwuid(uid) };
    if user.is_null() {
        return None;
    }
    let directory = unsafe { (*user).pw_dir };
    if directory.is_null() {
        return None;
    }
    let bytes = unsafe { CStr::from_ptr(directory) }.to_bytes();
    Some(PathBuf::from(std::ffi::OsStr::from_bytes(bytes)))
}

fn config_home() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        env_path("APPDATA").or_else(|| home_directory().map(|home| home.join("AppData/Roaming")))
    }
    #[cfg(target_os = "macos")]
    {
        home_directory().map(|home| home.join("Library/Application Support"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        xdg_directory("XDG_CONFIG_HOME", ".config")
    }
}

fn state_home() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        env_path("LOCALAPPDATA").or_else(|| home_directory().map(|home| home.join("AppData/Local")))
    }
    #[cfg(target_os = "macos")]
    {
        home_directory().map(|home| home.join("Library/Application Support"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        xdg_directory("XDG_STATE_HOME", ".local/state")
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn xdg_directory(variable: &str, fallback: &str) -> Option<PathBuf> {
    if let Some(value) = env::var_os(variable) {
        let path = PathBuf::from(value);
        return path.is_absolute().then_some(path);
    }
    home_directory().map(|home| home.join(fallback))
}

fn application_directory(base: Option<PathBuf>, fallback_name: &str) -> PathBuf {
    let fallback = env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(fallback_name);
    let Some(base) = base else {
        return fallback;
    };
    let directory = base.join(APP_NAME);
    if fs::create_dir_all(&directory).is_ok() {
        directory
    } else {
        fallback
    }
}

fn config_directory() -> PathBuf {
    application_directory(config_home(), "config")
}

pub(super) fn config_directory_for_gui() -> PathBuf {
    config_directory()
}

pub(super) fn state_directory() -> PathBuf {
    application_directory(state_home(), "state")
}

fn settings_path() -> PathBuf {
    config_directory().join("settings.json")
}

#[cfg(test)]
fn settings_from_file(path: &Path) -> Settings {
    settings_from_file_checked(path).unwrap_or_else(|_| default_settings())
}

fn settings_from_file_checked(path: &Path) -> Result<Settings, String> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(default_settings());
        }
        Err(error) => {
            return Err(format!(
                "Failed to read CAO settings {}: {error}",
                path.display()
            ));
        }
    };
    let mut settings = serde_json::from_slice::<Settings>(&bytes)
        .map_err(|error| format!("CAO settings {} are invalid JSON: {error}", path.display()))?;
    settings
        .migrate_legacy_settings()
        .map_err(|error| format!("CAO settings {} are invalid: {error}", path.display()))?;
    settings
        .validate_profiles()
        .map_err(|error| format!("A CAO profile in {} is invalid: {error}", path.display()))?;
    Ok(settings)
}

pub(super) fn profile_names_for_gui() -> Result<Vec<String>, String> {
    let settings = settings_from_file_checked(&settings_path())?;
    Ok(settings
        .profiles_
        .into_iter()
        .map(|(name, _)| name)
        .collect())
}

pub(super) fn current_profile_name_for_gui() -> Result<String, String> {
    let settings = settings_from_file_checked(&settings_path())?;
    settings
        .profiles_
        .get(settings.current_profile_index_)
        .map(|(name, _)| name.clone())
        .ok_or_else(|| "CAO settings current profile index is out of range".to_owned())
}

pub(super) fn gui_preferences_for_gui() -> Result<GuiPreferences, String> {
    let settings = settings_from_file_checked(&settings_path())?;
    Ok(GuiPreferences {
        workspace: settings.workspace(),
        quick_target_game: settings.quick_target_game(),
        theme: settings.gui.gui_theme,
        selected_pattern: settings.gui.selected_pattern,
    })
}

pub(super) fn save_gui_preferences_for_gui(preferences: GuiPreferences) -> Result<(), String> {
    let path = settings_path();
    let mut settings = settings_from_file_checked(&path)?;
    settings.gui.workspace = Some(preferences.workspace);
    settings.gui.quick_target_game = Some(preferences.quick_target_game);
    settings.gui.gui_mode = match preferences.workspace {
        Workspace::QuickTasks => GuiMode::QuickOptimize,
        Workspace::Customize => GuiMode::Advanced,
    };
    settings.gui.gui_theme = preferences.theme;
    settings.gui.selected_pattern = preferences.selected_pattern;
    save_rule_change(&settings)
}

pub(super) fn run_context_for_gui() -> Result<RunContext, String> {
    let settings = settings_from_file_checked(&settings_path())?;
    Ok(settings.run_context().clone())
}

pub(super) fn save_run_context_for_gui(run_context: RunContext) -> Result<(), String> {
    let path = settings_path();
    let mut settings = settings_from_file_checked(&path)?;
    settings.run_context = Some(run_context);
    save_rule_change(&settings)
}

pub(super) fn select_profile_for_gui(name: &str) -> Result<(), String> {
    let path = settings_path();
    let mut settings = settings_from_file_checked(&path)?;
    settings.current_profile_index_ = settings
        .profiles_
        .iter()
        .position(|(existing, _)| existing == name)
        .ok_or_else(|| format!("Profile not found: {name}"))?;
    save_rule_change(&settings)
}

pub(super) fn update_profile_game_for_gui(name: &str, game: Game) -> Result<(), String> {
    let path = settings_path();
    let mut settings = settings_from_file_checked(&path)?;
    let (_, profile) = settings
        .profiles_
        .iter_mut()
        .find(|(existing, _)| existing == name)
        .ok_or_else(|| format!("Profile not found: {name}"))?;
    profile.target_game = game;
    save_rule_change(&settings)
}

pub(super) fn import_profile_for_gui(path: &Path) -> Result<(String, Vec<String>), String> {
    let mut profile = load_profile_file(path)?;
    let name = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.trim().is_empty())
        .ok_or_else(|| "The selected profile file has no valid name.".to_owned())?
        .to_owned();
    let settings_path = settings_path();
    let mut settings = settings_from_file_checked(&settings_path)?;
    if settings
        .profiles_
        .iter()
        .any(|(existing, _)| existing == &name)
    {
        return Err(format!("A profile named '{name}' already exists."));
    }
    profile.input_path.clear();
    profile.optimization_mode = OptimizationMode::SingleMod;
    profile.dry_run = false;
    profile.mods_blacklist.clear();
    settings.profiles_.push((name.clone(), profile));
    settings.current_profile_index_ = settings.profiles_.len() - 1;
    settings.validate()?;
    settings.validate_profiles()?;
    write_settings_file(&settings_path, &settings)?;
    Ok((
        name,
        settings
            .profiles_
            .into_iter()
            .map(|(profile_name, _)| profile_name)
            .collect(),
    ))
}

pub(super) fn export_profile_for_gui(name: &str, path: &Path) -> Result<(), String> {
    let settings = settings_from_file_checked(&settings_path())?;
    let mut profile = settings
        .profiles_
        .iter()
        .find(|(existing, _)| existing == name)
        .map(|(_, profile)| profile.clone())
        .ok_or_else(|| format!("Profile not found: {name}"))?;
    settings.run_context().apply_to(&mut profile);
    let contents = serde_json::to_vec_pretty(&profile)
        .map_err(|error| format!("Failed to serialize profile '{name}': {error}"))?;
    fs::write(path, contents)
        .map_err(|error| format!("Failed to export profile to {}: {error}", path.display()))
}

fn write_settings_file(path: &Path, settings: &Settings) -> Result<(), String> {
    let mut serializable = settings.clone();
    serializable.synchronize_legacy_fields();
    let contents = serde_json::to_vec_pretty(&serializable)
        .map_err(|error| format!("Failed to serialize CAO settings: {error}"))?;
    let temporary_path = path.with_extension(format!("json.tmp.{}", std::process::id()));
    fs::write(&temporary_path, contents).map_err(|error| {
        format!(
            "Failed to save CAO settings {}: {error}",
            temporary_path.display()
        )
    })?;
    #[cfg(windows)]
    if path.exists() {
        let backup_path = path.with_extension(format!("json.bak.{}", std::process::id()));
        if backup_path.exists() {
            return Err(format!(
                "A previous settings backup exists at {}. Resolve it before saving again.",
                backup_path.display()
            ));
        }
        fs::rename(path, &backup_path).map_err(|error| {
            format!(
                "Failed to preserve existing CAO settings {}: {error}",
                path.display()
            )
        })?;
        if let Err(error) = fs::rename(&temporary_path, path) {
            let restore = fs::rename(&backup_path, path);
            return Err(match restore {
                Ok(()) => format!("Failed to save CAO settings {}: {error}", path.display()),
                Err(restore_error) => format!(
                    "Failed to save settings ({error}) and restore the previous file ({restore_error}); backup remains at {}",
                    backup_path.display()
                ),
            });
        }
        fs::remove_file(&backup_path).map_err(|error| {
            format!(
                "Settings were saved, but backup {} could not be removed: {error}",
                backup_path.display()
            )
        })?;
        return Ok(());
    }
    fs::rename(&temporary_path, path)
        .map_err(|error| format!("Failed to save CAO settings {}: {error}", path.display()))
}

fn set_operation(enabled: bool, is_default: bool, value: &mut u8) {
    if enabled {
        if is_default && *value == 0 {
            *value = 2;
        }
    } else {
        *value = 0;
    }
}

fn apply_profile_operations(
    profile: &mut Profile,
    game: Game,
    operations: &JobOperations,
) -> Result<(), String> {
    profile.target_game = game;
    profile.bsa_operation = match operations.archive {
        ArchiveJobOperation::None => None,
        ArchiveJobOperation::Create => Some(BsaOperation::Create),
        ArchiveJobOperation::Extract => Some(BsaOperation::Extract),
    };
    profile.bsa_remove_files = operations.remove_packed_files;
    profile.bsa_allow_compression = operations.compress_archives;
    profile.bsa_make_dummy_plugins = operations.make_dummy_plugins;
    profile.bsa_make_overrides = operations.make_overrides;
    profile.bsa_max_size_mb = operations.bsa_max_size_mb;

    let update_game = |settings: &mut PerFileSettings| {
        settings.tex.game = game;
        settings.nif.target_game = game;
        settings.hkx_target = game;
    };
    update_game(&mut profile.base_per_file_settings);
    let defaults = &mut profile.base_per_file_settings;
    set_operation(
        operations.assets.contains(&AssetOperation::Meshes),
        true,
        &mut defaults.nif_optimize,
    );
    set_operation(
        operations.assets.contains(&AssetOperation::Textures),
        true,
        &mut defaults.tex_optimize,
    );
    set_operation(
        operations.assets.contains(&AssetOperation::Animations),
        true,
        &mut defaults.hkx_optimize,
    );
    defaults.pack = operations.pack;
    defaults.tex.compress = operations.compress_textures;
    defaults.tex.mipmaps = operations.generate_mipmaps;
    defaults.nif.rename_referenced_textures = operations.rename_texture_references;
    defaults.nif.optimize = operations.optimize_mesh_data;
    defaults.tex.resize = resize_variant(operations.texture_resize)?;

    for settings in &mut profile.per_file_settings {
        update_game(settings);
    }
    Ok(())
}

fn operations_from_profile(profile: &Profile) -> Result<JobOperations, String> {
    let defaults = &profile.base_per_file_settings;
    let mut assets = BTreeSet::new();
    if defaults.nif_optimize > 0 {
        assets.insert(AssetOperation::Meshes);
    }
    if defaults.tex_optimize > 0 {
        assets.insert(AssetOperation::Textures);
    }
    if defaults.hkx_optimize > 0 {
        assets.insert(AssetOperation::Animations);
    }
    Ok(JobOperations {
        assets,
        archive: match profile.bsa_operation {
            Some(BsaOperation::Create) => ArchiveJobOperation::Create,
            Some(BsaOperation::Extract) => ArchiveJobOperation::Extract,
            None => ArchiveJobOperation::None,
        },
        bsa_max_size_mb: profile.bsa_max_size_mb,
        dry_run: profile.dry_run,
        pack: defaults.pack,
        remove_packed_files: profile.bsa_remove_files,
        compress_textures: defaults.tex.compress,
        generate_mipmaps: defaults.tex.mipmaps,
        rename_texture_references: defaults.nif.rename_referenced_textures,
        optimize_mesh_data: defaults.nif.optimize,
        compress_archives: profile.bsa_allow_compression,
        make_dummy_plugins: profile.bsa_make_dummy_plugins,
        make_overrides: profile.bsa_make_overrides,
        texture_resize: resize_options(&defaults.tex.resize)?,
    })
}

pub(super) fn quick_task_operations(
    game: Game,
    task: QuickTask,
    remove_packed_files: bool,
    dry_run: bool,
) -> Result<JobOperations, String> {
    let profile = Profile::for_game(game);
    let mut operations = operations_from_profile(&profile)?;
    operations.dry_run = dry_run;
    match task {
        QuickTask::PrepareSkyrimAssets => {
            operations.archive = ArchiveJobOperation::None;
        }
        QuickTask::ExtractBsa => {
            operations.archive = ArchiveJobOperation::Extract;
            operations.assets.clear();
            operations.pack = false;
            operations.remove_packed_files = false;
            operations.make_dummy_plugins = false;
            operations.make_overrides = false;
        }
        QuickTask::CreateBsa => {
            operations.archive = ArchiveJobOperation::Create;
            operations.assets.clear();
            operations.pack = true;
            operations.remove_packed_files = remove_packed_files;
            operations.make_dummy_plugins = true;
            operations.make_overrides = false;
        }
    }
    Ok(operations)
}

fn resize_summary(resize: &ResizeVariant) -> String {
    match resize.index {
        0 => "No resize".to_owned(),
        1 => {
            let ratio = resize.value.get("ratio").and_then(Value::as_u64);
            let min = resize.value.get("min");
            let width = min.and_then(|value| value.get("w")).and_then(Value::as_u64);
            let height = min.and_then(|value| value.get("h")).and_then(Value::as_u64);
            match (ratio, width, height) {
                (Some(ratio), Some(width), Some(height)) => {
                    format!("Resize by ratio {ratio}, minimum {width}×{height}")
                }
                _ => "Resize ratio settings are invalid".to_owned(),
            }
        }
        2 => {
            let width = resize.value.get("w").and_then(Value::as_u64);
            let height = resize.value.get("h").and_then(Value::as_u64);
            match (width, height) {
                (Some(width), Some(height)) => format!("Resize to {width}×{height}"),
                _ => "Resize dimensions are invalid".to_owned(),
            }
        }
        _ => format!("Unknown resize mode {}", resize.index),
    }
}

pub(super) fn profile_defaults_for_gui(name: &str) -> Result<ProfileDefaults, String> {
    let settings = settings_from_file_checked(&settings_path())?;
    let (_, profile) = settings
        .profiles_
        .into_iter()
        .find(|(existing, _)| existing == name)
        .ok_or_else(|| format!("Profile not found: {name}"))?;
    Ok(ProfileDefaults {
        target_game: profile.target_game,
        operations: operations_from_profile(&profile)?,
        texture_resize: resize_options(&profile.base_per_file_settings.tex.resize)?,
        texture_resize_summary: resize_summary(&profile.base_per_file_settings.tex.resize),
    })
}

pub(super) fn runtime_profile_for_job(
    name: &str,
    target_game: Game,
    operations: JobOperations,
) -> Result<RuntimeProfile, String> {
    let settings = settings_from_file_checked(&settings_path())?;
    let (_, mut profile) = settings
        .profiles_
        .into_iter()
        .find(|(existing, _)| existing == name)
        .ok_or_else(|| format!("Profile not found: {name}"))?;
    apply_profile_operations(&mut profile, target_game, &operations)?;
    profile.dry_run = operations.dry_run;
    let mut runtime = profile.into_runtime()?;
    runtime.optimization_mode = 0;
    Ok(runtime)
}

pub(super) fn runtime_profile_for_quick_task(
    target_game: Game,
    operations: JobOperations,
) -> Result<RuntimeProfile, String> {
    let mut profile = Profile::for_game(target_game);
    apply_profile_operations(&mut profile, target_game, &operations)?;
    profile.dry_run = operations.dry_run;
    let mut runtime = profile.into_runtime()?;
    runtime.optimization_mode = 0;
    Ok(runtime)
}

pub(super) fn save_profile_for_job(
    name: &str,
    source_name: &str,
    target_game: Game,
    operations: JobOperations,
) -> Result<Vec<String>, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Profile name cannot be empty.".to_owned());
    }
    let path = settings_path();
    let mut settings = settings_from_file_checked(&path)?;

    let index = if let Some(index) = settings
        .profiles_
        .iter()
        .position(|(existing, _)| existing == name)
    {
        index
    } else {
        let mut source = settings
            .profiles_
            .iter()
            .find(|(existing, _)| existing == source_name)
            .map(|(_, profile)| profile.clone())
            .unwrap_or_else(|| Profile::for_game(target_game));
        source.input_path.clear();
        source.optimization_mode = OptimizationMode::SingleMod;
        source.mods_blacklist.clear();
        settings.profiles_.push((name.to_owned(), source));
        settings.profiles_.len() - 1
    };

    apply_profile_operations(&mut settings.profiles_[index].1, target_game, &operations)?;
    settings.current_profile_index_ = index;
    settings.validate()?;
    settings.validate_profiles()?;

    write_settings_file(&path, &settings)?;

    Ok(settings
        .profiles_
        .into_iter()
        .map(|(profile_name, _)| profile_name)
        .collect())
}

pub(super) fn delete_profile_for_gui(name: &str) -> Result<Vec<String>, String> {
    let path = settings_path();
    let mut settings = settings_from_file_checked(&path)?;
    if settings.profiles_.len() <= 1 {
        return Err("CAO must keep at least one profile.".to_owned());
    }
    let index = settings
        .profiles_
        .iter()
        .position(|(existing, _)| existing == name)
        .ok_or_else(|| format!("Profile not found: {name}"))?;
    settings.profiles_.remove(index);
    settings.current_profile_index_ = settings
        .current_profile_index_
        .min(settings.profiles_.len() - 1);
    settings.validate()?;
    settings.validate_profiles()?;
    write_settings_file(&path, &settings)?;
    Ok(settings
        .profiles_
        .into_iter()
        .map(|(profile_name, _)| profile_name)
        .collect())
}

pub(super) fn file_rules_for_gui(profile_name: &str) -> Result<Vec<FileRule>, String> {
    let settings = settings_from_file_checked(&settings_path())?;
    let (_, profile) = settings
        .profiles_
        .into_iter()
        .find(|(existing, _)| existing == profile_name)
        .ok_or_else(|| format!("Profile not found: {profile_name}"))?;
    Ok(profile
        .per_file_settings
        .into_iter()
        .map(|rule| file_rule_from_pattern(rule.pattern))
        .collect())
}

fn file_rule_from_pattern(pattern: Pattern) -> FileRule {
    FileRule {
        pattern: pattern.pattern,
        kind: match pattern.pattern_type {
            2 => FilePatternKind::FolderAndExtension,
            1 => FilePatternKind::RegularExpression,
            _ => FilePatternKind::Glob,
        },
        name: pattern.name,
        folder: pattern.folder.unwrap_or_default(),
        extension: pattern.extension.unwrap_or_default(),
    }
}

fn pattern_from_file_rule(rule: &FileRule) -> Result<Pattern, String> {
    let name = rule.name.trim();
    match rule.kind {
        FilePatternKind::FolderAndExtension => {
            Pattern::simple_rule(&rule.folder, &rule.extension, name)
        }
        FilePatternKind::Glob => {
            let pattern = rule.pattern.trim();
            if pattern.is_empty() {
                return Err("A glob file rule cannot be empty.".to_owned());
            }
            let mut pattern = Pattern::wildcard(pattern);
            pattern.name = name.to_owned();
            Ok(pattern)
        }
        FilePatternKind::RegularExpression => {
            let pattern = rule.pattern.trim();
            if pattern.is_empty() {
                return Err("A regular-expression file rule cannot be empty.".to_owned());
            }
            let mut pattern = Pattern::regex(pattern);
            pattern.name = name.to_owned();
            Ok(pattern)
        }
    }
}

pub(super) fn make_file_rule(
    kind: FilePatternKind,
    pattern: &str,
    name: &str,
    folder: &str,
    extension: &str,
) -> Result<FileRule, String> {
    let rule = FileRule {
        pattern: pattern.trim().to_owned(),
        kind,
        name: name.trim().to_owned(),
        folder: folder.trim().to_owned(),
        extension: extension.trim().to_owned(),
    };
    let pattern = pattern_from_file_rule(&rule)?;
    Ok(file_rule_from_pattern(pattern))
}

fn file_rule_options(settings: &PerFileSettings) -> Result<FileRuleOptions, String> {
    Ok(FileRuleOptions {
        pack: settings.pack,
        optimize_meshes: settings.nif_optimize > 0,
        optimize_textures: settings.tex_optimize > 0,
        convert_animations: settings.hkx_optimize > 0,
        compress_textures: settings.tex.compress,
        generate_mipmaps: settings.tex.mipmaps,
        rename_texture_references: settings.nif.rename_referenced_textures,
        optimize_mesh_data: settings.nif.optimize,
        texture_resize: resize_options(&settings.tex.resize)?,
    })
}

pub(super) fn file_rule_options_for_gui(
    profile_name: &str,
    rule: &FileRule,
) -> Result<FileRuleDetails, String> {
    let settings = settings_from_file_checked(&settings_path())?;
    let (_, profile) = settings
        .profiles_
        .into_iter()
        .find(|(existing, _)| existing == profile_name)
        .ok_or_else(|| format!("Profile not found: {profile_name}"))?;
    let selected_type = pattern_type(rule.kind);
    let rule = profile
        .per_file_settings
        .iter()
        .find(|existing| {
            existing.pattern.pattern == rule.pattern
                && existing.pattern.pattern_type == selected_type
        })
        .ok_or_else(|| format!("Rule not found: {}", rule.pattern))?;
    Ok(FileRuleDetails {
        options: file_rule_options(rule)?,
        texture_resize_summary: resize_summary(&rule.tex.resize),
    })
}

fn update_rule_options(
    settings: &mut PerFileSettings,
    options: &FileRuleOptions,
) -> Result<(), String> {
    settings.pack = options.pack;
    settings.nif_optimize = if options.optimize_meshes { 2 } else { 0 };
    settings.tex_optimize = if options.optimize_textures { 2 } else { 0 };
    settings.hkx_optimize = if options.convert_animations { 2 } else { 0 };
    settings.tex.compress = options.compress_textures;
    settings.tex.mipmaps = options.generate_mipmaps;
    settings.nif.rename_referenced_textures = options.rename_texture_references;
    settings.nif.optimize = options.optimize_mesh_data;
    settings.tex.resize = resize_variant(options.texture_resize)?;
    Ok(())
}

pub(super) fn update_file_rule_options_for_gui(
    profile_name: &str,
    rule: &FileRule,
    options: FileRuleOptions,
) -> Result<(), String> {
    let mut settings = settings_from_file_checked(&settings_path())?;
    let (_, profile) = settings
        .profiles_
        .iter_mut()
        .find(|(existing, _)| existing == profile_name)
        .ok_or_else(|| format!("Profile not found: {profile_name}"))?;
    let selected_type = pattern_type(rule.kind);
    let target = profile
        .per_file_settings
        .iter_mut()
        .find(|existing| {
            existing.pattern.pattern == rule.pattern
                && existing.pattern.pattern_type == selected_type
        })
        .ok_or_else(|| format!("Rule not found: {}", rule.pattern))?;
    update_rule_options(target, &options)?;
    save_rule_change(&settings)
}

fn pattern_type(kind: FilePatternKind) -> u8 {
    match kind {
        FilePatternKind::Glob => 0,
        FilePatternKind::RegularExpression => 1,
        FilePatternKind::FolderAndExtension => 2,
    }
}

fn add_rule_to_profile_with_source(
    profile: &mut Profile,
    rule: FileRule,
    copy_from: Option<&FileRule>,
) -> Result<(), String> {
    let pattern = pattern_from_file_rule(&rule)?;
    if profile.per_file_settings.iter().any(|existing| {
        existing.pattern.pattern == pattern.pattern
            || (!pattern.name.is_empty() && existing.pattern.name == pattern.name)
    }) {
        return Err("This profile already contains that file rule or rule name.".to_owned());
    }

    let mut updated = profile.clone();
    let mut new_rule = if let Some(copy_from) = copy_from {
        updated
            .per_file_settings
            .iter()
            .find(|existing| existing.pattern.pattern == copy_from.pattern)
            .cloned()
            .ok_or_else(|| format!("Settings source no longer exists: {}", copy_from.pattern))?
    } else {
        updated.base_per_file_settings.clone()
    };
    new_rule.pattern = pattern;
    updated.per_file_settings.insert(0, new_rule);
    updated.validate()?;
    *profile = updated;
    Ok(())
}

#[cfg(test)]
fn add_rule_to_profile(profile: &mut Profile, rule: FileRule) -> Result<(), String> {
    add_rule_to_profile_with_source(profile, rule, None)
}

fn update_rule_in_profile(
    profile: &mut Profile,
    old_rule: &FileRule,
    new_rule: FileRule,
) -> Result<(), String> {
    let new_pattern = pattern_from_file_rule(&new_rule)?;
    let old_type = pattern_type(old_rule.kind);
    let mut updated = profile.clone();
    let index = updated
        .per_file_settings
        .iter()
        .position(|existing| {
            existing.pattern.pattern == old_rule.pattern
                && existing.pattern.pattern_type == old_type
        })
        .ok_or_else(|| format!("Rule not found: {}", old_rule.pattern))?;
    if updated
        .per_file_settings
        .iter()
        .enumerate()
        .any(|(other, existing)| {
            other != index
                && (existing.pattern.pattern == new_pattern.pattern
                    || (!new_pattern.name.is_empty() && existing.pattern.name == new_pattern.name))
        })
    {
        return Err("This profile already contains that file rule or rule name.".to_owned());
    }
    updated.per_file_settings[index].pattern = new_pattern;
    updated.validate()?;
    *profile = updated;
    Ok(())
}

fn move_rule_in_profile(
    profile: &mut Profile,
    rule: &FileRule,
    direction: RuleMove,
) -> Result<(), String> {
    let selected_type = pattern_type(rule.kind);
    let mut updated = profile.clone();
    let index = updated
        .per_file_settings
        .iter()
        .position(|existing| {
            existing.pattern.pattern == rule.pattern
                && existing.pattern.pattern_type == selected_type
        })
        .ok_or_else(|| format!("Rule not found: {}", rule.pattern))?;
    let destination = match direction {
        RuleMove::Up => index.checked_sub(1),
        RuleMove::Down => (index + 1 < updated.per_file_settings.len()).then_some(index + 1),
    }
    .ok_or_else(|| "The rule is already at that end of the list.".to_owned())?;
    updated.per_file_settings.swap(index, destination);
    updated.validate()?;
    *profile = updated;
    Ok(())
}

fn delete_rule_from_profile(profile: &mut Profile, rule: &FileRule) -> Result<(), String> {
    let selected_type = pattern_type(rule.kind);
    let mut updated = profile.clone();
    let index = updated
        .per_file_settings
        .iter()
        .position(|existing| {
            existing.pattern.pattern == rule.pattern
                && existing.pattern.pattern_type == selected_type
        })
        .ok_or_else(|| format!("Rule not found: {}", rule.pattern))?;
    updated.per_file_settings.remove(index);
    updated.validate()?;
    *profile = updated;
    Ok(())
}

fn save_rule_change(settings: &Settings) -> Result<(), String> {
    settings.validate()?;
    settings.validate_profiles()?;
    write_settings_file(&settings_path(), settings)
}

pub(super) fn add_file_rule_for_gui(
    profile_name: &str,
    rule: FileRule,
    copy_from: Option<&FileRule>,
) -> Result<Vec<FileRule>, String> {
    let mut settings = settings_from_file_checked(&settings_path())?;
    let (_, profile) = settings
        .profiles_
        .iter_mut()
        .find(|(existing, _)| existing == profile_name)
        .ok_or_else(|| format!("Profile not found: {profile_name}"))?;
    add_rule_to_profile_with_source(profile, rule, copy_from)?;
    save_rule_change(&settings)?;
    file_rules_for_gui(profile_name)
}

pub(super) fn update_file_rule_for_gui(
    profile_name: &str,
    old_rule: &FileRule,
    new_rule: FileRule,
) -> Result<Vec<FileRule>, String> {
    let mut settings = settings_from_file_checked(&settings_path())?;
    let (_, profile) = settings
        .profiles_
        .iter_mut()
        .find(|(existing, _)| existing == profile_name)
        .ok_or_else(|| format!("Profile not found: {profile_name}"))?;
    update_rule_in_profile(profile, old_rule, new_rule)?;
    save_rule_change(&settings)?;
    file_rules_for_gui(profile_name)
}

pub(super) fn move_file_rule_for_gui(
    profile_name: &str,
    rule: &FileRule,
    direction: RuleMove,
) -> Result<Vec<FileRule>, String> {
    let mut settings = settings_from_file_checked(&settings_path())?;
    let (_, profile) = settings
        .profiles_
        .iter_mut()
        .find(|(existing, _)| existing == profile_name)
        .ok_or_else(|| format!("Profile not found: {profile_name}"))?;
    move_rule_in_profile(profile, rule, direction)?;
    save_rule_change(&settings)?;
    file_rules_for_gui(profile_name)
}

pub(super) fn delete_file_rule_for_gui(
    profile_name: &str,
    rule: &FileRule,
) -> Result<Vec<FileRule>, String> {
    let mut settings = settings_from_file_checked(&settings_path())?;
    let (_, profile) = settings
        .profiles_
        .iter_mut()
        .find(|(existing, _)| existing == profile_name)
        .ok_or_else(|| format!("Profile not found: {profile_name}"))?;
    delete_rule_from_profile(profile, rule)?;
    save_rule_change(&settings)?;
    file_rules_for_gui(profile_name)
}

pub(super) fn runtime_profile_for_name(name: &str) -> Result<(PathBuf, RuntimeProfile), String> {
    let settings = settings_from_file_checked(&settings_path())?;
    let (_, profile) = settings
        .profiles_
        .iter()
        .find(|(existing, _)| existing == name)
        .ok_or_else(|| format!("Profile not found: {name}"))?;
    let mut profile = profile.clone();
    settings.run_context().apply_to(&mut profile);
    Ok((PathBuf::from(&profile.input_path), profile.into_runtime()?))
}

pub(super) fn runtime_profile_from_file(path: &Path) -> Result<(PathBuf, RuntimeProfile), String> {
    let profile = load_profile_file(path)?;
    Ok((PathBuf::from(&profile.input_path), profile.into_runtime()?))
}

fn load_profile_file(path: &Path) -> Result<Profile, String> {
    let error = format!(
        "Failed to load profile from JSON file: {}. Check that the file exists and has a valid profile format.",
        path.display()
    );
    let contents = fs::read(path).map_err(|_| error.clone())?;
    let profile = serde_json::from_slice::<Profile>(&contents).map_err(|_| error.clone())?;
    profile.validate().map_err(|_| error)?;
    Ok(profile)
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        sync::atomic::{AtomicUsize, Ordering},
    };

    use serde_json::{Value, json};

    use super::{
        APP_NAME, ArchiveJobOperation, AssetOperation, BsaOperation, FilePatternKind, FileRule,
        Game, GuiMode, GuiTheme, JobOperations, OptimizationMode, Pattern, Profile, QuickTask,
        ResizeVariant, RuleMove, RunContext, TextureResizeOptions, Workspace, add_rule_to_profile,
        add_rule_to_profile_with_source, application_directory, apply_profile_operations,
        default_runtime_profile, default_settings, delete_rule_from_profile, load_profile_file,
        make_file_rule, move_rule_in_profile, operations_from_profile, quick_task_operations,
        resize_options, resize_variant, runtime_profile_from_file, settings_from_file,
        update_rule_in_profile, write_settings_file,
    };

    #[test]
    fn default_profiles_keep_names_order_and_current_selection() {
        let settings = default_settings();
        assert_eq!(
            settings
                .profiles_
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>(),
            ["FNV", "SSE", "SLE", "FO4NG", "Starfield"]
        );
        assert_eq!(settings.current_profile_index_, 0);
        assert!(settings.validate().is_ok());
    }

    #[test]
    fn temporary_gui_uses_the_builtin_selected_profile() {
        let profile = default_runtime_profile().unwrap();
        assert_eq!(profile.target_game, Game::Fnv.code());
        assert_eq!(profile.optimization_mode, 0);
        assert!(!profile.dry_run);
    }

    #[test]
    fn fnv_profile_defaults_preserve_special_rules_in_order() {
        let profile = Profile::for_game(Game::Fnv);
        let value = serde_json::to_value(&profile).unwrap();
        assert!(!profile.bsa_allow_compression);
        assert!(profile.bsa_make_overrides);
        assert!(!profile.base_per_file_settings.pack);
        assert_eq!(profile.per_file_settings.len(), 7);
        assert_eq!(
            value["per_file_settings_"][0]["pattern"]["pattern"],
            "textures/landscape/lod/*.dds"
        );
        assert_eq!(value["per_file_settings_"][1]["pattern"]["type"], "regex");
        assert_eq!(value["per_file_settings_"][3]["tex"]["resize"]["index"], 2);
        assert_eq!(
            value["per_file_settings_"][3]["tex"]["resize"]["value"],
            json!({"w": 2048, "h": 2048})
        );
        assert_eq!(value["per_file_settings_"][5]["nif_optimize"], 0);
    }

    #[test]
    fn game_profiles_keep_game_specific_texture_compression_defaults() {
        for (game, compress) in [
            (Game::Tes3, false),
            (Game::Sle, false),
            (Game::Sse, true),
            (Game::Fo4, true),
            (Game::Starfield, true),
        ] {
            let profile = Profile::for_game(game);
            assert_eq!(profile.base_per_file_settings.tex.compress, compress);
            let runtime = profile.into_runtime().unwrap();
            assert_eq!(runtime.per_file_settings.len(), 1);
        }
    }

    #[test]
    fn existing_profiles_default_to_the_game_archive_size_limit() {
        let profile = Profile::for_game(Game::Sse);
        let mut serialized = serde_json::to_value(&profile).unwrap();
        serialized
            .as_object_mut()
            .unwrap()
            .remove("bsa_max_size_mb");
        let loaded: Profile = serde_json::from_value(serialized).unwrap();
        assert_eq!(loaded.bsa_max_size_mb, 0);
        assert_eq!(loaded.into_runtime().unwrap().bsa_max_size_mb, 0);
    }

    #[test]
    fn profile_runtime_conversion_keeps_remove_files_default_and_rule_order() {
        let profile = Profile::for_game(Game::Fnv);
        let runtime = profile.into_runtime().unwrap();
        assert!(runtime.bsa_remove_files);
        assert_eq!(runtime.per_file_settings.len(), 8);
        assert_eq!(
            runtime.per_file_settings[0].pattern,
            "textures/landscape/lod/*.dds"
        );
        assert_eq!(runtime.per_file_settings[0].pattern_type, 0);
        assert_eq!(runtime.per_file_settings[3].tex.resize_kind, 2);
        assert_eq!(runtime.per_file_settings[3].tex.width, 2048);
        assert_eq!(runtime.per_file_settings[3].tex.height, 2048);
        assert_eq!(runtime.per_file_settings[7].pattern, "*");
    }

    #[test]
    fn quick_task_operations_are_scoped_and_preserve_sources_by_default() {
        let prepare =
            quick_task_operations(Game::Sse, QuickTask::PrepareSkyrimAssets, false, false)
                .expect("build prepare task");
        assert_eq!(prepare.archive, ArchiveJobOperation::None);
        assert!(prepare.assets.contains(&AssetOperation::Meshes));
        assert!(prepare.assets.contains(&AssetOperation::Textures));

        let extract = quick_task_operations(Game::Sse, QuickTask::ExtractBsa, false, false)
            .expect("build extract task");
        assert_eq!(extract.archive, ArchiveJobOperation::Extract);
        assert!(extract.assets.is_empty());
        assert!(!extract.remove_packed_files);

        let create = quick_task_operations(Game::Sse, QuickTask::CreateBsa, false, false)
            .expect("build create task");
        assert_eq!(create.archive, ArchiveJobOperation::Create);
        assert!(create.assets.is_empty());
        assert!(create.pack);
        assert!(!create.remove_packed_files);
        assert!(create.make_dummy_plugins);

        let destructive_create =
            quick_task_operations(Game::Sse, QuickTask::CreateBsa, true, false)
                .expect("build opted-in create task");
        assert!(destructive_create.remove_packed_files);
    }

    #[test]
    fn settings_reader_preserves_gui_preferences_and_falls_back_on_invalid_files() {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "cao-rust-settings-{}-{}.json",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut legacy: Value = serde_json::to_value(default_settings()).unwrap();
        legacy.as_object_mut().unwrap().remove("run_context");
        legacy["profiles_"][0][1]["input_path"] = json!("legacy-mod-folder");
        legacy["profiles_"][0][1]["optimization_mode"] = json!("SeveralMods");
        legacy["profiles_"][0][1]["dry_run"] = json!(true);
        legacy["gui"] = json!({
            "gui_theme": "Dark",
            "remember_gui_mode": false,
            "gui_mode": "QuickOptimize",
            "first_run": true,
            "selected_pattern": "*"
        });
        fs::write(&path, serde_json::to_vec(&legacy).unwrap()).unwrap();
        let loaded = settings_from_file(&path);
        assert_eq!(loaded.profiles_[1].0, "SSE");
        assert_eq!(loaded.current_profile_index_, 0);
        assert_eq!(loaded.gui.gui_mode, GuiMode::QuickOptimize);
        assert!(!loaded.gui.remember_gui_mode);
        assert_eq!(loaded.gui.gui_theme, GuiTheme::Dark);
        assert_eq!(loaded.workspace(), Workspace::QuickTasks);
        assert_eq!(loaded.quick_target_game(), Game::Sse);
        assert_eq!(loaded.run_context().input_path, "legacy-mod-folder");
        assert_eq!(
            loaded.run_context().optimization_mode,
            OptimizationMode::SeveralMods
        );
        assert!(loaded.run_context().dry_run);

        let mut updated = loaded;
        updated.run_context = Some(RunContext {
            input_path: "shared-mod-folder".to_owned(),
            optimization_mode: OptimizationMode::SingleMod,
            dry_run: false,
        });
        updated.gui.workspace = Some(Workspace::Customize);
        updated.gui.quick_target_game = Some(Game::Sle);
        updated.current_profile_index_ = 1;
        write_settings_file(&path, &updated).unwrap();
        let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved["run_context"]["input_path"], "shared-mod-folder");
        assert_eq!(saved["gui"]["workspace"], "Customize");
        assert_eq!(saved["gui"]["gui_mode"], "Advanced");
        assert_eq!(saved["gui"]["quick_target_game"], "sle");
        assert_eq!(saved["profiles_"][1][1]["input_path"], "shared-mod-folder");
        assert_eq!(saved["profiles_"][1][1]["optimization_mode"], "SingleMod");
        assert!(!saved["profiles_"][1][1]["dry_run"].as_bool().unwrap());
        assert_eq!(saved["profiles_"][0][1]["input_path"], "legacy-mod-folder");

        fs::write(&path, b"{").unwrap();
        let fallback = settings_from_file(&path);
        assert_eq!(fallback.profiles_[0].0, "FNV");
        assert_eq!(fallback.gui.gui_mode, GuiMode::QuickOptimize);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn json_profile_loader_reads_and_validates_profiles() {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "cao-rust-cli-profile-{}-{}.json",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut profile = Profile::for_game(Game::Sse);
        profile.dry_run = true;
        fs::write(&path, serde_json::to_vec(&profile).unwrap()).unwrap();
        let loaded = load_profile_file(&path).unwrap();
        assert!(loaded.dry_run);
        assert!(runtime_profile_from_file(&path).unwrap().1.dry_run);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn invalid_profile_patterns_are_rejected() {
        let mut profile = Profile::for_game(Game::Sse);
        profile.base_per_file_settings.pattern.pattern = "[".to_owned();
        profile.base_per_file_settings.pattern.pattern_type = 1;
        assert!(profile.validate().is_err());
    }

    #[test]
    fn profile_rule_editor_preserves_order_and_rejects_invalid_patterns() {
        let mut profile = Profile::for_game(Game::Sse);
        let broad = FileRule {
            pattern: "*.dds".to_owned(),
            kind: FilePatternKind::Glob,
            ..FileRule::default()
        };
        let narrow = FileRule {
            pattern: "textures/interface/*.dds".to_owned(),
            kind: FilePatternKind::Glob,
            ..FileRule::default()
        };
        add_rule_to_profile(&mut profile, broad.clone()).unwrap();
        add_rule_to_profile(&mut profile, narrow.clone()).unwrap();
        assert_eq!(
            profile.per_file_settings[0].pattern.pattern,
            "textures/interface/*.dds"
        );
        assert_eq!(profile.per_file_settings[1].pattern.pattern, "*.dds");

        move_rule_in_profile(&mut profile, &broad, RuleMove::Up).unwrap();
        assert_eq!(profile.per_file_settings[0].pattern.pattern, "*.dds");
        assert_eq!(
            profile.per_file_settings[1].pattern.pattern,
            "textures/interface/*.dds"
        );

        let invalid = FileRule {
            pattern: "[".to_owned(),
            kind: FilePatternKind::RegularExpression,
            ..FileRule::default()
        };
        assert!(add_rule_to_profile(&mut profile, invalid).is_err());
        assert_eq!(profile.per_file_settings.len(), 2);

        delete_rule_from_profile(&mut profile, &narrow).unwrap();
        assert_eq!(profile.per_file_settings.len(), 1);
        assert_eq!(profile.per_file_settings[0].pattern.pattern, "*.dds");
    }

    #[test]
    fn named_folder_extension_rules_round_trip_and_match_path_components() {
        let mut profile = Profile::for_game(Game::Sse);
        let rule = make_file_rule(
            FilePatternKind::FolderAndExtension,
            "",
            "Interface textures",
            "textures\\interface",
            "dds",
        )
        .unwrap();
        assert_eq!(rule.folder, "textures/interface");
        assert_eq!(rule.extension, ".dds");
        add_rule_to_profile(&mut profile, rule.clone()).unwrap();

        let stored = &profile.per_file_settings[0].pattern;
        assert_eq!(stored.pattern_type, 2);
        assert_eq!(stored.name, "Interface textures");
        assert_eq!(stored.folder.as_deref(), Some("textures/interface"));
        assert_eq!(stored.extension.as_deref(), Some(".dds"));
        let serialized = serde_json::to_value(stored).unwrap();
        assert_eq!(serialized["type"], "simple");
        assert_eq!(serialized["name"], "Interface textures");
        let deserialized: Pattern = serde_json::from_value(serialized).unwrap();
        assert_eq!(deserialized.pattern, stored.pattern);

        let runtime = profile.into_runtime().unwrap();
        assert_eq!(runtime.per_file_settings[0].pattern_type, 2);
        assert!(
            crate::manager::explain_rule_for_path(&runtime, "meshes/interface/menu.dds", Some(0))
                .unwrap()
                .contains("does not match")
        );
        assert!(
            crate::manager::explain_rule_for_path(&runtime, "textures/interface/menu.dds", Some(0))
                .unwrap()
                .contains("first matching rule")
        );
        assert!(
            crate::manager::explain_rule_for_path(
                &runtime,
                "mods/Example/textures/interface/sub/MENU.DDS",
                Some(0)
            )
            .unwrap()
            .contains("first matching rule")
        );
        assert!(
            crate::manager::explain_rule_for_path(
                &runtime,
                "textures/interface_backup/menu.dds",
                Some(0)
            )
            .unwrap()
            .contains("does not match")
        );
    }

    #[test]
    fn pattern_reader_accepts_legacy_numeric_and_current_string_types() {
        let legacy: Pattern = serde_json::from_value(json!({"pattern": "*.dds", "type": 0}))
            .expect("read legacy numeric glob type");
        let current: Pattern = serde_json::from_value(json!({
            "pattern": "textures/.*\\.dds",
            "type": "regex"
        }))
        .expect("read string regex type");
        assert_eq!(legacy.pattern_type, 0);
        assert_eq!(current.pattern_type, 1);
    }

    #[test]
    fn new_file_rules_copy_options_from_the_selected_source() {
        let mut profile = Profile::for_game(Game::Sse);
        let source = make_file_rule(
            FilePatternKind::Glob,
            "textures/source/*.dds",
            "Source",
            "",
            "",
        )
        .unwrap();
        add_rule_to_profile(&mut profile, source.clone()).unwrap();
        profile.per_file_settings[0].pack = false;
        profile.per_file_settings[0].tex_optimize = 0;
        profile.per_file_settings[0].tex.compress = true;

        let new_rule = make_file_rule(
            FilePatternKind::FolderAndExtension,
            "",
            "Copied",
            "textures/copied",
            ".dds",
        )
        .unwrap();
        add_rule_to_profile_with_source(&mut profile, new_rule.clone(), Some(&source)).unwrap();

        let copied = &profile.per_file_settings[0];
        assert_eq!(copied.pattern.pattern, new_rule.pattern);
        assert_eq!(copied.pattern.name, "Copied");
        assert!(!copied.pack);
        assert_eq!(copied.tex_optimize, 0);
        assert!(copied.tex.compress);
    }

    #[test]
    fn profile_rule_editor_can_rename_rules_without_losing_settings() {
        let mut profile = Profile::for_game(Game::Sse);
        let original = FileRule {
            pattern: "textures/interface/*.dds".to_owned(),
            kind: FilePatternKind::Glob,
            ..FileRule::default()
        };
        let renamed = FileRule {
            pattern: "textures/ui/*.dds".to_owned(),
            kind: FilePatternKind::Glob,
            ..FileRule::default()
        };
        add_rule_to_profile(&mut profile, original.clone()).unwrap();
        let settings = profile
            .per_file_settings
            .iter_mut()
            .find(|settings| settings.pattern.pattern == original.pattern)
            .unwrap();
        settings.tex_optimize = 0;
        settings.tex.resize = ResizeVariant {
            index: 2,
            value: json!({ "w": 1024, "h": 512 }),
        };

        update_rule_in_profile(&mut profile, &original, renamed.clone()).unwrap();
        let settings = profile
            .per_file_settings
            .iter()
            .find(|settings| settings.pattern.pattern == renamed.pattern)
            .unwrap();
        assert_eq!(settings.tex_optimize, 0);
        assert_eq!(settings.tex.resize.index, 2);

        let duplicate = FileRule {
            pattern: "*.dds".to_owned(),
            kind: FilePatternKind::Glob,
            ..FileRule::default()
        };
        add_rule_to_profile(&mut profile, duplicate.clone()).unwrap();
        assert!(update_rule_in_profile(&mut profile, &renamed, duplicate.clone()).is_err());
        assert_eq!(profile.per_file_settings.len(), 2);
        assert_eq!(
            profile.per_file_settings[0].pattern.pattern,
            duplicate.pattern
        );
        assert_eq!(
            profile.per_file_settings[1].pattern.pattern,
            renamed.pattern
        );
    }

    #[test]
    fn texture_resize_ui_values_round_trip_through_profile_data() {
        let options = TextureResizeOptions {
            mode: 1,
            ratio: 4,
            min_width: 512,
            min_height: 256,
            ..TextureResizeOptions::default()
        };
        let variant = resize_variant(options).unwrap();
        assert_eq!(resize_options(&variant).unwrap(), options);
    }

    #[test]
    fn job_operation_overlay_uses_typed_choices_and_preserves_rule_exceptions() {
        let mut profile = Profile::for_game(Game::Fnv);
        let interface_rule = profile
            .per_file_settings
            .iter()
            .find(|rule| rule.pattern.pattern == r"textures/interface/.*\.dds")
            .expect("FNV has a special interface texture rule");
        assert_eq!(interface_rule.tex_optimize, 0);

        let operations = JobOperations {
            assets: [AssetOperation::Textures].into_iter().collect(),
            archive: ArchiveJobOperation::Create,
            bsa_max_size_mb: 1536,
            dry_run: false,
            pack: false,
            remove_packed_files: false,
            compress_textures: true,
            generate_mipmaps: false,
            rename_texture_references: false,
            optimize_mesh_data: true,
            compress_archives: false,
            make_dummy_plugins: false,
            make_overrides: true,
            texture_resize: TextureResizeOptions::default(),
        };
        apply_profile_operations(&mut profile, Game::Fo4, &operations).unwrap();

        assert_eq!(profile.target_game, Game::Fo4);
        assert_eq!(profile.bsa_operation, Some(BsaOperation::Create));
        assert!(!profile.bsa_remove_files);
        assert!(!profile.bsa_allow_compression);
        assert!(!profile.bsa_make_dummy_plugins);
        assert!(profile.bsa_make_overrides);
        assert_eq!(profile.bsa_max_size_mb, 1536);
        assert_eq!(profile.base_per_file_settings.tex_optimize, 2);
        assert!(profile.base_per_file_settings.tex.compress);
        assert!(!profile.base_per_file_settings.tex.mipmaps);
        assert!(profile.base_per_file_settings.nif.optimize);
        assert!(
            !profile
                .base_per_file_settings
                .nif
                .rename_referenced_textures
        );
        let interface_rule = profile
            .per_file_settings
            .iter()
            .find(|rule| rule.pattern.pattern == r"textures/interface/.*\.dds")
            .unwrap();
        assert_eq!(interface_rule.tex_optimize, 0);
        assert_eq!(interface_rule.tex.game, Game::Fo4);
        assert_eq!(interface_rule.nif.target_game, Game::Fo4);
        assert_eq!(interface_rule.hkx_target, Game::Fo4);
        assert!(
            profile
                .per_file_settings
                .iter()
                .all(|rule| rule.hkx_optimize == 2)
        );
        let meshes_rule = profile
            .per_file_settings
            .iter()
            .find(|rule| rule.pattern.pattern == "*.nif")
            .unwrap();
        let dds_rule = profile
            .per_file_settings
            .iter()
            .find(|rule| rule.pattern.pattern == "*.dds")
            .unwrap();
        assert_eq!(meshes_rule.nif_optimize, 0);
        assert_eq!(dds_rule.nif_optimize, 2);
    }

    #[test]
    fn default_asset_operations_do_not_override_enabled_file_rules() {
        let mut profile = Profile::for_game(Game::Sse);
        let rule = FileRule {
            pattern: "textures/interface/*.dds".to_owned(),
            kind: FilePatternKind::Glob,
            ..FileRule::default()
        };
        add_rule_to_profile(&mut profile, rule.clone()).unwrap();
        profile.base_per_file_settings.tex_optimize = 0;
        profile
            .per_file_settings
            .iter_mut()
            .find(|settings| settings.pattern.pattern == rule.pattern)
            .unwrap()
            .tex_optimize = 2;

        let operations = operations_from_profile(&profile).unwrap();
        assert!(!operations.assets.contains(&AssetOperation::Textures));
        apply_profile_operations(&mut profile, Game::Sse, &operations).unwrap();

        assert_eq!(profile.base_per_file_settings.tex_optimize, 0);
        assert_eq!(
            profile
                .per_file_settings
                .iter()
                .find(|settings| settings.pattern.pattern == rule.pattern)
                .unwrap()
                .tex_optimize,
            2
        );
    }

    #[test]
    fn application_directories_append_the_app_name_and_have_absolute_fallbacks() {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let base = std::env::temp_dir().join(format!(
            "cao-rust-settings-dir-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let directory = application_directory(Some(base.clone()), "config");
        assert_eq!(directory, base.join(APP_NAME));
        assert!(directory.is_dir());
        assert!(application_directory(None, "config").is_absolute());
        fs::remove_dir_all(base).unwrap();
    }
}
