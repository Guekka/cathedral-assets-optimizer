use std::{
    env, fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{RuntimeMeshSettings, RuntimePerFileSettings, RuntimeProfile, RuntimeTextureSettings};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Game {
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
    fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Tes3),
            1 => Some(Self::Tes4),
            2 => Some(Self::Fnv),
            3 => Some(Self::Sle),
            4 => Some(Self::Sse),
            5 => Some(Self::Fo4),
            6 => Some(Self::Starfield),
            7 => Some(Self::Custom),
            _ => None,
        }
    }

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

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
enum OptimizationMode {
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

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum BsaOperation {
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
    #[serde(rename = "type")]
    pattern_type: u8,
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

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
enum GuiMode {
    #[serde(rename = "QuickOptimize")]
    QuickOptimize,
    #[serde(rename = "Medium")]
    Medium,
    #[serde(rename = "Advanced")]
    Advanced,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
enum GuiTheme {
    #[serde(rename = "Dark")]
    Dark,
    #[serde(rename = "Light")]
    Light,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct GuiSettings {
    gui_theme: GuiTheme,
    remember_gui_mode: bool,
    gui_mode: GuiMode,
    first_run: bool,
    selected_pattern: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Settings {
    gui: GuiSettings,
    profiles_: Vec<(String, Profile)>,
    current_profile_index_: usize,
}

#[derive(Deserialize)]
struct SettingsStoreCommand {
    #[serde(default)]
    name: String,
    #[serde(default)]
    new_name: String,
    #[serde(default)]
    profile: Option<Profile>,
    #[serde(default)]
    per_file_settings: Option<PerFileSettings>,
    #[serde(default)]
    source_index: Option<usize>,
    #[serde(default)]
    destination_index: Option<usize>,
    #[serde(default)]
    gui: Option<GuiSettings>,
}

impl Settings {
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

    fn create_profile(&mut self, name: String, profile: Profile) -> bool {
        if self.profiles_.iter().any(|(existing, _)| existing == &name) {
            return false;
        }
        self.profiles_.push((name, profile));
        true
    }

    fn remove_profile(&mut self, name: &str) -> bool {
        if self.profiles_.len() <= 1 {
            return false;
        }
        let Some(index) = self
            .profiles_
            .iter()
            .position(|(existing, _)| existing == name)
        else {
            return false;
        };

        if self.profiles_[self.current_profile_index_].0 == name {
            self.current_profile_index_ = 0;
        }
        self.profiles_.remove(index);
        if self.current_profile_index_ >= self.profiles_.len() {
            self.current_profile_index_ = self.profiles_.len() - 1;
        }
        true
    }

    fn select_profile(&mut self, name: &str) -> bool {
        let Some(index) = self
            .profiles_
            .iter()
            .position(|(existing, _)| existing == name)
        else {
            return false;
        };
        self.current_profile_index_ = index;
        true
    }

    fn get_profile(&self, name: &str) -> Option<Profile> {
        self.profiles_
            .iter()
            .find(|(existing, _)| existing == name)
            .map(|(_, profile)| profile.clone())
    }

    fn list_profiles(&self) -> Vec<String> {
        self.profiles_
            .iter()
            .map(|(name, _)| name.clone())
            .collect()
    }
}

/// Rust-owned authoritative settings state used by the Qt projection adapter.
pub(super) struct SettingsStore {
    settings: Settings,
}

impl SettingsStore {
    fn new(settings: Settings) -> Result<Self, String> {
        settings.validate()?;
        settings.validate_profiles()?;
        Ok(Self { settings })
    }

    fn create_profile(&mut self, name: String, profile: Profile) -> bool {
        self.settings.create_profile(name, profile)
    }

    fn remove_profile(&mut self, name: &str) -> bool {
        self.settings.remove_profile(name)
    }

    fn select_profile(&mut self, name: &str) -> bool {
        self.settings.select_profile(name)
    }

    fn get_profile(&self, name: &str) -> Option<Profile> {
        self.settings.get_profile(name)
    }

    fn list_profiles(&self) -> Vec<String> {
        self.settings.list_profiles()
    }

    fn replace_current_profile(&mut self, profile: Profile) -> Result<(), String> {
        profile.validate()?;
        self.settings.profiles_[self.settings.current_profile_index_].1 = profile;
        Ok(())
    }

    fn prepend_current_per_file(&mut self, settings: PerFileSettings) -> Result<bool, String> {
        crate::manager::validate_profile_rules(vec![settings.clone().into_runtime()?])?;
        let profile = &mut self.settings.profiles_[self.settings.current_profile_index_].1;
        if profile
            .per_file_settings
            .iter()
            .any(|existing| existing.pattern.pattern == settings.pattern.pattern)
            || profile.base_per_file_settings.pattern.pattern == settings.pattern.pattern
        {
            return Err(format!(
                "file pattern already exists: {}",
                settings.pattern.pattern
            ));
        }
        profile.per_file_settings.insert(0, settings);
        Ok(true)
    }

    fn remove_current_per_file(&mut self, pattern: &str) -> bool {
        let per_file = &mut self.settings.profiles_[self.settings.current_profile_index_]
            .1
            .per_file_settings;
        let Some(index) = per_file
            .iter()
            .position(|settings| settings.pattern.pattern == pattern)
        else {
            return false;
        };
        per_file.remove(index);
        true
    }

    fn replace_current_per_file(
        &mut self,
        pattern: &str,
        settings: PerFileSettings,
    ) -> Result<bool, String> {
        if settings.pattern.pattern != pattern {
            return Err("per-file settings update cannot change its pattern key".to_owned());
        }
        crate::manager::validate_profile_rules(vec![settings.clone().into_runtime()?])?;
        let profile = &mut self.settings.profiles_[self.settings.current_profile_index_].1;
        if let Some(existing) = profile
            .per_file_settings
            .iter_mut()
            .find(|existing| existing.pattern.pattern == pattern)
        {
            *existing = settings;
            return Ok(true);
        }
        if profile.base_per_file_settings.pattern.pattern == pattern {
            profile.base_per_file_settings = settings;
            return Ok(true);
        }
        Ok(false)
    }

    fn rename_current_per_file(
        &mut self,
        old_name: &str,
        new_name: String,
    ) -> Result<bool, String> {
        if new_name.is_empty() {
            return Err("file pattern cannot be empty".to_owned());
        }
        let profile = &mut self.settings.profiles_[self.settings.current_profile_index_].1;
        if profile.per_file_settings.iter().any(|settings| {
            settings.pattern.pattern == new_name && settings.pattern.pattern != old_name
        }) || (profile.base_per_file_settings.pattern.pattern == new_name
            && profile.base_per_file_settings.pattern.pattern != old_name)
        {
            return Err(format!("file pattern already exists: {new_name}"));
        }

        let Some(settings) = profile
            .per_file_settings
            .iter_mut()
            .find(|settings| settings.pattern.pattern == old_name)
        else {
            return Ok(false);
        };
        let mut candidate = settings.clone();
        candidate.pattern.pattern = new_name;
        crate::manager::validate_profile_rules(vec![candidate.clone().into_runtime()?])?;
        *settings = candidate;
        Ok(true)
    }

    fn update_gui(&mut self, gui: GuiSettings) {
        self.settings.gui = gui;
    }

    fn move_current_per_file(&mut self, source: usize, destination: usize) -> bool {
        let per_file = &mut self.settings.profiles_[self.settings.current_profile_index_]
            .1
            .per_file_settings;
        if source == destination || source >= per_file.len() || destination > per_file.len() {
            return false;
        }
        let target = if source < destination {
            destination - 1
        } else {
            destination
        };
        let settings = per_file.remove(source);
        per_file.insert(target, settings);
        true
    }
}

fn settings_projection_value(settings: &Settings) -> Result<Value, String> {
    let mut value = serde_json::to_value(settings)
        .map_err(|error| format!("failed to serialize settings projection: {error}"))?;
    let profiles = value
        .get_mut("profiles_")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| "settings projection has no profile list".to_owned())?;
    for (index, (_, profile)) in settings.profiles_.iter().enumerate() {
        let profile_value = profiles
            .get_mut(index)
            .and_then(Value::as_array_mut)
            .and_then(|pair| pair.get_mut(1))
            .ok_or_else(|| "settings projection profile pair is malformed".to_owned())?;
        profile_value["bsa_remove_files"] = Value::Bool(profile.bsa_remove_files);
    }
    Ok(value)
}

fn profile_projection_value(profile: &Profile) -> Result<Value, String> {
    let mut value = serde_json::to_value(profile)
        .map_err(|error| format!("failed to serialize profile projection: {error}"))?;
    value["bsa_remove_files"] = Value::Bool(profile.bsa_remove_files);
    Ok(value)
}

pub(super) fn settings_store_from_json(input: &[u8]) -> Result<SettingsStore, String> {
    let settings = serde_json::from_slice::<Settings>(input)
        .map_err(|error| format!("invalid CAO settings snapshot: {error}"))?;
    SettingsStore::new(settings)
}

pub(super) fn settings_store_default() -> Result<SettingsStore, String> {
    SettingsStore::new(default_settings())
}

pub(super) fn settings_store_from_file() -> Result<SettingsStore, String> {
    SettingsStore::new(settings_from_file(&settings_path()))
}

pub(super) fn runtime_profile_for_name(name: &str) -> Result<(PathBuf, RuntimeProfile), String> {
    let mut store = settings_store_from_file()?;
    runtime_profile_for_name_in_store(&mut store, name)
}

fn runtime_profile_for_name_in_store(
    store: &mut SettingsStore,
    name: &str,
) -> Result<(PathBuf, RuntimeProfile), String> {
    if !store.select_profile(name) {
        return Err(format!("Profile not found: {name}"));
    }
    let profile = &store.settings.profiles_[store.settings.current_profile_index_].1;
    Ok((
        PathBuf::from(&profile.input_path),
        profile.clone().into_runtime()?,
    ))
}

pub(super) fn runtime_profile_from_file(path: &Path) -> Result<(PathBuf, RuntimeProfile), String> {
    let profile = load_profile_file(path)?;
    Ok((PathBuf::from(&profile.input_path), profile.into_runtime()?))
}

pub(super) fn settings_store_snapshot(store: &SettingsStore) -> Result<String, String> {
    serde_json::to_string(&settings_projection_value(&store.settings)?)
        .map_err(|error| format!("failed to serialize settings snapshot: {error}"))
}

pub(super) fn settings_store_current_profile(store: &SettingsStore) -> Result<String, String> {
    let profile = &store.settings.profiles_[store.settings.current_profile_index_].1;
    serde_json::to_string(&profile_projection_value(profile)?)
        .map_err(|error| format!("failed to serialize current profile: {error}"))
}

pub(super) fn settings_store_save(store: &SettingsStore) -> Result<String, String> {
    settings_store_save_to_path(store, &settings_path())?;
    Ok("true".to_owned())
}

fn settings_store_save_to_path(store: &SettingsStore, path: &Path) -> Result<(), String> {
    store.settings.validate_profiles()?;
    let serialized = serde_json::to_vec(&store.settings)
        .map_err(|error| format!("failed to encode settings snapshot: {error}"))?;
    save_settings_to_path(path, &serialized)
}

pub(super) fn settings_store_command(
    store: &mut SettingsStore,
    request: u8,
    input: &[u8],
) -> Result<String, String> {
    let command = serde_json::from_slice::<SettingsStoreCommand>(input)
        .map_err(|error| format!("invalid settings store command: {error}"))?;

    match request {
        7 => {
            let profile = command
                .profile
                .ok_or_else(|| "missing profile in replace-current-profile request".to_owned())?;
            store.replace_current_profile(profile)?;
            settings_store_snapshot(store)
        }
        8 => {
            let per_file = command
                .per_file_settings
                .ok_or_else(|| "missing per-file settings in replace request".to_owned())?;
            let changed = store.replace_current_per_file(&command.name, per_file)?;
            serde_json::to_string(&json!({"changed": changed, "snapshot": settings_projection_value(&store.settings)?}))
                .map_err(|error| error.to_string())
        }
        9 => {
            let profile = command
                .profile
                .ok_or_else(|| "missing profile in create-profile request".to_owned())?;
            profile.validate()?;
            let changed = store.create_profile(command.name, profile);
            settings_action_response(changed, &store.settings)
        }
        10 => {
            let changed = store.remove_profile(&command.name);
            settings_action_response(changed, &store.settings)
        }
        11 => {
            let changed = store.select_profile(&command.name);
            settings_action_response(changed, &store.settings)
        }
        12 => match store.get_profile(&command.name) {
            Some(profile) => serde_json::to_string(&profile_projection_value(&profile)?)
                .map_err(|error| error.to_string()),
            None => Ok("null".to_owned()),
        },
        13 => serde_json::to_string(&store.list_profiles()).map_err(|error| error.to_string()),
        14 => {
            let per_file = command
                .per_file_settings
                .ok_or_else(|| "missing per-file settings in prepend request".to_owned())?;
            let changed = store.prepend_current_per_file(per_file)?;
            settings_action_response(changed, &store.settings)
        }
        15 => {
            let changed = store.remove_current_per_file(&command.name);
            settings_action_response(changed, &store.settings)
        }
        16 => {
            let source = command
                .source_index
                .ok_or_else(|| "missing source index in move request".to_owned())?;
            let destination = command
                .destination_index
                .ok_or_else(|| "missing destination index in move request".to_owned())?;
            let changed = store.move_current_per_file(source, destination);
            settings_action_response(changed, &store.settings)
        }
        17 => {
            let changed = store.rename_current_per_file(&command.name, command.new_name)?;
            settings_action_response(changed, &store.settings)
        }
        18 => {
            let gui = command
                .gui
                .ok_or_else(|| "missing GUI settings in update request".to_owned())?;
            store.update_gui(gui);
            Ok("true".to_owned())
        }
        other => Err(format!("unknown settings store command: {other}")),
    }
}

#[derive(Deserialize)]
struct ProfileForModPath {
    profile: Profile,
    path: String,
}

#[derive(Deserialize)]
struct ProfileFileRequest {
    path: String,
}

fn default_true() -> bool {
    true
}

impl Pattern {
    fn wildcard(pattern: &str) -> Self {
        Self {
            pattern: pattern.to_owned(),
            pattern_type: 0,
        }
    }

    fn regex(pattern: &str) -> Self {
        Self {
            pattern: pattern.to_owned(),
            pattern_type: 1,
        }
    }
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
        if self.pattern.pattern_type > 1 {
            return Err(format!(
                "unknown file pattern type: {}",
                self.pattern.pattern_type
            ));
        }

        Ok(RuntimePerFileSettings {
            pack: self.pack,
            pattern: self.pattern.pattern,
            pattern_type: self.pattern.pattern_type,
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

impl Default for GuiSettings {
    fn default() -> Self {
        Self {
            gui_theme: GuiTheme::Dark,
            remember_gui_mode: false,
            gui_mode: GuiMode::QuickOptimize,
            first_run: true,
            selected_pattern: "*".to_owned(),
        }
    }
}

fn default_settings() -> Settings {
    Settings {
        gui: GuiSettings::default(),
        profiles_: vec![
            ("FNV".to_owned(), Profile::for_game(Game::Fnv)),
            ("SSE".to_owned(), Profile::for_game(Game::Sse)),
            ("SLE".to_owned(), Profile::for_game(Game::Sle)),
            ("FO4NG".to_owned(), Profile::for_game(Game::Fo4)),
            ("Starfield".to_owned(), Profile::for_game(Game::Starfield)),
        ],
        current_profile_index_: 0,
    }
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
    if uid != 0 {
        if let Some(home) = env_path("HOME") {
            return Some(home);
        }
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

pub(super) fn state_directory() -> PathBuf {
    application_directory(state_home(), "state")
}

fn settings_path() -> PathBuf {
    config_directory().join("settings.json")
}

fn settings_from_file(path: &Path) -> Settings {
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Settings>(&bytes).ok())
        .and_then(|settings| SettingsStore::new(settings).ok())
        .filter(|store| store.settings.validate_profiles().is_ok())
        .map_or_else(default_settings, |store| store.settings)
}

fn save_settings_to_path(path: &Path, input: &[u8]) -> Result<(), String> {
    let settings = serde_json::from_slice::<Settings>(input)
        .map_err(|error| format!("invalid CAO settings: {error}"))?;
    let store = SettingsStore::new(settings)?;
    store.settings.validate_profiles()?;

    let mut output = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    let mut serializer = serde_json::Serializer::with_formatter(&mut output, formatter);
    store
        .settings
        .serialize(&mut serializer)
        .map_err(|error| format!("failed to serialize CAO settings: {error}"))?;
    fs::write(path, output).map_err(|error| format!("failed to write CAO settings: {error}"))
}

fn settings_action_response(changed: bool, settings: &Settings) -> Result<String, String> {
    let mut response = json!({"changed": changed});
    response["settings"] = settings_projection_value(settings)?;
    serde_json::to_string(&response).map_err(|error| error.to_string())
}

/// Dispatches one-shot profile defaults/normalization, path lookup, and profile
/// file loading. Mutable settings state and commands use the opaque store handle.
pub(super) fn profile_json(request: u8, game_code: u8, input: &[u8]) -> Result<String, String> {
    match request {
        0 => {
            let game = Game::from_code(game_code)
                .ok_or_else(|| format!("unknown target game for profile defaults: {game_code}"))?;
            serde_json::to_string(&Profile::for_game(game))
                .map_err(|error| format!("failed to serialize Rust profile defaults: {error}"))
        }
        1 => serde_json::to_string(&default_settings())
            .map_err(|error| format!("failed to serialize Rust settings defaults: {error}")),
        2 => return normalize_profile_json(input),
        3 => return normalize_settings_json(input),
        4 => {
            let request = serde_json::from_slice::<ProfileForModPath>(input)
                .map_err(|error| format!("invalid per-mod profile request: {error}"))?;
            if request.path.is_empty() {
                return Err("Mod paths cannot be empty".to_owned());
            }
            let mut profile = request.profile;
            profile.input_path = request.path;
            profile.optimization_mode = OptimizationMode::SingleMod;
            profile.validate()?;
            serde_json::to_string(&profile_projection_value(&profile)?)
                .map_err(|error| format!("failed to encode per-mod profile: {error}"))
        }
        7 => serde_json::to_string(config_directory().to_string_lossy().as_ref())
            .map_err(|error| format!("failed to serialize config path: {error}")),
        8 => serde_json::to_string(state_directory().to_string_lossy().as_ref())
            .map_err(|error| format!("failed to serialize state path: {error}")),
        14 => {
            let request = serde_json::from_slice::<ProfileFileRequest>(input)
                .map_err(|error| format!("invalid profile file request: {error}"))?;
            let profile = load_profile_file(Path::new(&request.path))?;
            serde_json::to_string(&profile)
                .map_err(|error| format!("failed to encode profile: {error}"))
        }
        other => return Err(format!("unknown profile defaults request: {other}")),
    }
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
fn defaults_json(request: u8, game_code: u8) -> Result<String, String> {
    profile_json(request, game_code, &[])
}

fn normalize_profile_json(input: &[u8]) -> Result<String, String> {
    let profile = serde_json::from_slice::<Profile>(input)
        .map_err(|error| format!("invalid CAO profile: {error}"))?;
    profile.validate()?;
    serde_json::to_string(&profile)
        .map_err(|error| format!("failed to normalize CAO profile: {error}"))
}

fn normalize_settings_json(input: &[u8]) -> Result<String, String> {
    let settings = serde_json::from_slice::<Settings>(input)
        .map_err(|error| format!("invalid CAO settings: {error}"))?;
    settings.validate()?;
    settings.validate_profiles()?;
    serde_json::to_string(&settings)
        .map_err(|error| format!("failed to normalize CAO settings: {error}"))
}

/// Parses the persisted C++ profile shape, then converts it to the manager's Rust runtime model.
pub(super) fn runtime_profile_from_json(input: &[u8]) -> Result<RuntimeProfile, String> {
    let profile = serde_json::from_slice::<Profile>(input)
        .map_err(|error| format!("invalid CAO profile: {error}"))?;
    profile.validate()?;
    profile.into_runtime()
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        sync::atomic::{AtomicUsize, Ordering},
    };

    use serde_json::{Value, json};

    use super::{
        APP_NAME, Game, OptimizationMode, Pattern, PerFileSettings, Profile, RuntimeProfile,
        Settings, SettingsStore, application_directory, default_settings, defaults_json,
        profile_json, runtime_profile_for_name_in_store, runtime_profile_from_file,
        runtime_profile_from_json, save_settings_to_path, settings_from_file,
        settings_store_command, settings_store_current_profile, settings_store_save_to_path,
    };

    #[test]
    fn default_settings_keep_profile_names_order_and_gui_defaults() {
        let value: Value = serde_json::from_str(&defaults_json(1, 0).unwrap()).unwrap();
        assert_eq!(
            value["profiles_"]
                .as_array()
                .unwrap()
                .iter()
                .map(|pair| pair[0].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["FNV", "SSE", "SLE", "FO4NG", "Starfield"]
        );
        assert_eq!(value["current_profile_index_"], 0);
        assert_eq!(value["gui"]["gui_theme"], "Dark");
        assert_eq!(value["gui"]["gui_mode"], "QuickOptimize");
        assert_eq!(value["gui"]["selected_pattern"], "*");
    }

    #[test]
    fn fnv_profile_defaults_preserve_all_special_rules_in_order() {
        let value: Value =
            serde_json::from_str(&defaults_json(0, Game::Fnv.code()).unwrap()).unwrap();
        assert_eq!(value["bsa_allow_compression"], false);
        assert_eq!(value["bsa_make_overrides"], true);
        assert_eq!(value["base_per_file_settings_"]["pack"], false);
        let rules = value["per_file_settings_"].as_array().unwrap();
        assert_eq!(rules.len(), 7);
        assert_eq!(
            rules[0]["pattern"]["pattern"],
            "textures/landscape/lod/*.dds"
        );
        assert_eq!(rules[1]["pattern"]["type"], 1);
        assert_eq!(rules[3]["tex"]["resize"]["index"], 2);
        assert_eq!(
            rules[3]["tex"]["resize"]["value"],
            json!({"w": 2048, "h": 2048})
        );
        assert_eq!(rules[5]["nif_optimize"], 0);
    }

    #[test]
    fn other_game_profiles_use_game_specific_default_texture_compression() {
        for (code, game, compress) in [
            (0, Game::Tes3, false),
            (3, Game::Sle, false),
            (4, Game::Sse, true),
            (5, Game::Fo4, true),
            (6, Game::Starfield, true),
        ] {
            let profile: Profile = serde_json::from_str(&defaults_json(0, code).unwrap()).unwrap();
            assert_eq!(profile.base_per_file_settings.tex.compress, compress);
            assert_eq!(profile.target_game, game);
            let runtime: RuntimeProfile = profile.into_runtime().unwrap();
            assert_eq!(runtime.per_file_settings.len(), 1);
        }
    }

    #[test]
    fn persisted_profile_parsing_keeps_runtime_remove_files_default() {
        let profile: Profile = serde_json::from_str(&defaults_json(0, 4).unwrap()).unwrap();
        let runtime = profile.into_runtime().unwrap();
        assert!(runtime.bsa_remove_files);
    }

    #[test]
    fn persisted_profile_parsing_preserves_runtime_rules_and_transient_remove_setting() {
        let mut value: Value =
            serde_json::from_str(&defaults_json(0, Game::Fnv.code()).unwrap()).unwrap();
        value["bsa_remove_files"] = Value::Bool(false);
        let runtime = runtime_profile_from_json(value.to_string().as_bytes()).unwrap();

        assert!(!runtime.bsa_remove_files);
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
    fn rust_deserializes_and_normalizes_persisted_profiles_and_settings() {
        let profile_document = defaults_json(0, 4).unwrap();
        let normalized_profile = profile_json(2, 0, profile_document.as_bytes()).unwrap();
        let settings_document = defaults_json(1, 0).unwrap();
        let normalized_settings = profile_json(3, 0, settings_document.as_bytes()).unwrap();

        assert_eq!(
            serde_json::from_str::<Value>(&normalized_profile).unwrap(),
            serde_json::from_str::<Value>(&profile_document).unwrap()
        );
        assert_eq!(
            serde_json::from_str::<Value>(&normalized_settings).unwrap(),
            serde_json::from_str::<Value>(&settings_document).unwrap()
        );
        assert!(profile_json(2, 0, b"{").is_err());
        assert!(profile_json(3, 0, b"{").is_err());
    }

    #[test]
    fn rust_rejects_invalid_regex_patterns_during_settings_normalization() {
        let mut profile: Value = serde_json::from_str(&defaults_json(0, 4).unwrap()).unwrap();
        profile["base_per_file_settings_"]["pattern"]["pattern"] = json!("[");
        profile["base_per_file_settings_"]["pattern"]["type"] = json!(1);
        assert!(profile_json(2, 0, profile.to_string().as_bytes()).is_err());
    }

    #[test]
    fn rust_per_mod_profile_request_copies_source_and_selects_single_mod_mode() {
        let mut source = Profile::for_game(Game::Sse);
        source.bsa_remove_files = false;
        let mut source_json = serde_json::to_value(&source).unwrap();
        source_json["bsa_remove_files"] = Value::Bool(false);
        let mut request = json!({
            "profile": source_json,
            "path": "mod-folder"
        });
        let output = profile_json(4, 0, request.to_string().as_bytes()).unwrap();
        let profile: Profile = serde_json::from_str(&output).unwrap();
        assert_eq!(profile.input_path, "mod-folder");
        assert_eq!(profile.optimization_mode, OptimizationMode::SingleMod);
        assert_eq!(profile.target_game, Game::Sse);
        assert!(!profile.bsa_remove_files);
        assert!(
            request["profile"]["input_path"]
                .as_str()
                .unwrap()
                .is_empty()
        );

        request["path"] = json!("");
        assert!(profile_json(4, 0, request.to_string().as_bytes()).is_err());
    }

    #[test]
    fn default_profile_request_rejects_unknown_game_or_request() {
        assert!(defaults_json(0, 99).is_err());
        assert!(defaults_json(99, 0).is_err());
        assert_eq!(default_settings().current_profile_index_, 0);
    }

    #[test]
    fn settings_collection_operations_are_owned_by_rust() {
        let mut settings = default_settings();
        assert!(!settings.create_profile("SSE".to_owned(), Profile::for_game(Game::Sse)));
        assert!(settings.create_profile("Custom".to_owned(), Profile::for_game(Game::Fo4)));
        assert_eq!(settings.list_profiles().last().unwrap(), "Custom");
        assert!(settings.select_profile("Custom"));
        assert_eq!(settings.current_profile_index_, 5);
        assert_eq!(
            settings.get_profile("Custom").unwrap().target_game,
            Game::Fo4
        );
        assert!(settings.remove_profile("Custom"));
        assert_eq!(settings.current_profile_index_, 0);
        assert!(!settings.remove_profile("missing"));

        while settings.profiles_.len() > 1 {
            let name = settings.profiles_[0].0.clone();
            assert!(settings.remove_profile(&name));
        }
        let last_name = settings.profiles_[0].0.clone();
        assert!(!settings.remove_profile(&last_name));
        assert!(settings.validate().is_ok());
    }

    #[test]
    fn settings_store_owns_per_file_pattern_list_mutations() {
        let mut store = SettingsStore::new(default_settings()).unwrap();
        assert!(store.select_profile("SSE"));

        let mut first = PerFileSettings::for_game(Game::Sse);
        first.pattern = Pattern::wildcard("first/*.dds");
        let mut second = PerFileSettings::for_game(Game::Sse);
        second.pattern = Pattern::wildcard("second/*.dds");
        assert!(store.prepend_current_per_file(first).unwrap());
        assert!(store.prepend_current_per_file(second).unwrap());

        let rules = &store.settings.profiles_[store.settings.current_profile_index_]
            .1
            .per_file_settings;
        assert_eq!(rules[0].pattern.pattern, "second/*.dds");
        assert!(store.move_current_per_file(0, 2));
        let rules = &store.settings.profiles_[store.settings.current_profile_index_]
            .1
            .per_file_settings;
        assert_eq!(rules[0].pattern.pattern, "first/*.dds");
        assert!(store.remove_current_per_file("first/*.dds"));
        assert_eq!(
            store.settings.profiles_[store.settings.current_profile_index_]
                .1
                .per_file_settings[0]
                .pattern
                .pattern,
            "second/*.dds"
        );
    }

    #[test]
    fn persistent_settings_store_commands_update_rust_state_without_snapshot_input() {
        let mut store = SettingsStore::new(default_settings()).unwrap();
        let mut profile = store.settings.profiles_[0].1.clone();
        profile.dry_run = true;
        profile.bsa_remove_files = false;
        let mut profile_json = serde_json::to_value(&profile).unwrap();
        profile_json["bsa_remove_files"] = Value::Bool(false);
        let replace_profile = json!({"profile": profile_json});

        let snapshot =
            settings_store_command(&mut store, 7, replace_profile.to_string().as_bytes()).unwrap();
        let snapshot: Value = serde_json::from_str(&snapshot).unwrap();
        assert_eq!(snapshot["profiles_"][0][1]["dry_run"], true);
        assert_eq!(snapshot["profiles_"][0][1]["bsa_remove_files"], false);

        settings_store_command(&mut store, 11, br#"{"name":"SSE"}"#).unwrap();
        let current: Value =
            serde_json::from_str(&settings_store_current_profile(&store).unwrap()).unwrap();
        assert_eq!(current["target_game"], "sse");

        let mut per_file = PerFileSettings::for_game(Game::Sse);
        per_file.pattern = Pattern::wildcard("store-edit/*.dds");
        settings_store_command(
            &mut store,
            14,
            &json!({"per_file_settings": per_file})
                .to_string()
                .into_bytes(),
        )
        .unwrap();
        let mut edited = PerFileSettings::for_game(Game::Sse);
        edited.pattern = Pattern::wildcard("store-edit/*.dds");
        edited.pack = false;
        let edit_json = json!({
            "name": "store-edit/*.dds",
            "per_file_settings": edited,
        });
        settings_store_command(&mut store, 8, edit_json.to_string().as_bytes()).unwrap();
        assert!(
            !store.settings.profiles_[store.settings.current_profile_index_]
                .1
                .per_file_settings[0]
                .pack
        );

        let mut gui = store.settings.gui.clone();
        gui.first_run = false;
        settings_store_command(
            &mut store,
            18,
            &json!({"gui": gui}).to_string().into_bytes(),
        )
        .unwrap();
        assert!(!store.settings.gui.first_run);

        let profile_list = settings_store_command(&mut store, 13, b"{}").unwrap();
        let profile_list: Vec<String> = serde_json::from_str(&profile_list).unwrap();
        assert_eq!(profile_list[store.settings.current_profile_index_], "SSE");
    }

    #[test]
    fn persistent_settings_store_saves_its_authoritative_profile_edits() {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "cao-rust-store-save-{}-{}.json",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut store = SettingsStore::new(default_settings()).unwrap();
        let mut profile = store.settings.profiles_[0].1.clone();
        profile.dry_run = true;
        settings_store_command(
            &mut store,
            7,
            &json!({"profile": profile}).to_string().into_bytes(),
        )
        .unwrap();
        settings_store_save_to_path(&store, &path).unwrap();

        let saved: Settings = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert!(saved.profiles_[0].1.dry_run);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn cli_profile_lookup_uses_the_rust_settings_store() {
        let mut store = SettingsStore::new(default_settings()).unwrap();
        let (input_path, profile) = runtime_profile_for_name_in_store(&mut store, "SSE").unwrap();
        assert!(input_path.as_os_str().is_empty());
        assert_eq!(profile.target_game, Game::Sse.code());
        assert_eq!(
            profile.optimization_mode,
            OptimizationMode::SingleMod.code()
        );
        assert!(runtime_profile_for_name_in_store(&mut store, "not-a-profile").is_err());
    }

    #[test]
    fn cli_json_profile_loader_reads_and_validates_profiles_in_rust() {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "cao-rust-cli-profile-{}-{}.json",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut profile = Profile::for_game(Game::Sse);
        profile.dry_run = true;
        fs::write(&path, serde_json::to_vec(&profile).unwrap()).unwrap();
        let (input_path, runtime) = runtime_profile_from_file(&path).unwrap();
        assert!(input_path.as_os_str().is_empty());
        assert!(runtime.dry_run);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn settings_file_storage_round_trips_and_invalid_files_fall_back_to_defaults() {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "cao-rust-settings-{}-{}.json",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let settings = default_settings();
        let serialized = serde_json::to_vec(&settings).unwrap();
        save_settings_to_path(&path, &serialized).unwrap();
        assert_eq!(
            serde_json::to_value(settings_from_file(&path)).unwrap(),
            serde_json::to_value(&settings).unwrap()
        );

        fs::write(&path, b"{").unwrap();
        assert_eq!(
            serde_json::to_value(settings_from_file(&path)).unwrap(),
            serde_json::to_value(default_settings()).unwrap()
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn settings_directories_append_app_name_and_have_absolute_fallbacks() {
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
