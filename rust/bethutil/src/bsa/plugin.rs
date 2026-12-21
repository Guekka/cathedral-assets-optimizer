use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use super::{ArchiveType, Settings};

fn extension(path: &Path) -> String {
    path.extension()
        .map(|value| format!(".{}", value.to_string_lossy()))
        .unwrap_or_default()
}

/// Lists plugin files immediately inside `directory`, returning an empty list when it cannot be
/// scanned. This matches the former non-throwing C++ policy helper.
#[must_use]
pub fn list_plugins(directory: impl AsRef<Path>, settings: &Settings) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(directory) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            let is_file = entry.file_type().is_ok_and(|kind| kind.is_file());
            (is_file
                && settings
                    .plugin_extensions
                    .iter()
                    .any(|candidate| candidate.eq_ignore_ascii_case(&extension(&path))))
            .then_some(path)
        })
        .collect()
}

fn suffix_with_separator(suffix: Option<&str>) -> Option<String> {
    suffix
        .filter(|suffix| !suffix.is_empty())
        .map(|suffix| format!(" - {suffix}"))
}

fn archive_suffix(settings: &Settings, archive_type: ArchiveType) -> String {
    let suffix = match archive_type {
        ArchiveType::Standard => settings.suffix.as_deref(),
        ArchiveType::Textures => settings.texture_suffix.as_deref(),
    };
    suffix_with_separator(suffix).unwrap_or_default()
}

fn archive_loaded_by_plugin(
    plugin: &Path,
    settings: &Settings,
    archive_type: ArchiveType,
) -> PathBuf {
    let filename = format!(
        "{}{}{}",
        plugin.file_stem().unwrap_or_default().to_string_lossy(),
        archive_suffix(settings, archive_type),
        settings.extension
    );
    plugin.with_file_name(filename)
}

fn remove_suffix_once(stem: &mut String, suffix: &str) {
    if let Some(position) = stem.find(suffix) {
        stem.replace_range(position..position + suffix.len(), "");
    }
}

/// Returns the plugin paths that the game associates with `archive` under its loading policy.
#[must_use]
pub fn plugins_loading_archive(archive: impl AsRef<Path>, settings: &Settings) -> Vec<PathBuf> {
    let archive = archive.as_ref();
    let stem = archive
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let parent = archive.parent().unwrap_or_else(|| Path::new("."));

    match settings.dummy_plugin_loading_mode {
        super::PluginLoadingMode::Limited => {
            let mut plugin_stem = stem;
            for suffix in [
                settings.suffix.as_deref(),
                settings.texture_suffix.as_deref(),
            ]
            .into_iter()
            .flatten()
            .filter(|suffix| !suffix.is_empty())
            .map(|suffix| format!(" - {suffix}"))
            {
                remove_suffix_once(&mut plugin_stem, &suffix);
            }
            settings
                .plugin_extensions
                .iter()
                .map(|extension| parent.join(format!("{plugin_stem}{extension}")))
                .collect()
        }
        super::PluginLoadingMode::Unlimited => {
            let stem = stem.as_str();
            let lengths = stem
                .char_indices()
                .map(|(index, _)| index)
                .chain([stem.len()])
                .rev()
                .filter(|length| *length != 0);
            lengths
                .flat_map(|length| {
                    settings.plugin_extensions.iter().map(move |extension| {
                        parent.join(format!("{}{extension}", &stem[..length]))
                    })
                })
                .collect()
        }
    }
}

fn archive_name_candidates(
    plugins: &[PathBuf],
    settings: &Settings,
    archive_type: ArchiveType,
) -> Option<PathBuf> {
    if plugins.is_empty() {
        return None;
    }

    for plugin in plugins {
        let candidate = archive_loaded_by_plugin(plugin, settings, archive_type);
        if !candidate.exists() {
            return Some(candidate);
        }
    }

    let plugin = &plugins[0];
    let stem = plugin.file_stem().unwrap_or_default().to_string_lossy();
    for index in 1_u8..u8::MAX {
        let candidate = plugin.with_file_name(format!(
            "{stem}{index}{}{extension}",
            archive_suffix(settings, archive_type),
            extension = settings.extension
        ));
        if !candidate.exists() {
            return Some(candidate);
        }
    }
    None
}

