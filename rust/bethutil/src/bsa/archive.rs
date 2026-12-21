use std::{collections::BTreeMap, convert::Infallible, error::Error, fmt, fs, path::Path};

use ba2::{ByteSlice as _, Reader, fo4, tes3, tes4};

/// A Bethesda archive format generation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArchiveVersion {
    Tes3,
    Tes4,
    Fo3,
    Tes5,
    Sse,
    Fo4,
    Starfield,
}

/// The archive's file organization.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArchiveType {
    Textures,
    Standard,
}

pub(crate) use super::file::{
    ArchiveFile, FileData, fo4_compression_format, fo4_format, fo4_version, tes4_version,
};

/// A file stored in an archive, addressed by its original path bytes.
pub struct ArchiveEntry {
    pub(crate) path: Vec<u8>,
    pub(crate) file: ArchiveFile,
}

impl ArchiveEntry {
    pub(crate) fn new(path: Vec<u8>, file: ArchiveFile) -> Self {
        Self { path, file }
    }

    /// Returns the virtual path bytes stored in the archive.
    #[must_use]
    pub fn path(&self) -> &[u8] {
        &self.path
    }

    /// Returns this entry's file data.
    #[must_use]
    pub fn file(&self) -> &ArchiveFile {
        &self.file
    }

    /// Returns mutable access to this entry's file data.
    #[must_use]
    pub fn file_mut(&mut self) -> &mut ArchiveFile {
        &mut self.file
    }
}

/// A parsed or newly constructed BSA or BA2 archive.
pub struct Archive {
    pub(crate) version: ArchiveVersion,
    pub(crate) kind: ArchiveType,
    pub(crate) entries: Vec<ArchiveEntry>,
}

/// Errors raised while reading, constructing, writing, or transforming archives.
#[derive(Debug)]
pub enum ArchiveError {
    UnknownFormat,
    Malformed,
    Unsupported,
    Read(String),
    Compression(String),
    Write(String),
    FormatMismatch,
    DuplicatePath,
}

impl fmt::Display for ArchiveError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownFormat => formatter.write_str("unknown archive format"),
            Self::Malformed => formatter.write_str("malformed archive"),
            Self::Unsupported => formatter.write_str("unsupported archive format or codec"),
            Self::Read(message) => write!(formatter, "archive read failed: {message}"),
            Self::Compression(message) => {
                write!(formatter, "archive compression failed: {message}")
            }
            Self::Write(message) => write!(formatter, "archive write failed: {message}"),
            Self::FormatMismatch => formatter.write_str("archive and file formats do not match"),
            Self::DuplicatePath => formatter.write_str("archive contains a duplicate path"),
        }
    }
}

impl Error for ArchiveError {}

/// Summary of the changes made by [`Archive::transform_files`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TransformSummary {
    pub files_changed: bool,
    pub file_size: u64,
    pub version: ArchiveVersion,
}

/// Separates archive codec errors from errors returned by a transform callback.
#[derive(Debug)]
pub enum TransformError<E> {
    Archive(ArchiveError),
    Callback(E),
}

impl<E> From<ArchiveError> for TransformError<E> {
    fn from(error: ArchiveError) -> Self {
        Self::Archive(error)
    }
}

impl<E> fmt::Display for TransformError<E> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Archive(error) => fmt::Display::fmt(error, formatter),
            Self::Callback(_) => formatter.write_str("file transformation failed"),
        }
    }
}

impl<E: Error + 'static> Error for TransformError<E> {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Archive(error) => Some(error),
            Self::Callback(error) => Some(error),
        }
    }
}

impl Archive {
    /// Creates an empty archive.
    #[must_use]
    pub fn new(version: ArchiveVersion, archive_type: ArchiveType) -> Self {
        Self {
            version,
            kind: archive_type,
            entries: Vec::new(),
        }
    }

    /// Adds a file under its virtual archive path.
    ///
    /// # Errors
    /// Returns an error if the file format differs from the archive or if its path duplicates
    /// an existing entry.
    pub fn insert(
        &mut self,
        path: impl AsRef<[u8]>,
        file: ArchiveFile,
    ) -> Result<(), ArchiveError> {
        let path = path.as_ref();
        let archive_type_matters = matches!(
            self.version,
            ArchiveVersion::Fo4 | ArchiveVersion::Starfield
        );
        if file.version != self.version || (archive_type_matters && file.kind != self.kind) {
            return Err(ArchiveError::FormatMismatch);
        }
        if self.entries.iter().any(|entry| entry.path == path) {
            return Err(ArchiveError::DuplicatePath);
        }
        self.entries.push(ArchiveEntry::new(path.to_vec(), file));
        Ok(())
    }

