use std::{
    error::Error,
    fmt, fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

use color_eyre::eyre::WrapErr;
use rayon::prelude::*;

use crate::bsa::{Archive, ArchiveError, ArchiveVersion};

pub const FORCE_PROCESS_FOLDER: &str = "ForceProcess.cao";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModManager {
    Vortex,
    Mo2,
    ManualForced,
    None,
}

/// Identifies the mod manager marker files under `directory`.
///
/// # Errors
/// Returns a contextual report if `directory` cannot be read.
pub fn find_manager(directory: impl AsRef<Path>) -> color_eyre::eyre::Result<ModManager> {
    let directory = directory.as_ref();
    if directory.join(FORCE_PROCESS_FOLDER).exists() {
        return Ok(ModManager::ManualForced);
    }
    if directory.join("__vortex_staging_folder").exists() {
        return Ok(ModManager::Vortex);
    }

    let mut checked_directories = 0;
    let entries = fs::read_dir(directory)
        .wrap_err_with(|| format!("scanning mod manager directory {}", directory.display()))?;
    for entry in entries {
        let entry = entry.wrap_err("reading mod manager directory entry")?;
        if !fs::metadata(entry.path())?.is_dir() {
            continue;
        }
        if checked_directories == 10 {
            break;
        }
        checked_directories += 1;
        if entry.path().join("meta.ini").exists() {
            return Ok(ModManager::Mo2);
        }
    }
    Ok(ModManager::None)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArchiveTooLargeAction {
    Skip,
    Process,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArchiveTooLargeState {
    BeforeProcessing,
    AfterProcessing,
}

#[derive(Debug)]
pub enum ModError {
    Io(io::Error),
    Archive(ArchiveError),
    ContentAlreadyRead,
    Cancelled,
    Callback,
}

impl fmt::Display for ModError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => fmt::Display::fmt(error, formatter),
            Self::Archive(error) => fmt::Display::fmt(error, formatter),
            Self::ContentAlreadyRead => formatter.write_str("file content has already been read"),
            Self::Cancelled => formatter.write_str("archive processing was cancelled"),
            Self::Callback => formatter.write_str("file transform callback failed"),
        }
    }
}

impl Error for ModError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Archive(error) => Some(error),
            Self::ContentAlreadyRead | Self::Cancelled | Self::Callback => None,
        }
    }
}

impl From<io::Error> for ModError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<ArchiveError> for ModError {
    fn from(error: ArchiveError) -> Self {
        Self::Archive(error)
    }
}

/// A file passed to a transformer. Content stays lazy until `read_content` is called.
pub struct ModFile<'a> {
    relative_path: PathBuf,
    reader: Option<ModFileReader<'a>>,
}

type ModFileReader<'a> = Box<dyn FnOnce() -> Result<Vec<u8>, ModError> + 'a>;

impl<'a> ModFile<'a> {
    fn new(
        relative_path: PathBuf,
        reader: impl FnOnce() -> Result<Vec<u8>, ModError> + 'a,
    ) -> Self {
        Self {
            relative_path,
            reader: Some(Box::new(reader)),
        }
    }

    #[must_use]
    pub fn relative_path(&self) -> &Path {
        &self.relative_path
    }

    /// Reads the file's contents. This is a one-shot operation.
    ///
    /// # Errors
    /// Returns an error if reading fails or this file was already read.
    pub fn read_content(&mut self) -> Result<Vec<u8>, ModError> {
        let reader = self.reader.take().ok_or(ModError::ContentAlreadyRead)?;
        reader()
    }
}

/// Callbacks supplied by the caller while a mod folder is being scanned or transformed.
pub trait ModFolderCallbacks: Sync {
    fn transform_file(&self, file: ModFile<'_>) -> Option<Vec<u8>>;

    fn archive_too_large(
        &self,
        _archive_path: &Path,
        _state: ArchiveTooLargeState,
    ) -> ArchiveTooLargeAction {
        ArchiveTooLargeAction::Skip
    }

    fn failed_to_read_archive(&self, _archive_path: &Path) {}

    fn stop_requested(&self) -> bool {
        false
    }

    fn failed_to_write_transformed_file(&self, _relative_path: &Path, _content: &[u8]) {}

    fn failed_to_read_transformed_file(&self, _relative_path: &Path, _content: &[u8]) {}

    fn failed_to_write_archive(&self, _old_archive_path: &Path, _new_archive_path: &Path) {}

    fn failed_to_change_archive_version(&self, _path: &Path, _error: &ModError) {}
}

#[derive(Clone, Debug)]
pub struct ModFolderSettings {
    pub archive_version: ArchiveVersion,
    pub max_archive_size: u64,
    pub archive_extension: String,
    pub ignore_existing_archives: bool,
}

/// A directory tree containing loose files and BSA/BA2 archives.
#[derive(Clone, Debug)]
pub struct ModFolder {
    directory: PathBuf,
    settings: ModFolderSettings,
}

impl ModFolder {
    #[must_use]
    pub fn new(directory: impl Into<PathBuf>, settings: ModFolderSettings) -> Self {
        Self {
            directory: directory.into(),
            settings,
        }
    }