fn random_archive_name(directory: &Path, settings: &Settings) -> Option<PathBuf> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let time = u64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_nanos(),
    )
    .ok()?;
    for _ in 0..u8::MAX {
        let counter = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut value = time ^ counter.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        value ^= value >> 30;
        value = value.wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value ^= value >> 27;
        value = value.wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^= value >> 31;
        let archive_id = u32::from_le_bytes(value.to_le_bytes()[..4].try_into().ok()?);
        let candidate = directory.join(format!("archive - {archive_id:08x}{}", settings.extension));
        if !candidate.exists() {
            return Some(candidate);
        }
    }
    None
}

/// Finds an unused archive name using the game-specific plugin naming convention.
#[must_use]
pub fn find_archive_name(
    directory: impl AsRef<Path>,
    settings: &Settings,
    archive_type: ArchiveType,
) -> Option<PathBuf> {
    let directory = directory.as_ref();
    if !directory.is_dir() {
        return None;
    }

    let mut plugins = list_plugins(directory, settings);
    if plugins.is_empty() {
        let directory_name = directory.file_name()?.to_string_lossy();
        plugins.push(directory.join(format!("{directory_name}{}", settings.dummy_extension)));
    }

    archive_name_candidates(&plugins, settings, archive_type)
        .or_else(|| random_archive_name(directory, settings))
}

/// Lists archive files immediately inside `directory` in filename-stem order.
#[must_use]
pub fn list_archives(directory: impl AsRef<Path>, settings: &Settings) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut archives = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            (entry.file_type().is_ok_and(|kind| kind.is_file())
                && extension(&path).eq_ignore_ascii_case(&settings.extension))
            .then_some(path)
        })
        .collect::<Vec<_>>();
    archives.sort_by(|left, right| left.file_stem().cmp(&right.file_stem()));
    archives
}

/// Removes plugins whose file size matches the embedded dummy plugin size.
///
/// This deliberately retains the historical size-only check; existing plugin contents are not
/// read or compared.
pub fn clean_dummy_plugins(plugins: &[PathBuf], settings: &Settings) {
    let Some(dummy) = &settings.dummy_plugin else {
        return;
    };
    for plugin in plugins {
        if fs::metadata(plugin).is_ok_and(|metadata| metadata.len() == dummy.len() as u64) {
            let _ = fs::remove_file(plugin);
        }
    }
}

/// Creates any dummy plugins needed to make the supplied archives loadable.
pub fn make_dummy_plugins(archives: &[PathBuf], settings: &Settings) {
    let Some(dummy) = &settings.dummy_plugin else {
        return;
    };
    for archive in archives {
        let associated = plugins_loading_archive(archive, settings);
        if associated.iter().any(|plugin| plugin.exists()) {
            continue;
        }
        let Some(mut plugin) = associated.into_iter().next() else {
            continue;
        };
        plugin.set_extension(settings.dummy_extension.trim_start_matches('.'));
        let Ok(mut output) = OpenOptions::new().write(true).create_new(true).open(plugin) else {
            continue;
        };
        let _ = output.write_all(dummy);
    }
}

