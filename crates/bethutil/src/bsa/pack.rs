use std::{
    collections::VecDeque,
    error::Error,
    fmt, fs,
    path::{Path, PathBuf},
};

use super::{Archive, ArchiveEntry, ArchiveFile, ArchiveType, ArchiveVersion};

/// A predicate that decides whether a relative input path should be packed.
pub type PackFileFilter = Box<dyn Fn(&Path) -> bool + Send + Sync>;

#[derive(Clone, Debug)]
pub struct AllowedPath {
    /// File extension, including the leading dot (for example, `.nif`).
    pub extension: String,
    /// Top-level input directories in which this extension is allowed.
    pub directories: Vec<String>,
    /// TES4 archive type flags associated with the file extension.
    pub tes4_type_bits: u16,
}

/// Options controlling archive generation from a directory tree.
pub struct PackSettings {
    /// Directory whose selected files will be packed.
    pub input_dir: PathBuf,
    /// Archive version to write.
    pub version: ArchiveVersion,
    /// Approximate maximum uncompressed payload size for each archive.
    pub max_size: u64,
    /// Whether texture files should be emitted in a separate archive.
    pub has_texture_archive: bool,
    /// Whether compressible files should be compressed.
    pub compress: bool,
    /// Files to include in a standard archive.
    pub standard_files: Vec<AllowedPath>,
    /// Files to include in a texture archive.
    pub texture_files: Vec<AllowedPath>,
    /// Files to include without compressing them.
    pub incompressible_files: Vec<AllowedPath>,
    /// Optional filter receiving each path relative to `input_dir`.
    pub file_filter: Option<PackFileFilter>,
}

#[derive(Debug)]
/// Errors raised while scanning or packing input files.
pub enum PackError {
    Scan { path: PathBuf, message: String },
    Read { path: PathBuf, message: String },
    Compress { path: PathBuf, message: String },
}

impl fmt::Display for PackError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Scan { path, message } => {
                write!(formatter, "failed to scan {}: {message}", path.display())
            }
            Self::Read { path, message } => {
                write!(formatter, "failed to read {}: {message}", path.display())
            }
            Self::Compress { path, message } => {
                write!(
                    formatter,
                    "failed to compress {}: {message}",
                    path.display()
                )
            }
        }
    }
}

impl Error for PackError {}

#[derive(Clone, Debug, Default)]
/// Relative input paths selected for each archive type.
pub struct PackPreview {
    /// Files selected for a standard archive.
    pub standard_files: Vec<PathBuf>,
    /// Files selected for a texture archive.
    pub texture_files: Vec<PathBuf>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FileType {
    Standard,
    Texture,
    Incompressible,
}

struct PackFile {
    absolute_path: PathBuf,
    relative_path: PathBuf,
    size: u64,
    file_type: FileType,
    tes4_type_bits: u16,
}

/// Iterator that reads selected files and yields complete archives.
///
/// A file-read or compression error is yielded once and ends iteration.
pub struct Packer {
    settings: PackSettings,
    standard_files: VecDeque<PackFile>,
    texture_files: VecDeque<PackFile>,
    pending: Option<(ArchiveType, ArchiveEntry, u64)>,
    failed: bool,
}

fn extension(path: &Path) -> String {
    path.extension()
        .map(|extension| format!(".{}", extension.to_string_lossy().to_lowercase()))
        .unwrap_or_default()
}

fn classify_file(settings: &PackSettings, relative_path: &Path) -> Option<FileType> {
    let absolute_path = settings.input_dir.join(relative_path);
    if settings
        .standard_files
        .iter()
        .any(|allowed| allowed.check(&absolute_path, &settings.input_dir))
    {
        Some(FileType::Standard)
    } else if settings
        .texture_files
        .iter()
        .any(|allowed| allowed.check(&absolute_path, &settings.input_dir))
    {
        Some(FileType::Texture)
    } else if settings
        .incompressible_files
        .iter()
        .any(|allowed| allowed.check(&absolute_path, &settings.input_dir))
    {
        Some(FileType::Incompressible)
    } else {
        None
    }
}

fn tes4_type_for_extension(settings: &PackSettings, path: &Path) -> u16 {
    let extension = extension(path);
    settings
        .standard_files
        .iter()
        .chain(&settings.texture_files)
        .chain(&settings.incompressible_files)
        .find(|allowed| allowed.extension.eq_ignore_ascii_case(&extension))
        .map_or(0, |allowed| allowed.tes4_type_bits)
}

fn relative_archive_path(path: &Path) -> Vec<u8> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        path.as_os_str().as_bytes().to_vec()
    }
    #[cfg(windows)]
    {
        path.to_string_lossy().replace('\\', "/").into_bytes()
    }
}

fn walk_files(
    settings: &PackSettings,
    directory: &Path,
    output: &mut Vec<PackFile>,
) -> Result<(), PackError> {
    let entries = fs::read_dir(directory).map_err(|error| PackError::Scan {
        path: directory.to_path_buf(),
        message: error.to_string(),
    })?;
    for entry in entries {
        let entry = entry.map_err(|error| PackError::Scan {
            path: directory.to_path_buf(),
            message: error.to_string(),
        })?;
        let path = entry.path();
        let file_type = entry.file_type().map_err(|error| PackError::Scan {
            path: path.clone(),
            message: error.to_string(),
        })?;

        if file_type.is_dir() {
            walk_files(settings, &path, output)?;
            continue;
        }

        let metadata = entry.metadata().map_err(|error| PackError::Scan {
            path: path.clone(),
            message: error.to_string(),
        })?;
        if !metadata.is_file() || metadata.len() == 0 {
            continue;
        }

        let relative_path = path
            .strip_prefix(&settings.input_dir)
            .map_err(|error| PackError::Scan {
                path: path.clone(),
                message: error.to_string(),
            })?
            .to_path_buf();
        // Files at the root cannot be represented in the existing BSA packing policy.
        if relative_path.parent().is_none_or(Path::is_absolute)
            || relative_path.components().count() == 1
        {
            continue;
        }
        if settings
            .file_filter
            .as_ref()
            .is_some_and(|filter| !filter(&relative_path))
        {
            continue;
        }

        let Some(file_type) = classify_file(settings, &relative_path) else {
            continue;
        };

        output.push(PackFile {
            absolute_path: path.clone(),
            relative_path,
            size: metadata.len(),
            file_type,
            tes4_type_bits: tes4_type_for_extension(settings, &path),
        });
    }
    Ok(())
}

