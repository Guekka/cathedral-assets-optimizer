use super::*;
use crate::RuntimeProfile;
use std::{
    env, fs,
    path::{Path, PathBuf},
};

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

    pub(super) fn run_context(&self) -> &RunContext {
        self.run_context
            .as_ref()
            .expect("settings must be migrated after loading")
    }

    pub(super) fn workspace(&self) -> Workspace {
        self.gui.workspace.unwrap_or_else(|| {
            if self.gui.gui_mode == GuiMode::QuickOptimize {
                Workspace::QuickTasks
            } else {
                Workspace::Customize
            }
        })
    }

    pub(super) fn quick_target_game(&self) -> Game {
        self.gui
            .quick_target_game
            .unwrap_or_else(|| match self.current_profile().1.target_game {
                Game::Sle | Game::Sse => self.current_profile().1.target_game,
                _ => Game::Sse,
            })
    }

    pub(super) fn validate(&self) -> Result<(), String> {
        if self.profiles_.is_empty() {
            return Err("CAO settings must contain at least one profile".to_owned());
        }
        if self.current_profile_index_ >= self.profiles_.len() {
            return Err("CAO settings current profile index is out of range".to_owned());
        }
        Ok(())
    }

    pub(super) fn validate_profiles(&self) -> Result<(), String> {
        for (_, profile) in &self.profiles_ {
            profile.validate()?;
        }
        Ok(())
    }
}

pub(super) fn default_settings() -> Settings {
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

pub(super) const APP_NAME: &str = "cathedral_assets_optimizer";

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

pub(super) fn application_directory(base: Option<PathBuf>, fallback_name: &str) -> PathBuf {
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

pub(crate) fn config_directory_for_gui() -> PathBuf {
    config_directory()
}

pub(crate) fn state_directory() -> PathBuf {
    application_directory(state_home(), "state")
}

pub(super) fn settings_path() -> PathBuf {
    config_directory().join("settings.json")
}

#[cfg(test)]
pub(super) fn settings_from_file(path: &Path) -> Settings {
    settings_from_file_checked(path).unwrap_or_else(|_| default_settings())
}

pub(super) fn settings_from_file_checked(path: &Path) -> Result<Settings, String> {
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

pub(crate) fn profile_names_for_gui() -> Result<Vec<String>, String> {
    let settings = settings_from_file_checked(&settings_path())?;
    Ok(settings
        .profiles_
        .into_iter()
        .map(|(name, _)| name)
        .collect())
}

pub(crate) fn current_profile_name_for_gui() -> Result<String, String> {
    let settings = settings_from_file_checked(&settings_path())?;
    settings
        .profiles_
        .get(settings.current_profile_index_)
        .map(|(name, _)| name.clone())
        .ok_or_else(|| "CAO settings current profile index is out of range".to_owned())
}

pub(crate) fn gui_preferences_for_gui() -> Result<GuiPreferences, String> {
    let settings = settings_from_file_checked(&settings_path())?;
    Ok(GuiPreferences {
        workspace: settings.workspace(),
        quick_target_game: settings.quick_target_game(),
        theme: settings.gui.gui_theme,
        selected_pattern: settings.gui.selected_pattern,
    })
}

pub(crate) fn save_gui_preferences_for_gui(preferences: GuiPreferences) -> Result<(), String> {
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

pub(crate) fn run_context_for_gui() -> Result<RunContext, String> {
    let settings = settings_from_file_checked(&settings_path())?;
    Ok(settings.run_context().clone())
}

pub(crate) fn save_run_context_for_gui(run_context: RunContext) -> Result<(), String> {
    let path = settings_path();
    let mut settings = settings_from_file_checked(&path)?;
    settings.run_context = Some(run_context);
    save_rule_change(&settings)
}

pub(crate) fn select_profile_for_gui(name: &str) -> Result<(), String> {
    let path = settings_path();
    let mut settings = settings_from_file_checked(&path)?;
    settings.current_profile_index_ = settings
        .profiles_
        .iter()
        .position(|(existing, _)| existing == name)
        .ok_or_else(|| format!("Profile not found: {name}"))?;
    save_rule_change(&settings)
}

pub(crate) fn update_profile_game_for_gui(name: &str, game: Game) -> Result<(), String> {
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

pub(crate) fn import_profile_for_gui(path: &Path) -> Result<(String, Vec<String>), String> {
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

pub(crate) fn export_profile_for_gui(name: &str, path: &Path) -> Result<(), String> {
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

pub(super) fn write_settings_file(path: &Path, settings: &Settings) -> Result<(), String> {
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

pub(super) fn save_rule_change(settings: &Settings) -> Result<(), String> {
    settings.validate()?;
    settings.validate_profiles()?;
    write_settings_file(&settings_path(), settings)
}

pub(crate) fn runtime_profile_for_name(name: &str) -> Result<(PathBuf, RuntimeProfile), String> {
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

pub(crate) fn runtime_profile_from_file(path: &Path) -> Result<(PathBuf, RuntimeProfile), String> {
    let profile = load_profile_file(path)?;
    Ok((PathBuf::from(&profile.input_path), profile.into_runtime()?))
}

pub(super) fn load_profile_file(path: &Path) -> Result<Profile, String> {
    let error = format!(
        "Failed to load profile from JSON file: {}. Check that the file exists and has a valid profile format.",
        path.display()
    );
    let contents = fs::read(path).map_err(|_| error.clone())?;
    let profile = serde_json::from_slice::<Profile>(&contents).map_err(|_| error.clone())?;
    profile.validate().map_err(|_| error)?;
    Ok(profile)
}