    pub(crate) fn from_entries(
        version: ArchiveVersion,
        archive_type: ArchiveType,
        entries: Vec<ArchiveEntry>,
    ) -> Self {
        Self {
            version,
            kind: archive_type,
            entries,
        }
    }

    #[must_use]
    pub const fn version(&self) -> ArchiveVersion {
        self.version
    }

    #[must_use]
    pub const fn archive_type(&self) -> ArchiveType {
        self.kind
    }

    /// Returns the archive entries in their stored order.
    #[must_use]
    pub fn entries(&self) -> &[ArchiveEntry] {
        &self.entries
    }

    /// Iterates over each file's archive path without converting its encoding.
    pub fn files(&self) -> impl ExactSizeIterator<Item = &[u8]> {
        self.entries.iter().map(ArchiveEntry::path)
    }

    /// Returns the sum of all uncompressed entry sizes, or `None` if it overflows.
    #[must_use]
    pub fn file_size(&self) -> Option<u64> {
        self.entries
            .iter()
            .try_fold(0_u64, |total, entry| total.checked_add(entry.file.size()?))
    }

    /// Opens a BSA or BA2 archive from disk.
    ///
    /// # Errors
    /// Returns an error if the path cannot be read, the data is malformed, the
    /// format is unknown, or the archive uses an unsupported codec.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, ArchiveError> {
        open_archive(path.as_ref())
    }

    /// Writes the archive to disk.
    ///
    /// # Errors
    /// Returns an error if the archive cannot be serialized or the output cannot be written.
    pub fn write_to_path(&self, path: impl AsRef<Path>) -> Result<(), ArchiveError> {
        write_archive(self, path.as_ref()).map_err(ArchiveError::Write)
    }

    /// Converts the archive and its entries to another format version.
    ///
    /// # Errors
    /// Returns an error if any entry cannot be decoded or converted.
    pub fn set_version(&mut self, version: ArchiveVersion) -> Result<bool, ArchiveError> {
        match self.transform_files(version, |_| Ok::<_, Infallible>(false)) {
            Ok(summary) => Ok(summary.files_changed),
            Err(TransformError::Archive(error)) => Err(error),
            Err(TransformError::Callback(never)) => match never {},
        }
    }

    /// Transforms each entry, then converts the archive to `target_version`.
    /// The callback runs once per entry in order and returns `true` when it
    /// changes that entry. Changes made before an error are retained.
    ///
    /// # Errors
    /// Returns [`TransformError::Callback`] if the callback fails or
    /// [`TransformError::Archive`] if an archive codec fails.
    pub fn transform_files<F, E>(
        &mut self,
        target_version: ArchiveVersion,
        mut transform: F,
    ) -> Result<TransformSummary, TransformError<E>>
    where
        F: FnMut(&mut ArchiveEntry) -> Result<bool, E>,
    {
        let mut files_changed = false;
        for entry in &mut self.entries {
            if transform(entry).map_err(TransformError::Callback)? {
                files_changed = true;
            }
        }

        if self.version != target_version {
            let converted_files = self
                .entries
                .iter()
                .map(|entry| {
                    let mut file = entry.file.clone();
                    file.convert_version(target_version)?;
                    Ok(file)
                })
                .collect::<Result<Vec<_>, ArchiveError>>()?;
            for (entry, file) in self.entries.iter_mut().zip(converted_files) {
                entry.file = file;
            }
            self.version = target_version;
            files_changed = true;
        }

        let file_size = self
            .file_size()
            .ok_or_else(|| ArchiveError::Read("archive file size overflow".to_owned()))?;
        Ok(TransformSummary {
            files_changed,
            file_size,
            version: self.version,
        })
    }
}