fn list_packable_files(
    settings: &PackSettings,
) -> Result<(Vec<PackFile>, Vec<PackFile>), PackError> {
    let mut files = Vec::new();
    walk_files(settings, &settings.input_dir, &mut files)?;
    files.sort_unstable_by_key(|file| std::cmp::Reverse(file.size));

    if !settings.has_texture_archive {
        return Ok((files, Vec::new()));
    }

    let mut standard = Vec::with_capacity(files.len());
    let mut texture = Vec::new();
    for file in files {
        if file.file_type == FileType::Texture {
            texture.push(file);
        } else {
            standard.push(file);
        }
    }
    Ok((standard, texture))
}

impl Packer {
    /// Scans the input directory and prepares an iterator of archives.
    ///
    /// # Errors
    /// Returns [`PackError::Scan`] when the input directory cannot be traversed.
    pub fn new(settings: PackSettings) -> Result<Self, PackError> {
        let (standard_files, texture_files) = list_packable_files(&settings)?;
        Ok(Self {
            settings,
            standard_files: standard_files.into(),
            texture_files: texture_files.into(),
            pending: None,
            failed: false,
        })
    }

    fn next_file(&mut self) -> Option<(ArchiveType, PackFile)> {
        if let Some(file) = self.standard_files.pop_front() {
            return Some((ArchiveType::Standard, file));
        }
        if let Some(file) = self.texture_files.pop_front() {
            return Some((ArchiveType::Textures, file));
        }
        None
    }

    fn prepare_file(
        &self,
        file: PackFile,
        archive_type: ArchiveType,
    ) -> Result<(ArchiveEntry, u64), PackError> {
        let mut data = ArchiveFile::new(self.settings.version, archive_type)
            .with_tes4_type_bits(file.tes4_type_bits);
        data.read_path(&file.absolute_path)
            .map_err(|message| PackError::Read {
                path: file.absolute_path.clone(),
                message,
            })?;

        let dx10_texture = matches!(
            self.settings.version,
            ArchiveVersion::Fo4 | ArchiveVersion::Starfield
        ) && archive_type == ArchiveType::Textures;
        let should_compress =
            (self.settings.compress && file.file_type != FileType::Incompressible) || dx10_texture;
        if should_compress {
            match data.compress() {
                Ok(false) if dx10_texture => {
                    return Err(PackError::Compress {
                        path: file.absolute_path,
                        message: "DX10 texture compression produced no output".to_owned(),
                    });
                }
                Err(error) => {
                    return Err(PackError::Compress {
                        path: file.absolute_path,
                        message: error.to_string(),
                    });
                }
                Ok(_) => {}
            }
        }

        let file_size = data.size().unwrap_or(0);
        Ok((
            ArchiveEntry::new(relative_archive_path(&file.relative_path), data),
            file_size,
        ))
    }

    fn next_archive(&mut self) -> Result<Option<Archive>, PackError> {
        let (archive_type, first_file, first_size) =
            if let Some((archive_type, entry, size)) = self.pending.take() {
                (archive_type, entry, size)
            } else {
                let Some((archive_type, file)) = self.next_file() else {
                    return Ok(None);
                };
                let (entry, size) = self.prepare_file(file, archive_type)?;
                (archive_type, entry, size)
            };

        let mut entries = vec![first_file];
        let mut total_size = first_size;
        while let Some((next_type, file)) = self.next_file() {
            if next_type != archive_type {
                let (entry, size) = self.prepare_file(file, next_type)?;
                self.pending = Some((next_type, entry, size));
                break;
            }
            let (entry, size) = self.prepare_file(file, next_type)?;
            if !entries.is_empty() && total_size.saturating_add(size) > self.settings.max_size {
                self.pending = Some((next_type, entry, size));
                break;
            }
            total_size = total_size.saturating_add(size);
            entries.push(entry);
        }

        Ok(Some(Archive::from_entries(
            self.settings.version,
            archive_type,
            entries,
        )))
    }
}

impl Iterator for Packer {
    type Item = Result<Archive, PackError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.failed {
            return None;
        }
        match self.next_archive() {
            Ok(Some(archive)) => Some(Ok(archive)),
            Ok(None) => None,
            Err(error) => {
                self.failed = true;
                Some(Err(error))
            }
        }
    }
}

impl std::iter::FusedIterator for Packer {}

/// Scans a pack input without reading file contents or compressing them.
///
/// # Errors
/// Returns [`PackError::Scan`] when the input directory cannot be traversed.
pub fn preview(settings: &PackSettings) -> Result<PackPreview, PackError> {
    let (standard_files, texture_files) = list_packable_files(settings)?;
    Ok(PackPreview {
        standard_files: standard_files
            .iter()
            .map(|file| file.relative_path.clone())
            .collect(),
        texture_files: texture_files
            .iter()
            .map(|file| file.relative_path.clone())
            .collect(),
    })
}
