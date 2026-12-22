use std::{
    error::Error,
    fmt, fs, io,
    path::{Component, Path, PathBuf},
};

use super::{Archive, ArchiveError};

#[derive(Clone, Debug)]
/// Options controlling archive extraction.
pub struct UnpackSettings {
    /// Archive to extract.
    pub archive_path: PathBuf,
    /// Destination directory, or the archive's parent when omitted.
    pub extract_to_dir: Option<PathBuf>,
    /// Whether to remove the source archive after successful extraction.
    pub remove_archive: bool,
    /// Whether existing destination files should be replaced.
    pub overwrite_existing: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
/// Files an archive would extract or skip without changing the filesystem.
pub struct UnpackPreview {
    pub files_to_extract: Vec<PathBuf>,
    pub skipped_existing: Vec<PathBuf>,
    pub overwritten: Vec<PathBuf>,
    pub remove_archive: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
/// File-level result counts from archive extraction.
pub struct UnpackReport {
    pub extracted_files: usize,
    pub skipped_existing_files: usize,
    pub overwritten_files: usize,
    pub archive_removed: bool,
}

#[derive(Debug)]
/// Errors raised while extracting an archive.
pub enum UnpackError {
    ReadArchive { path: PathBuf, source: ArchiveError },
    UnsafePath(String),
    WriteFile { path: PathBuf, message: String },
    RemoveArchive { path: PathBuf, source: io::Error },
}

impl fmt::Display for UnpackError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReadArchive { path, source } => {
                write!(
                    formatter,
                    "failed to read archive {}: {source}",
                    path.display()
                )
            }
            Self::UnsafePath(path) => write!(formatter, "unsafe archive entry path: {path}"),
            Self::WriteFile { path, message } => {
                write!(
                    formatter,
                    "failed to write extracted file {}: {message}",
                    path.display()
                )
            }
            Self::RemoveArchive { path, source } => {
                write!(
                    formatter,
                    "failed to remove archive {}: {source}",
                    path.display()
                )
            }
        }
    }
}

impl Error for UnpackError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::ReadArchive { source, .. } => Some(source),
            Self::RemoveArchive { source, .. } => Some(source),
            Self::UnsafePath(_) | Self::WriteFile { .. } => None,
        }
    }
}

fn safe_member_path(path: &[u8]) -> Result<PathBuf, UnpackError> {
    let mut bytes = path.to_vec();
    bytes
        .iter_mut()
        .filter(|byte| **byte == b'\\')
        .for_each(|byte| *byte = b'/');

    let name = sanitize_utf8(&bytes);
    let display_name = String::from_utf8_lossy(&bytes).into_owned();
    if name.is_empty() {
        return Err(UnpackError::UnsafePath(display_name));
    }
    let path = PathBuf::from(name);
    if path.components().any(|component| {
        matches!(
            component,
            Component::Prefix(_) | Component::RootDir | Component::ParentDir | Component::CurDir
        )
    }) || (bytes.len() > 1 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
    {
        return Err(UnpackError::UnsafePath(display_name));
    }
    Ok(path)
}

fn sanitize_utf8(bytes: &[u8]) -> String {
    let mut result = String::with_capacity(bytes.len());
    let mut remaining = bytes;
    while !remaining.is_empty() {
        match std::str::from_utf8(remaining) {
            Ok(valid) => {
                result.push_str(valid);
                break;
            }
            Err(error) => {
                let valid_len = error.valid_up_to();
                result.push_str(
                    std::str::from_utf8(&remaining[..valid_len])
                        .expect("valid_up_to identifies a valid UTF-8 prefix"),
                );
                result.push('_');
                let invalid_len = error.error_len().unwrap_or(1);
                remaining = &remaining[(valid_len + invalid_len).min(remaining.len())..];
            }
        }
    }
    result
}

fn write_error(path: &Path, error: impl std::fmt::Display) -> UnpackError {
    UnpackError::WriteFile {
        path: path.to_path_buf(),
        message: error.to_string(),
    }
}

fn create_parent_dirs(root: &Path, relative: &Path) -> Result<PathBuf, UnpackError> {
    fs::create_dir_all(root).map_err(|error| write_error(root, error))?;
    let root = fs::canonicalize(root).map_err(|error| write_error(root, error))?;
    let mut parent = root.clone();

    if let Some(relative_parent) = relative.parent() {
        for component in relative_parent.components() {
            let Component::Normal(name) = component else {
                return Err(UnpackError::UnsafePath(
                    relative_parent.display().to_string(),
                ));
            };
            parent.push(name);
            match fs::symlink_metadata(&parent) {
                Ok(metadata) if metadata.file_type().is_symlink() => {
                    return Err(write_error(&parent, "parent directory is a symbolic link"));
                }
                Ok(metadata) if metadata.is_dir() => {}
                Ok(_) => return Err(write_error(&parent, "parent component is not a directory")),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    fs::create_dir(&parent).map_err(|error| write_error(&parent, error))?;
                }
                Err(error) => return Err(write_error(&parent, error)),
            }
        }
    }

    Ok(root.join(relative))
}

