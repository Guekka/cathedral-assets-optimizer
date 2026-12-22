use std::{fmt, path::Path};

/// Root prefix used by texture asset paths.
pub const TEXTURES_PREFIX: &str = "textures/";

/// A normalized, case-insensitive path key relative to a caller-provided prefix.
///
/// The prefix must be a single path component, optionally surrounded by `/`.
/// The first path component equal to the normalized prefix and everything
/// before it are removed. If the prefix is absent, the full normalized path is
/// kept. The function does not access the filesystem or resolve dot and
/// dot-dot components.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NormalizedPath(String);

impl NormalizedPath {
    /// Creates a normalized path key using `prefix` as the asset root.
    pub fn new(path: impl AsRef<Path>, prefix: impl AsRef<Path>) -> Self {
        let path = normalize(path.as_ref());
        let prefix = normalize(prefix.as_ref());
        let prefix = prefix.trim_matches('/');
        debug_assert!(!prefix.contains('/'), "prefix must be a single component");

        let mut components = path.split('/');
        if !prefix.is_empty() && components.any(|component| component == prefix) {
            return Self(components.collect::<Vec<_>>().join("/"));
        }

        Self(path)
    }

    /// Returns the normalized path text using `/` separators.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for NormalizedPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

fn normalize(path: &Path) -> String {
    let path = path.to_string_lossy();
    path.trim_matches(|character: char| character.is_whitespace() || character == '\0')
        .replace('\\', "/")
        .to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix_matches_a_complete_path_component() {
        assert_eq!(
            NormalizedPath::new("mods/textures/land/rock.dds", TEXTURES_PREFIX).as_str(),
            "land/rock.dds"
        );
        assert_eq!(
            NormalizedPath::new("mods/nottextures/land/rock.dds", TEXTURES_PREFIX).as_str(),
            "mods/nottextures/land/rock.dds"
        );
    }
}
