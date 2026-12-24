use super::operations::update_profile_game;
use super::*;
use crate::RuntimeProfile;
use fs2::FileExt;
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

impl Settings {
    pub(super) fn run_context(&self) -> &RunContext {
        &self.run_context
    }

    pub(super) fn validate(&self) -> Result<(), String> {
        validate_schema(self.schema_version)?;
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
    let gui = GuiSettings::default();
    let profiles = vec![
        ("FNV".to_owned(), Profile::for_game(Game::Fnv)),
        ("SSE".to_owned(), Profile::for_game(Game::Sse)),
        ("SLE".to_owned(), Profile::for_game(Game::Sle)),
        ("FO4NG".to_owned(), Profile::for_game(Game::Fo4)),
        ("Starfield".to_owned(), Profile::for_game(Game::Starfield)),
    ];
    Settings {
        schema_version: SCHEMA_VERSION,
        gui,
        run_context: RunContext::default(),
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
        .into_runtime(OptimizationMode::SingleMod, false)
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

fn lock_settings(path: &Path) -> Result<fs::File, String> {
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path.with_extension("json.lock"))
        .map_err(|error| format!("Failed to open CAO settings lock: {error}"))?;
    lock.lock_exclusive()
        .map_err(|error| format!("Failed to lock CAO settings: {error}"))?;
    Ok(lock)
}

fn settings_from_file_unlocked(path: &Path) -> Result<Settings, String> {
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
    let settings = serde_json::from_slice::<Settings>(&bytes)
        .map_err(|error| format!("CAO settings {} are invalid JSON: {error}", path.display()))?;
    settings
        .validate()
        .map_err(|error| format!("CAO settings {} are invalid: {error}", path.display()))?;
    settings
        .validate_profiles()
        .map_err(|error| format!("A CAO profile in {} is invalid: {error}", path.display()))?;
    Ok(settings)
}

pub(super) fn settings_from_file_checked(path: &Path) -> Result<Settings, String> {
    let lock = lock_settings(path)?;
    recover_settings(path)?;
    let settings = settings_from_file_unlocked(path)?;
    FileExt::unlock(&lock).map_err(|error| format!("Failed to unlock CAO settings: {error}"))?;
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

fn validate_schema(version: u32) -> Result<(), String> {
    if version == SCHEMA_VERSION {
        Ok(())
    } else {
        Err(format!(
            "unsupported CAO JSON schema version {version}; expected {SCHEMA_VERSION}"
        ))
    }
}

pub(crate) fn gui_preferences_for_gui() -> Result<GuiPreferences, String> {
    let settings = settings_from_file_checked(&settings_path())?;
    Ok(GuiPreferences {
        workspace: settings.gui.workspace,
        quick_target_game: settings.gui.quick_target_game,
        theme: settings.gui.gui_theme,
        selected_pattern: settings.gui.selected_pattern,
    })
}

pub(crate) fn save_gui_preferences_for_gui(preferences: GuiPreferences) -> Result<(), String> {
    edit_settings(|settings| {
        settings.gui.workspace = preferences.workspace;
        settings.gui.quick_target_game = preferences.quick_target_game;
        settings.gui.gui_theme = preferences.theme;
        settings.gui.selected_pattern = preferences.selected_pattern;
        Ok(())
    })
}

pub(crate) fn run_context_for_gui() -> Result<RunContext, String> {
    let settings = settings_from_file_checked(&settings_path())?;
    Ok(settings.run_context().clone())
}

pub(crate) fn save_run_context_for_gui(run_context: RunContext) -> Result<(), String> {
    edit_settings(|settings| {
        settings.run_context = run_context;
        Ok(())
    })
}

pub(crate) fn select_profile_for_gui(name: &str) -> Result<(), String> {
    edit_settings(|settings| {
        settings.current_profile_index_ = settings
            .profiles_
            .iter()
            .position(|(existing, _)| existing == name)
            .ok_or_else(|| format!("Profile not found: {name}"))?;
        Ok(())
    })
}

pub(crate) fn update_profile_game_for_gui(name: &str, game: Game) -> Result<(), String> {
    edit_profile(name, |profile| {
        update_profile_game(profile, game);
        Ok(())
    })
}

pub(crate) fn import_profile_for_gui(path: &Path) -> Result<(String, Vec<String>), String> {
    let profile_file = load_profile_file(path)?;
    let name = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.trim().is_empty())
        .ok_or_else(|| "The selected profile file has no valid name.".to_owned())?
        .to_owned();
    edit_settings(|settings| {
        if settings
            .profiles_
            .iter()
            .any(|(existing, _)| existing == &name)
        {
            return Err(format!("A profile named '{name}' already exists."));
        }
        settings
            .profiles_
            .push((name.clone(), profile_file.profile));
        settings.current_profile_index_ = settings.profiles_.len() - 1;
        Ok((
            name.clone(),
            settings
                .profiles_
                .iter()
                .map(|(profile_name, _)| profile_name.clone())
                .collect(),
        ))
    })
}

pub(crate) fn export_profile_for_gui(name: &str, path: &Path) -> Result<(), String> {
    let settings = settings_from_file_checked(&settings_path())?;
    let profile = settings
        .profiles_
        .iter()
        .find(|(existing, _)| existing == name)
        .map(|(_, profile)| profile.clone())
        .ok_or_else(|| format!("Profile not found: {name}"))?;
    let file = ProfileFile {
        schema_version: SCHEMA_VERSION,
        profile,
        run_context: settings.run_context.clone(),
    };
    let contents = serde_json::to_vec_pretty(&file)
        .map_err(|error| format!("Failed to serialize profile '{name}': {error}"))?;
    fs::write(path, contents)
        .map_err(|error| format!("Failed to export profile to {}: {error}", path.display()))
}

pub(super) fn write_settings_file(path: &Path, settings: &Settings) -> Result<(), String> {
    let contents = serde_json::to_vec_pretty(settings)
        .map_err(|error| format!("Failed to serialize CAO settings: {error}"))?;
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    let temporary_path = path.with_extension(format!(
        "json.tmp.{}.{}",
        std::process::id(),
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    ));
    fs::write(&temporary_path, contents).map_err(|error| {
        format!(
            "Failed to save CAO settings {}: {error}",
            temporary_path.display()
        )
    })?;
    #[cfg(windows)]
    if path.exists() {
        let backup_path = path.with_extension("json.bak");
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

fn recover_settings(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        let backup = path.with_extension("json.bak");
        if !path.exists() && backup.exists() {
            fs::rename(&backup, path)
                .map_err(|error| format!("Failed to recover CAO settings backup: {error}"))?;
        } else if path.exists() && backup.exists() {
            fs::remove_file(&backup)
                .map_err(|error| format!("Failed to remove stale CAO settings backup: {error}"))?;
        }
    }
    #[cfg(not(windows))]
    let _ = path;
    Ok(())
}

pub(super) fn edit_settings<T>(
    edit: impl FnOnce(&mut Settings) -> Result<T, String>,
) -> Result<T, String> {
    let path = settings_path();
    let lock = lock_settings(&path)?;
    recover_settings(&path)?;
    let mut settings = settings_from_file_unlocked(&path)?;
    let result = edit(&mut settings)?;
    settings.validate()?;
    settings.validate_profiles()?;
    write_settings_file(&path, &settings)?;
    FileExt::unlock(&lock).map_err(|error| format!("Failed to unlock CAO settings: {error}"))?;
    Ok(result)
}

pub(super) fn edit_profile<T>(
    name: &str,
    edit: impl FnOnce(&mut Profile) -> Result<T, String>,
) -> Result<T, String> {
    edit_settings(|settings| {
        let (_, profile) = settings
            .profiles_
            .iter_mut()
            .find(|(existing, _)| existing == name)
            .ok_or_else(|| format!("Profile not found: {name}"))?;
        edit(profile)
    })
}

pub(crate) fn runtime_profile_for_name(name: &str) -> Result<(PathBuf, RuntimeProfile), String> {
    let settings = settings_from_file_checked(&settings_path())?;
    let (_, profile) = settings
        .profiles_
        .iter()
        .find(|(existing, _)| existing == name)
        .ok_or_else(|| format!("Profile not found: {name}"))?;
    let run = settings.run_context();
    Ok((
        PathBuf::from(&run.input_path),
        profile
            .clone()
            .into_runtime(run.optimization_mode, run.dry_run)?,
    ))
}

pub(crate) fn runtime_profile_from_file(path: &Path) -> Result<(PathBuf, RuntimeProfile), String> {
    let ProfileFile {
        schema_version: _,
        profile,
        run_context,
    } = load_profile_file(path)?;
    Ok((
        PathBuf::from(&run_context.input_path),
        profile.into_runtime(run_context.optimization_mode, run_context.dry_run)?,
    ))
}

pub(super) fn load_profile_file(path: &Path) -> Result<ProfileFile, String> {
    let error = format!(
        "Failed to load profile from JSON file: {}. Check that the file exists and has a valid profile format.",
        path.display()
    );
    let contents = fs::read(path).map_err(|_| error.clone())?;
    let file = serde_json::from_slice::<ProfileFile>(&contents)
        .map_err(|error| format!("Failed to parse profile {}: {error}", path.display()))?;
    validate_schema(file.schema_version)?;
    file.profile
        .validate()
        .map_err(|error| format!("Profile {} is invalid: {error}", path.display()))?;
    Ok(file)
}
