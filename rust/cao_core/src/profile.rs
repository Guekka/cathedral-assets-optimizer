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

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Settings {
    profiles_: Vec<(String, Profile)>,
    current_profile_index_: usize,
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

fn default_settings() -> Settings {
    Settings {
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
        .filter(|settings| settings.validate().is_ok() && settings.validate_profiles().is_ok())
        .unwrap_or_else(default_settings)
}

pub(super) fn runtime_profile_for_name(name: &str) -> Result<(PathBuf, RuntimeProfile), String> {
    let settings = settings_from_file(&settings_path());
    let (_, profile) = settings
        .profiles_
        .iter()
        .find(|(existing, _)| existing == name)
        .ok_or_else(|| format!("Profile not found: {name}"))?;
    Ok((
        PathBuf::from(&profile.input_path),
        profile.clone().into_runtime()?,
    ))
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
        APP_NAME, Game, Profile, application_directory, default_runtime_profile, default_settings,
        load_profile_file, runtime_profile_from_file, settings_from_file,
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
        assert_eq!(value["per_file_settings_"][1]["pattern"]["type"], 1);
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
    fn settings_reader_ignores_legacy_gui_data_and_falls_back_on_invalid_files() {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "cao-rust-settings-{}-{}.json",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut legacy: Value = serde_json::to_value(default_settings()).unwrap();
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

        fs::write(&path, b"{").unwrap();
        assert_eq!(settings_from_file(&path).profiles_[0].0, "FNV");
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
