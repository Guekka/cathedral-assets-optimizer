use std::{error::Error, fmt, io::Cursor};

use crate::Game;
use nifly::{
    NifFile,
    file::{NifVersion, OptimizeOptions, SaveOptions},
    geometry::NiShape,
};

mod settings;

pub use settings::{OptimizationSteps, Settings, compute_optimization_steps};

/// A loaded NIF file, owned by Rust.
#[derive(Clone)]
pub struct NifMesh {
    file: NifFile,
}

/// An error from loading, saving, or converting a NIF file.
#[derive(Debug)]
pub enum NifError {
    Nifly(nifly::Error),
    UnsupportedConversion(Game),
}

impl fmt::Display for NifError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Nifly(error) => fmt::Display::fmt(error, formatter),
            Self::UnsupportedConversion(_) => formatter
                .write_str("NIF conversion is only supported between Skyrim LE and Skyrim SE"),
        }
    }
}

impl Error for NifError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Nifly(error) => Some(error),
            Self::UnsupportedConversion(_) => None,
        }
    }
}

impl From<nifly::Error> for NifError {
    fn from(error: nifly::Error) -> Self {
        Self::Nifly(error)
    }
}

impl NifMesh {
    /// Loads a NIF from bytes.
    ///
    /// # Errors
    /// Returns an error when the input is not a supported NIF file.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, NifError> {
        Ok(Self {
            file: NifFile::load(Cursor::new(bytes), None)?,
        })
    }

    /// Serializes the file without optimizing its geometry, matching Bethutil's save behavior.
    ///
    /// # Errors
    /// Returns an error if nifly cannot serialize the mesh.
    pub fn to_bytes(&mut self) -> Result<Vec<u8>, NifError> {
        Ok(self.file.to_bytes(Some(SaveOptions {
            optimize: false,
            sort_blocks: true,
        }))?)
    }

    /// Whether all shapes can be used by Skyrim Special Edition.
    #[must_use]
    pub fn is_sse_compatible(&self) -> bool {
        self.file.is_all_sse_compatible()
    }

    /// Converts between Skyrim LE and Skyrim SE. Other target games are unsupported.
    ///
    /// # Errors
    /// Returns an error if the requested game is unsupported or the mesh cannot be converted.
    pub fn convert(&mut self, target: Game, headpart: bool) -> Result<(), NifError> {
        self.convert_if_applicable(target, headpart).map(|_| ())
    }

    /// Converts between Skyrim LE and Skyrim SE and reports whether the NIF was applicable.
    ///
    /// # Errors
    /// Returns an error if the requested game is unsupported or the mesh cannot be converted.
    pub fn convert_if_applicable(
        &mut self,
        target: Game,
        headpart: bool,
    ) -> Result<bool, NifError> {
        let version = match target {
            Game::Sle => NifVersion::SKYRIM,
            Game::Sse => NifVersion::SKYRIM_SE,
            _ => return Err(NifError::UnsupportedConversion(target)),
        };

        let report = self.file.optimize_for(
            version,
            Some(OptimizeOptions {
                head_parts: headpart,
                remove_parallax: false,
                ..OptimizeOptions::default()
            }),
        );
        Ok(report.is_some())
    }

    /// Rewrites referenced `.tga` texture paths to `.dds`, case-insensitively.
    pub fn rename_referenced_textures(&mut self) {
        let shape_indices: Vec<_> = self.file.shapes().indices().collect();
        for index in shape_indices {
            let replacements = {
                let Some(shape) = self.file.view::<NiShape>(index) else {
                    continue;
                };

                // Legacy texturing slots are sparse, so a lone decal can occupy slot 9 even
                // when the shape has only one referenced path. Texture sets can be longer.
                let slot_count = shape.texture_paths().len().max(10);
                (0..slot_count)
                    .filter_map(|slot| {
                        let (_, path) = shape.texture_slot(slot)?;
                        rename_tga_suffix(path.as_ref()).map(|path| (slot, path))
                    })
                    .collect::<Vec<_>>()
            };

            if replacements.is_empty() {
                continue;
            }
            let Some(mut shape) = self.file.edit::<NiShape>(index) else {
                continue;
            };
            for (slot, path) in replacements {
                shape.set_texture_slot(slot, path);
            }
        }
    }

    /// Updates shape bounds and removes unreferenced blocks.
    pub fn optimize(&mut self) {
        self.file.optimize();
    }
}

fn rename_tga_suffix(path: &[u8]) -> Option<Vec<u8>> {
    let suffix = path.get(path.len().checked_sub(4)?..)?;
    if !suffix.eq_ignore_ascii_case(b".tga") {
        return None;
    }

    let mut renamed = path.to_vec();
    let suffix_start = renamed.len() - 4;
    renamed[suffix_start..].copy_from_slice(b".dds");
    Some(renamed)
}

#[cfg(test)]
mod tests {
    use super::rename_tga_suffix;

    #[test]
    fn renames_tga_suffix_case_insensitively() {
        assert_eq!(
            rename_tga_suffix(b"textures\\armor\\body.TGA"),
            Some(b"textures\\armor\\body.dds".to_vec())
        );
        assert_eq!(rename_tga_suffix(b"body.dds"), None);
        assert_eq!(rename_tga_suffix(b".tga"), Some(b".dds".to_vec()));
        assert_eq!(rename_tga_suffix(b"tga"), None);
    }
}
