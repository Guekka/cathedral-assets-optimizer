use std::{fs, io::Write, path::Path};

use ba2::{Reader, ReaderWithOptions, fo4, tes3, tes4};

use super::{ArchiveError, ArchiveType, ArchiveVersion};

#[derive(Clone)]
pub(crate) enum FileData {
    Tes3(tes3::File<'static>),
    Tes4(tes4::File<'static>),
    Fo4(fo4::File<'static>),
}

#[derive(Clone)]
pub struct ArchiveFile {
    pub(crate) version: ArchiveVersion,
    pub(crate) kind: ArchiveType,
    pub(crate) tes4_type_bits: u16,
    pub(crate) data: FileData,
}

impl ArchiveFile {
    /// Creates an empty archive file.
    #[must_use]
    pub fn new(version: ArchiveVersion, kind: ArchiveType) -> Self {
        let data = match version {
            ArchiveVersion::Tes3 => FileData::Tes3(tes3::File::new()),
            ArchiveVersion::Tes4
            | ArchiveVersion::Fo3
            | ArchiveVersion::Tes5
            | ArchiveVersion::Sse => FileData::Tes4(tes4::File::new()),
            ArchiveVersion::Fo4 | ArchiveVersion::Starfield => FileData::Fo4(fo4::File::new()),
        };
        Self {
            version,
            kind,
            tes4_type_bits: 0,
            data,
        }
    }

    /// Creates an archive file from uncompressed contents.
    ///
    /// # Errors
    /// Returns an error if the contents are invalid for the selected archive version.
    pub fn from_contents(
        version: ArchiveVersion,
        kind: ArchiveType,
        contents: &[u8],
    ) -> Result<Self, ArchiveError> {
        let mut file = Self::new(version, kind);
        file.replace_contents(contents)?;
        Ok(file)
    }

    /// Sets the TES4 file-type flags written with this file.
    #[must_use]
    pub const fn with_tes4_type_bits(mut self, bits: u16) -> Self {
        self.tes4_type_bits = bits;
        self
    }

    fn read_from<T>(&mut self, source: T) -> Result<(), String>
    where
        tes3::File<'static>: Reader<T, Item = tes3::File<'static>>,
        <tes3::File<'static> as Reader<T>>::Error: std::fmt::Display,
        tes4::File<'static>: ReaderWithOptions<T, Options = tes4::FileReadOptions>,
        <tes4::File<'static> as ReaderWithOptions<T>>::Error: std::fmt::Display,
        fo4::File<'static>: ReaderWithOptions<T, Options = fo4::FileReadOptions>,
        <fo4::File<'static> as ReaderWithOptions<T>>::Error: std::fmt::Display,
    {
        self.data = match self.version {
            ArchiveVersion::Tes3 => FileData::Tes3(
                <tes3::File<'static> as Reader<T>>::read(source)
                    .map_err(|error| error.to_string())?,
            ),
            ArchiveVersion::Tes4
            | ArchiveVersion::Fo3
            | ArchiveVersion::Tes5
            | ArchiveVersion::Sse => {
                let options = tes4::FileReadOptions::builder()
                    .version(tes4_version(self.version)?)
                    .build();
                FileData::Tes4(
                    <tes4::File<'static> as ReaderWithOptions<T>>::read(source, &options)
                        .map_err(|error| error.to_string())?,
                )
            }
            ArchiveVersion::Fo4 | ArchiveVersion::Starfield => {
                let options = fo4_read_options(self.version, self.kind);
                FileData::Fo4(
                    <fo4::File<'static> as ReaderWithOptions<T>>::read(source, &options)
                        .map_err(|error| error.to_string())?,
                )
            }
        };
        Ok(())
    }

    pub(crate) fn read_bytes(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.read_from(ba2::Copied(bytes))
    }

    pub(crate) fn read_path(&mut self, path: &Path) -> Result<(), String> {
        self.read_from(path)
    }

    #[must_use]
    pub fn size(&self) -> Option<u64> {
        match &self.data {
            FileData::Tes3(file) => u64::try_from(file.len()).ok(),
            FileData::Tes4(file) => file
                .decompressed_len()
                .unwrap_or_else(|| file.len())
                .try_into()
                .ok(),
            FileData::Fo4(file) => file.iter().try_fold(0_u64, |total, chunk| {
                let size = chunk.decompressed_len().unwrap_or_else(|| chunk.len());
                total.checked_add(u64::try_from(size).ok()?)
            }),
        }
    }

    #[must_use]
    pub fn is_compressed(&self) -> bool {
        match &self.data {
            FileData::Tes3(_) => false,
            FileData::Tes4(file) => file.is_compressed(),
            FileData::Fo4(file) => file.iter().any(fo4::Chunk::is_compressed),
        }
    }

    fn compress_inner(&mut self) -> Result<bool, String> {
        match &self.data {
            FileData::Tes3(_) => Ok(false),
            FileData::Tes4(file) => {
                let options = tes4::FileCompressionOptions::builder()
                    .version(tes4_version(self.version)?)
                    .build();
                let compressed = file.compress(&options).map_err(|error| error.to_string())?;
                self.data = FileData::Tes4(compressed);
                Ok(true)
            }
            FileData::Fo4(file) => {
                if file.is_empty() {
                    return Ok(false);
                }
                let options = fo4_chunk_options(self.version, self.kind);
                let mut compressed = file.clone();
                for chunk in compressed.iter_mut() {
                    *chunk = chunk
                        .compress(&options)
                        .map_err(|error| error.to_string())?;
                }
                self.data = FileData::Fo4(compressed);
                Ok(true)
            }
        }
    }

    fn write_to(&self, output: &mut impl Write) -> Result<(), String> {
        match &self.data {
            FileData::Tes3(file) => file.write(output).map_err(|error| error.to_string())?,
            FileData::Tes4(file) => {
                let options = tes4::FileCompressionOptions::builder()
                    .version(tes4_version(self.version)?)
                    .build();
                file.write(output, &options)
                    .map_err(|error| error.to_string())?;
            }
            FileData::Fo4(file) => {
                let options = fo4::FileWriteOptions::builder()
                    .compression_format(fo4_compression_format(self.version, self.kind))
                    .build();
                file.write(output, &options)
                    .map_err(|error| error.to_string())?;
            }
        }
        Ok(())
    }

    pub(crate) fn write_path(&self, path: &Path) -> Result<(), String> {
        let mut file = fs::File::create(path).map_err(|error| error.to_string())?;
        self.write_to(&mut file)
    }

    /// Compresses the file according to its archive version and type.
    ///
    /// # Errors
    /// Returns an error if the selected codec cannot compress the contents.
    pub fn compress(&mut self) -> Result<bool, ArchiveError> {
        self.compress_inner().map_err(ArchiveError::Compression)
    }

    /// Returns this entry's uncompressed file contents.
    ///
    /// # Errors
    /// Returns an error if the archive codec cannot decode or write the entry.
    pub fn contents(&self) -> Result<Vec<u8>, ArchiveError> {
        let mut bytes = Vec::new();
        self.write_to(&mut bytes).map_err(ArchiveError::Read)?;
        Ok(bytes)
    }

    /// Replaces the file contents with uncompressed bytes.
    ///
    /// # Errors
    /// Returns an error if the bytes cannot be represented by this archive version.
    pub fn replace_contents(&mut self, bytes: &[u8]) -> Result<(), ArchiveError> {
        self.read_bytes(bytes).map_err(ArchiveError::Read)
    }

    pub(crate) fn convert_version(&mut self, version: ArchiveVersion) -> Result<(), ArchiveError> {
        let was_compressed = self.is_compressed();
        let bytes = self.contents()?;
        let mut converted = Self::new(version, self.kind).with_tes4_type_bits(self.tes4_type_bits);
        converted.read_bytes(&bytes).map_err(ArchiveError::Read)?;
        if was_compressed {
            let _ = converted
                .compress_inner()
                .map_err(ArchiveError::Compression)?;
        }
        *self = converted;
        Ok(())
    }
}

pub(crate) fn tes4_version(version: ArchiveVersion) -> Result<tes4::Version, String> {
    match version {
        ArchiveVersion::Tes4 => Ok(tes4::Version::v103),
        ArchiveVersion::Fo3 | ArchiveVersion::Tes5 => Ok(tes4::Version::v104),
        ArchiveVersion::Sse => Ok(tes4::Version::v105),
        ArchiveVersion::Tes3 | ArchiveVersion::Fo4 | ArchiveVersion::Starfield => {
            Err("archive version is not supported by the TES4 format".to_owned())
        }
    }
}

pub(crate) fn fo4_version(version: ArchiveVersion) -> Result<fo4::Version, String> {
    match version {
        ArchiveVersion::Fo4 => Ok(fo4::Version::v8),
        ArchiveVersion::Starfield => Ok(fo4::Version::v3),
        ArchiveVersion::Tes3
        | ArchiveVersion::Tes4
        | ArchiveVersion::Fo3
        | ArchiveVersion::Tes5
        | ArchiveVersion::Sse => {
            Err("archive version is not supported by the BA2 format".to_owned())
        }
    }
}

pub(crate) fn fo4_format(archive_type: ArchiveType) -> fo4::Format {
    match archive_type {
        ArchiveType::Textures => fo4::Format::DX10,
        ArchiveType::Standard => fo4::Format::GNRL,
    }
}

pub(crate) fn fo4_compression_format(
    version: ArchiveVersion,
    archive_type: ArchiveType,
) -> fo4::CompressionFormat {
    if version == ArchiveVersion::Starfield && archive_type == ArchiveType::Textures {
        fo4::CompressionFormat::LZ4
    } else {
        fo4::CompressionFormat::Zip
    }
}

pub(crate) fn fo4_compression_level(version: ArchiveVersion) -> fo4::CompressionLevel {
    if version == ArchiveVersion::Starfield {
        fo4::CompressionLevel::SF
    } else {
        fo4::CompressionLevel::FO4
    }
}

pub(crate) fn fo4_read_options(
    version: ArchiveVersion,
    archive_type: ArchiveType,
) -> fo4::FileReadOptions {
    fo4::FileReadOptions::builder()
        .format(fo4_format(archive_type))
        .compression_format(fo4_compression_format(version, archive_type))
        .compression_level(fo4_compression_level(version))
        .build()
}

pub(crate) fn fo4_chunk_options(
    version: ArchiveVersion,
    archive_type: ArchiveType,
) -> fo4::ChunkCompressionOptions {
    fo4::ChunkCompressionOptions::builder()
        .compression_format(fo4_compression_format(version, archive_type))
        .compression_level(fo4_compression_level(version))
        .build()
}