fn existing_destination(root: &Path, relative: &Path) -> Result<Option<PathBuf>, UnpackError> {
    match fs::symlink_metadata(root) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(write_error(root, error)),
        Ok(_) => {}
    }
    let root = fs::canonicalize(root).map_err(|error| write_error(root, error))?;
    let mut parent = root.clone();
    if let Some(relative_parent) = relative.parent() {
        for component in relative_parent.components() {
            let Component::Normal(name) = component else {
                return Err(UnpackError::UnsafePath(
                    relative_parent.display().to_string(),
                ));
            };
            parent.push(name);
            match fs::symlink_metadata(&parent) {
                Ok(metadata) if metadata.file_type().is_symlink() => {
                    return Err(write_error(&parent, "parent directory is a symbolic link"));
                }
                Ok(metadata) if metadata.is_dir() => {}
                Ok(_) => return Err(write_error(&parent, "parent component is not a directory")),
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(write_error(&parent, error)),
            }
        }
    }

    let destination = root.join(relative);
    match fs::symlink_metadata(&destination) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            Err(write_error(&destination, "destination is a symbolic link"))
        }
        Ok(_) => Ok(Some(destination)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(write_error(&destination, error)),
    }
}

/// Extracts an archive using its stored entry paths.
///
/// # Errors
/// Returns an error if the archive cannot be read, an entry is unsafe or cannot
/// be written, or the source archive cannot be removed when requested.
pub fn preview_unpack(settings: &UnpackSettings) -> Result<UnpackPreview, UnpackError> {
    let archive =
        Archive::open(&settings.archive_path).map_err(|source| UnpackError::ReadArchive {
            path: settings.archive_path.clone(),
            source,
        })?;
    let default_root = settings
        .archive_path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let root = settings.extract_to_dir.as_deref().unwrap_or(default_root);
    let mut preview = UnpackPreview {
        remove_archive: settings.remove_archive,
        ..UnpackPreview::default()
    };

    for entry in archive.entries() {
        let relative = safe_member_path(entry.path())?;
        match existing_destination(root, &relative)? {
            Some(path) if !settings.overwrite_existing => preview.skipped_existing.push(path),
            Some(path) => preview.overwritten.push(path),
            None => preview.files_to_extract.push(relative),
        }
    }
    Ok(preview)
}

/// Extracts an archive using its stored entry paths.
///
/// # Errors
/// Returns [`UnpackError`] if the archive cannot be read, a member path is unsafe or cannot be
/// written, or the source archive cannot be removed when requested.
pub fn unpack(settings: UnpackSettings) -> Result<(), UnpackError> {
    unpack_with_report(settings).map(|_| ())
}

/// Extracts an archive and reports files written, preserved, or overwritten.
///
/// # Errors
/// Returns [`UnpackError`] if the archive cannot be read, a member path is unsafe or cannot be
/// written, or the source archive cannot be removed when requested.
pub fn unpack_with_report(settings: UnpackSettings) -> Result<UnpackReport, UnpackError> {
    let archive =
        Archive::open(&settings.archive_path).map_err(|source| UnpackError::ReadArchive {
            path: settings.archive_path.clone(),
            source,
        })?;
    let default_root = settings
        .archive_path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let root = settings.extract_to_dir.as_deref().unwrap_or(default_root);
    let mut report = UnpackReport::default();

    for entry in archive.entries() {
        let relative = safe_member_path(entry.path())?;
        let destination = create_parent_dirs(root, &relative)?;
        match fs::symlink_metadata(&destination) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(write_error(&destination, "destination is a symbolic link"));
            }
            Ok(_) if !settings.overwrite_existing => {
                report.skipped_existing_files += 1;
                continue;
            }
            Ok(_) => report.overwritten_files += 1,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(write_error(&destination, error)),
        }
        entry
            .file()
            .write_path(&destination)
            .map_err(|message| write_error(&destination, message))?;
        report.extracted_files += 1;
    }

    drop(archive);
    if settings.remove_archive {
        fs::remove_file(&settings.archive_path).map_err(|source| UnpackError::RemoveArchive {
            path: settings.archive_path,
            source,
        })?;
        report.archive_removed = true;
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_paths_reject_root_escape() {
        for path in [
            b"../outside.txt".as_slice(),
            b"/absolute.txt",
            b"dir/../../outside",
        ] {
            assert!(safe_member_path(path).is_err());
        }
    }

    #[test]
    fn invalid_utf8_is_replaced_without_losing_valid_suffix() {
        assert_eq!(sanitize_utf8(b"mesh/\xffname.nif"), "mesh/_name.nif");
    }
}