    /// Counts loose files and archive entries. Oversized archives are skipped.
    ///
    /// # Errors
    /// Returns an error if the directory cannot be scanned.
    pub fn size(&self) -> Result<usize, ModError> {
        let count = AtomicUsize::new(0);
        let callbacks = CountCallbacks(&count);
        self.transform(&callbacks)?;
        Ok(count.load(Ordering::Relaxed))
    }

    /// Traverses loose files and archive entries, invoking callbacks in parallel.
    ///
    /// # Errors
    /// Returns an error if the directory cannot be scanned.
    pub fn transform(&self, callbacks: &dyn ModFolderCallbacks) -> Result<(), ModError> {
        let mut files = Vec::new();
        collect_files(&self.directory, &mut files)?;
        files.par_iter().for_each(|path| {
            if callbacks.stop_requested() {
                return;
            }
            if is_archive(path) {
                if !self.settings.ignore_existing_archives {
                    transform_archive_file(path, &self.settings, callbacks);
                }
            } else {
                transform_loose_file(path, &self.directory, callbacks);
            }
        });
        Ok(())
    }

    #[must_use]
    pub fn directory(&self) -> &Path {
        &self.directory
    }
}

struct CountCallbacks<'a>(&'a AtomicUsize);

impl ModFolderCallbacks for CountCallbacks<'_> {
    fn transform_file(&self, _file: ModFile<'_>) -> Option<Vec<u8>> {
        self.0.fetch_add(1, Ordering::Relaxed);
        None
    }
}

fn collect_files(directory: &Path, output: &mut Vec<PathBuf>) -> Result<(), ModError> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        if kind.is_dir() {
            collect_files(&path, output)?;
        } else if fs::metadata(&path).is_ok_and(|metadata| metadata.is_file()) {
            output.push(path);
        }
    }
    Ok(())
}

fn is_archive(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        extension.to_string_lossy().eq_ignore_ascii_case("bsa")
            || extension.to_string_lossy().eq_ignore_ascii_case("ba2")
    })
}

fn transform_loose_file(
    absolute_path: &Path,
    directory: &Path,
    callbacks: &dyn ModFolderCallbacks,
) {
    if callbacks.stop_requested() {
        return;
    }
    let Ok(relative_path) = absolute_path.strip_prefix(directory) else {
        return;
    };
    let source = absolute_path.to_path_buf();
    let file = ModFile::new(relative_path.to_path_buf(), move || {
        fs::read(source).map_err(ModError::Io)
    });
    if let Some(transformed) = callbacks.transform_file(file)
        && fs::write(absolute_path, &transformed).is_err()
    {
        callbacks.failed_to_write_transformed_file(relative_path, &transformed);
    }
}

fn transform_archive_file(
    archive_path: &Path,
    settings: &ModFolderSettings,
    callbacks: &dyn ModFolderCallbacks,
) {
    let Ok(metadata) = fs::metadata(archive_path) else {
        callbacks.failed_to_read_archive(archive_path);
        return;
    };
    let archive_size = metadata.len();
    if archive_size > settings.max_archive_size
        && callbacks.archive_too_large(archive_path, ArchiveTooLargeState::BeforeProcessing)
            == ArchiveTooLargeAction::Skip
    {
        return;
    }

    let Ok(mut archive) = Archive::open(archive_path) else {
        callbacks.failed_to_read_archive(archive_path);
        return;
    };
    let original_version = archive.version();
    let target_version = settings.archive_version;
    let transformed = archive.transform_files(target_version, |entry| {
        if callbacks.stop_requested() {
            return Err(ModError::Cancelled);
        }
        let relative_path = archive_relative_path(entry.path());
        let path_for_read = relative_path.clone();
        let file = ModFile::new(relative_path.clone(), || {
            entry.file().contents().map_err(ModError::Archive)
        });
        if let Some(contents) = callbacks.transform_file(file) {
            if entry.file_mut().replace_contents(&contents).is_ok() {
                Ok(true)
            } else {
                callbacks.failed_to_read_transformed_file(&path_for_read, &contents);
                Ok(false)
            }
        } else {
            Ok(false)
        }
    });
    let summary = match transformed {
        Ok(summary) => summary,
        Err(crate::bsa::TransformError::Callback(ModError::Cancelled))
            if callbacks.stop_requested() =>
        {
            return;
        }
        Err(crate::bsa::TransformError::Archive(error)) => {
            callbacks.failed_to_change_archive_version(archive_path, &ModError::Archive(error));
            return;
        }
        Err(crate::bsa::TransformError::Callback(error)) => {
            callbacks.failed_to_change_archive_version(archive_path, &error);
            return;
        }
    };

    if summary.file_size > settings.max_archive_size
        && callbacks.archive_too_large(archive_path, ArchiveTooLargeState::AfterProcessing)
            == ArchiveTooLargeAction::Skip
    {
        return;
    }
    if callbacks.stop_requested() {
        return;
    }

    if summary.files_changed || target_version != original_version {
        let output_path = output_archive_path(archive_path, &settings.archive_extension);
        if write_archive_atomically(&archive, &output_path).is_err() {
            callbacks.failed_to_write_archive(archive_path, &output_path);
            return;
        }
        if !paths_equivalent(archive_path, &output_path) {
            let _ = fs::remove_file(archive_path);
        }
    }
}

