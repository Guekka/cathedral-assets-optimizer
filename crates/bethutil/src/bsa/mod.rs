//! Rust-owned readers, writers, and policy for Bethesda BSA and BA2 archives.
//!
//! Archive paths are exposed as bytes so names that are not valid UTF-8 are
//! preserved. File contents are decoded lazily through [`ArchiveFile::contents`].
//!
//! ```no_run
//! use bethutil::bsa::{Archive, ArchiveFile, ArchiveType, ArchiveVersion};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let mut archive = Archive::new(ArchiveVersion::Sse, ArchiveType::Standard);
//! let file = ArchiveFile::from_contents(
//!     ArchiveVersion::Sse,
//!     ArchiveType::Standard,
//!     b"model data",
//! )?;
//! archive.insert("meshes/model.nif", file)?;
//! archive.write_to_path("example.bsa")?;
//! # Ok(())
//! # }
//! ```

mod archive;
mod file;
mod pack;
mod plugin;
mod settings;
mod unpack;

pub use archive::{
    Archive, ArchiveEntry, ArchiveError, ArchiveType, ArchiveVersion, TransformError,
    TransformSummary,
};
pub use file::ArchiveFile;
pub use pack::{
    AllowedPath, PackError, PackFileFilter, PackPreview, PackSettings, Packer, preview,
};
pub use plugin::{
    clean_dummy_plugins, find_archive_name, list_archives, list_plugins, make_dummy_plugins,
    plugins_loading_archive, remake_dummy_plugins,
};
pub use settings::{
    BsaSettings, FileType, PluginLoadingMode, Settings, TES4_TYPE_FONTS, TES4_TYPE_MENUS,
    TES4_TYPE_MESHES, TES4_TYPE_MISC, TES4_TYPE_SHADERS, TES4_TYPE_SOUNDS, TES4_TYPE_TEXTURES,
    TES4_TYPE_TREES, TES4_TYPE_VOICES, archive_extension_matches, archive_type_for_filetype,
    get_filetype, get_tes4_archive_type,
};
pub use unpack::{
    UnpackError, UnpackPreview, UnpackReport, UnpackSettings, preview_unpack, unpack,
    unpack_with_report,
};

#[cfg(test)]
mod tests;