fn open_archive(path: &Path) -> Result<Archive, ArchiveError> {
    let mut source = fs::File::open(path).map_err(|error| ArchiveError::Read(error.to_string()))?;
    let format = ba2::guess_format(&mut source).ok_or(ArchiveError::UnknownFormat)?;

    let mut archive = match format {
        ba2::FileFormat::TES3 => read_tes3_archive(&source)?,
        ba2::FileFormat::TES4 => read_tes4_archive(&source)?,
        ba2::FileFormat::FO4 => read_ba2_archive(&source)?,
    };

    let is_tes4 = matches!(
        archive.version,
        ArchiveVersion::Tes4 | ArchiveVersion::Fo3 | ArchiveVersion::Tes5 | ArchiveVersion::Sse
    );
    if is_tes4
        && path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().ends_with(" - Textures.bsa"))
    {
        archive.kind = ArchiveType::Textures;
        for entry in &mut archive.entries {
            entry.file.kind = ArchiveType::Textures;
        }
    }
    Ok(archive)
}

fn read_tes3_archive(source: &fs::File) -> Result<Archive, ArchiveError> {
    let archive = tes3::Archive::read(source).map_err(|_| ArchiveError::Malformed)?;
    let entries = archive
        .into_iter()
        .map(|(key, file)| {
            ArchiveEntry::new(
                key.name().as_bytes().to_vec(),
                ArchiveFile {
                    version: ArchiveVersion::Tes3,
                    kind: ArchiveType::Standard,
                    tes4_type_bits: 0,
                    data: FileData::Tes3(file),
                },
            )
        })
        .collect();
    Ok(Archive::from_entries(
        ArchiveVersion::Tes3,
        ArchiveType::Standard,
        entries,
    ))
}

fn read_tes4_archive(source: &fs::File) -> Result<Archive, ArchiveError> {
    let (archive, options) = tes4::Archive::read(source).map_err(|_| ArchiveError::Malformed)?;
    if options.flags().xbox_compressed() {
        return Err(ArchiveError::Unsupported);
    }
    let version = match options.version() {
        tes4::Version::v103 => ArchiveVersion::Tes4,
        tes4::Version::v104 => ArchiveVersion::Fo3,
        tes4::Version::v105 => ArchiveVersion::Sse,
    };
    let mut entries = Vec::new();
    for (directory_key, directory) in archive {
        for (file_key, file) in directory {
            entries.push(ArchiveEntry::new(
                tes4_archive_path(directory_key.name().as_bytes(), file_key.name().as_bytes()),
                ArchiveFile {
                    version,
                    kind: ArchiveType::Standard,
                    tes4_type_bits: 0,
                    data: FileData::Tes4(file),
                },
            ));
        }
    }
    Ok(Archive::from_entries(
        version,
        ArchiveType::Standard,
        entries,
    ))
}

fn read_ba2_archive(source: &fs::File) -> Result<Archive, ArchiveError> {
    let (archive, options) = fo4::Archive::read(source).map_err(|_| ArchiveError::Malformed)?;
    if options.format() == fo4::Format::GNMF {
        return Err(ArchiveError::Unsupported);
    }
    let version = match options.version() {
        fo4::Version::v1 | fo4::Version::v7 | fo4::Version::v8 => ArchiveVersion::Fo4,
        fo4::Version::v2 | fo4::Version::v3 => ArchiveVersion::Starfield,
    };
    let archive_type = if options.format() == fo4::Format::DX10 {
        ArchiveType::Textures
    } else {
        ArchiveType::Standard
    };
    let entries = archive
        .into_iter()
        .map(|(key, file)| {
            ArchiveEntry::new(
                key.name().as_bytes().to_vec(),
                ArchiveFile {
                    version,
                    kind: archive_type,
                    tes4_type_bits: 0,
                    data: FileData::Fo4(file),
                },
            )
        })
        .collect();
    Ok(Archive::from_entries(version, archive_type, entries))
}

fn write_archive(archive: &Archive, path: &Path) -> Result<(), String> {
    let mut entries = ArchiveEntries::new();
    for entry in &archive.entries {
        if entries.insert(entry.path.as_slice(), &entry.file).is_some() {
            return Err("duplicate archive path".to_owned());
        }
    }
    if entries.is_empty() {
        return Err("cannot write an empty archive".to_owned());
    }

    let mut output = fs::File::create(path).map_err(|error| error.to_string())?;
    match archive.version {
        ArchiveVersion::Tes3 => write_tes3_archive(&entries, &mut output),
        ArchiveVersion::Tes4 | ArchiveVersion::Fo3 | ArchiveVersion::Tes5 | ArchiveVersion::Sse => {
            write_tes4_archive(archive, &entries, &mut output)
        }
        ArchiveVersion::Fo4 | ArchiveVersion::Starfield => {
            write_ba2_archive(archive, &entries, &mut output)
        }
    }
}