/// Removes stale dummy plugins, then creates the missing ones required by archives in `directory`.
pub fn remake_dummy_plugins(directory: impl AsRef<Path>, settings: &Settings) {
    let directory = directory.as_ref();
    let plugins = list_plugins(directory, settings);
    clean_dummy_plugins(&plugins, settings);
    make_dummy_plugins(&list_archives(directory, settings), settings);
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };

    use crate::{Game, bsa::ArchiveType};

    use super::{
        find_archive_name, list_archives, list_plugins, plugins_loading_archive,
        remake_dummy_plugins,
    };

    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "bethutil-bsa-plugin-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).expect("create temp directory");
            Self(path)
        }

        fn path(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn archive_names_use_plugin_suffixes_and_numeric_fallback() {
        let directory = TempDir::new();
        let settings = crate::bsa::Settings::for_game(Game::Sse);

        let empty_name = find_archive_name(directory.path(), &settings, ArchiveType::Standard)
            .expect("empty directory gets a name");
        let directory_name = directory.path().file_name().unwrap().to_string_lossy();
        assert_eq!(
            empty_name,
            directory.path().join(format!("{directory_name}.bsa"))
        );

        let named = TempDir::new();
        fs::write(named.path().join("dummy_sse.esp"), b"plugin").expect("write plugin");
        let texture_name = find_archive_name(named.path(), &settings, ArchiveType::Textures)
            .expect("plugin archive name is available");
        assert_eq!(
            texture_name.file_name().unwrap(),
            "dummy_sse - Textures.bsa"
        );

        let conflicts = TempDir::new();
        for filename in ["a.esp", "a.bsa", "a - Textures.bsa"] {
            fs::write(conflicts.path().join(filename), b"").expect("write conflicting file");
        }
        let numbered = find_archive_name(conflicts.path(), &settings, ArchiveType::Textures)
            .expect("numbered archive name is available");
        assert_eq!(numbered.file_name().unwrap(), "a1 - Textures.bsa");
    }

    #[test]
    fn plugin_archive_rules_match_limited_and_unlimited_games() {
        let directory = TempDir::new();
        let sse = crate::bsa::Settings::for_game(Game::Sse);
        let limited = plugins_loading_archive(directory.path().join("Plugin - Textures.bsa"), &sse);
        assert_eq!(limited.len(), 3);
        assert_eq!(limited[0], directory.path().join("Plugin.esl"));

        let fnv = crate::bsa::Settings::for_game(Game::Fnv);
        let unlimited = plugins_loading_archive(directory.path().join("PluginExtra.bsa"), &fnv);
        assert_eq!(unlimited[0], directory.path().join("PluginExtra.esm"));
        assert!(unlimited.contains(&directory.path().join("Plugin.esp")));
    }

    #[test]
    fn clean_dummy_plugins_removes_size_matches_only() {
        let directory = TempDir::new();
        let settings = crate::bsa::Settings::for_game(Game::Sse);
        let dummy = settings.dummy_plugin.as_deref().unwrap();
        let dummy_path = directory.path().join("stale.esp");
        let other_path = directory.path().join("keep.esp");
        fs::write(&dummy_path, dummy).expect("write dummy plugin");
        fs::write(&other_path, b"real plugin").expect("write real plugin");

        super::clean_dummy_plugins(&[dummy_path.clone(), other_path.clone()], &settings);

        assert!(!dummy_path.exists());
        assert!(other_path.exists());
    }

    #[test]
    fn remake_dummy_plugins_preserves_real_plugins_and_matches_loading_policy() {
        let directory = TempDir::new();
        fs::write(directory.path().join("existing.esp"), b"real plugin")
            .expect("write real plugin");
        fs::write(directory.path().join("existing.bsa"), b"archive")
            .expect("write associated archive");
        fs::write(directory.path().join("unused.bsa"), b"archive")
            .expect("write unassociated archive");

        let settings = crate::bsa::Settings::for_game(Game::Sse);
        remake_dummy_plugins(directory.path(), &settings);
        assert_eq!(
            fs::read(directory.path().join("existing.esp")).unwrap(),
            b"real plugin"
        );
        assert_eq!(
            fs::read(directory.path().join("unused.esp")).unwrap(),
            settings.dummy_plugin.as_deref().unwrap()
        );
        assert_eq!(list_plugins(directory.path(), &settings).len(), 2);
        assert_eq!(list_archives(directory.path(), &settings).len(), 2);
    }
}