fn archive_relative_path(path: &[u8]) -> PathBuf {
    let path = make_valid_utf8(path);
    let separator = std::path::MAIN_SEPARATOR;
    PathBuf::from(
        path.replace('\\', &separator.to_string())
            .replace('/', &separator.to_string()),
    )
}

fn make_valid_utf8(bytes: &[u8]) -> String {
    let mut output = String::new();
    let mut remainder = bytes;
    while !remainder.is_empty() {
        match std::str::from_utf8(remainder) {
            Ok(valid) => {
                output.push_str(valid);
                break;
            }
            Err(error) => {
                let valid_len = error.valid_up_to();
                output.push_str(std::str::from_utf8(&remainder[..valid_len]).unwrap_or_default());
                output.push('_');
                let invalid_len = error.error_len().unwrap_or(remainder.len() - valid_len);
                remainder = &remainder[valid_len + invalid_len..];
            }
        }
    }
    output
}

fn output_archive_path(path: &Path, extension: &str) -> PathBuf {
    let mut output = path.to_path_buf();
    output.set_extension(extension.trim_start_matches('.'));
    output
}

fn append_temporary_suffix(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    path.with_file_name(name)
}

fn write_archive_atomically(archive: &Archive, path: &Path) -> Result<(), ModError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let temporary_path = append_temporary_suffix(path);
    let _ = fs::remove_file(&temporary_path);
    if let Err(error) = archive.write_to_path(&temporary_path) {
        let _ = fs::remove_file(&temporary_path);
        return Err(ModError::Archive(error));
    }

    match fs::rename(&temporary_path, path) {
        Ok(()) => Ok(()),
        Err(_error) if cfg!(windows) && path.exists() => {
            fs::remove_file(path)?;
            fs::rename(&temporary_path, path).map_err(ModError::Io)
        }
        Err(error) => {
            let _ = fs::remove_file(&temporary_path);
            Err(ModError::Io(error))
        }
    }
}

fn paths_equivalent(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    matches!(
        (fs::canonicalize(left), fs::canonicalize(right)),
        (Ok(left), Ok(right)) if left == right
    )
}

#[cfg(test)]
mod tests {
    use super::{ModManager, archive_relative_path, find_manager};
    use std::{fs, path::PathBuf};

    struct TempDirectory(PathBuf);

    impl Drop for TempDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn archive_paths_use_native_separators_and_repair_invalid_utf8() {
        assert_eq!(
            archive_relative_path(b"textures\\landscape\\ground.dds"),
            PathBuf::from("textures/landscape/ground.dds")
        );
        assert_eq!(
            archive_relative_path(b"meshes/\xFF.nif"),
            PathBuf::from("meshes/_.nif")
        );
    }

    #[test]
    fn manager_detection_obeys_marker_precedence() {
        let directory = TempDirectory(std::env::temp_dir().join(format!(
            "bethutil-mod-manager-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock after epoch")
                .as_nanos()
        )));
        fs::create_dir_all(&directory.0).expect("create temp directory");
        fs::create_dir(directory.0.join("__vortex_staging_folder")).expect("create Vortex marker");
        fs::write(directory.0.join("ForceProcess.cao"), b"").expect("create forced marker");
        assert_eq!(
            find_manager(&directory.0).unwrap(),
            ModManager::ManualForced
        );
    }
}