type ArchiveEntries<'a> = BTreeMap<&'a [u8], &'a ArchiveFile>;

fn write_tes3_archive(entries: &ArchiveEntries<'_>, output: &mut fs::File) -> Result<(), String> {
    let mut archive = tes3::Archive::new();
    for (path, file) in entries {
        let FileData::Tes3(data) = &file.data else {
            return Err("TES3 archive contains a file from another format".to_owned());
        };
        if archive
            .insert(tes3::ArchiveKey::from(path.to_vec()), data.clone())
            .is_some()
        {
            return Err("multiple archive paths resolve to the same TES3 key".to_owned());
        }
    }
    archive.write(output).map_err(|error| error.to_string())
}

fn write_tes4_archive(
    source: &Archive,
    entries: &ArchiveEntries<'_>,
    output: &mut fs::File,
) -> Result<(), String> {
    let version = tes4_version(source.version)?;
    let mut archive = tes4::Archive::new();
    let mut types = tes4::ArchiveTypes::empty();
    for (path, file) in entries {
        let FileData::Tes4(data) = &file.data else {
            return Err("TES4 archive contains a file from another format".to_owned());
        };
        let (directory_name, file_name) = split_tes4_path(path);
        let directory_key = tes4::ArchiveKey::from(directory_name);
        let file_key = tes4::DirectoryKey::from(file_name);
        let directory = if let Some(directory) = archive.get_mut(&directory_key) {
            directory
        } else {
            if archive
                .insert(directory_key.clone(), tes4::Directory::new())
                .is_some()
            {
                return Err("multiple archive paths resolve to the same TES4 directory".to_owned());
            }
            archive
                .get_mut(&directory_key)
                .ok_or_else(|| "failed to create TES4 directory".to_owned())?
        };
        if directory.insert(file_key, data.clone()).is_some() {
            return Err("multiple archive paths resolve to the same TES4 file".to_owned());
        }
        types |= tes4::ArchiveTypes::from_bits_retain(file.tes4_type_bits);
    }

    let mut flags = tes4::ArchiveFlags::DIRECTORY_STRINGS | tes4::ArchiveFlags::FILE_STRINGS;
    if types.meshes() {
        flags |= tes4::ArchiveFlags::RETAIN_STRINGS_DURING_STARTUP;
    }
    if types.textures() {
        flags |= tes4::ArchiveFlags::EMBEDDED_FILE_NAMES;
    }
    if types.sounds() {
        flags |= tes4::ArchiveFlags::RETAIN_FILE_NAMES;
    }

    let options = tes4::ArchiveOptions::builder()
        .flags(flags)
        .types(types)
        .version(version)
        .build();
    archive
        .write(output, &options)
        .map_err(|error| error.to_string())
}

fn write_ba2_archive(
    source: &Archive,
    entries: &ArchiveEntries<'_>,
    output: &mut fs::File,
) -> Result<(), String> {
    let version = fo4_version(source.version)?;
    let format = fo4_format(source.kind);
    let compression_format = fo4_compression_format(source.version, source.kind);
    let mut archive = fo4::Archive::new();
    for (path, file) in entries {
        let FileData::Fo4(data) = &file.data else {
            return Err("BA2 archive contains a file from another format".to_owned());
        };
        if archive
            .insert(fo4::ArchiveKey::from(path.to_vec()), data.clone())
            .is_some()
        {
            return Err("multiple archive paths resolve to the same BA2 key".to_owned());
        }
    }
    let options = fo4::ArchiveOptions::builder()
        .compression_format(compression_format)
        .format(format)
        .strings(true)
        .version(version)
        .build();
    archive
        .write(output, &options)
        .map_err(|error| error.to_string())
}

pub(crate) fn split_tes4_path(path: &[u8]) -> (&[u8], &[u8]) {
    let split = path.iter().rposition(|byte| matches!(byte, b'/' | b'\\'));
    match split {
        Some(index) => (&path[..index], &path[index + 1..]),
        None => (&[], path),
    }
}

fn tes4_archive_path(directory: &[u8], name: &[u8]) -> Vec<u8> {
    let mut path =
        Vec::with_capacity(directory.len() + name.len() + usize::from(!directory.is_empty()));
    if !directory.is_empty() {
        path.extend_from_slice(directory);
        path.push(b'/');
    }
    path.extend_from_slice(name);
    path
}
