use std::path::Path;

use crate::{Game, bsa::pack::AllowedPath};

use super::{ArchiveType, ArchiveVersion};

const MEBIBYTE: u64 = 1024 * 1024;

/// TES4 archive type flag for meshes.
pub const TES4_TYPE_MESHES: u16 = 1 << 0;
/// TES4 archive type flag for textures.
pub const TES4_TYPE_TEXTURES: u16 = 1 << 1;
/// TES4 archive type flag for menus.
pub const TES4_TYPE_MENUS: u16 = 1 << 2;
/// TES4 archive type flag for sounds.
pub const TES4_TYPE_SOUNDS: u16 = 1 << 3;
/// TES4 archive type flag for voices.
pub const TES4_TYPE_VOICES: u16 = 1 << 4;
/// TES4 archive type flag for shaders.
pub const TES4_TYPE_SHADERS: u16 = 1 << 5;
/// TES4 archive type flag for trees.
pub const TES4_TYPE_TREES: u16 = 1 << 6;
/// TES4 archive type flag for fonts.
pub const TES4_TYPE_FONTS: u16 = 1 << 7;
/// TES4 archive type flag for miscellaneous files.
pub const TES4_TYPE_MISC: u16 = 1 << 8;

/// Whether plugins load only recognized archive suffixes or every matching prefix.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PluginLoadingMode {
    /// Plugins load `<plugin>[ - Suffix]` and `<plugin> - Textures` archives.
    Limited,
    /// Plugins load every archive whose name begins with the plugin name.
    Unlimited,
}

/// Classification assigned to a file by the game-specific BSA policy.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileType {
    Standard,
    Texture,
    Incompressible,
    Blacklist,
    Plugin,
    Bsa,
}

/// Game-specific archive format, naming, loading, and pack-file policy.
#[derive(Clone, Debug)]
pub struct Settings {
    pub game: Game,
    pub max_size: u64,
    pub version: ArchiveVersion,
    pub has_texture_version: bool,
    pub suffix: Option<String>,
    pub texture_suffix: Option<String>,
    pub extension: String,
    pub plugin_extensions: Vec<String>,
    pub dummy_plugin: Option<Vec<u8>>,
    pub dummy_extension: String,
    pub dummy_plugin_loading_mode: PluginLoadingMode,
    pub standard_files: Vec<AllowedPath>,
    pub texture_files: Vec<AllowedPath>,
    pub incompressible_files: Vec<AllowedPath>,
}

/// Alias spelling that makes the policy's role explicit next to texture settings.
pub type BsaSettings = Settings;

impl AllowedPath {
    /// Returns whether `filepath` has this rule's extension and top-level directory.
    #[must_use]
    pub fn check(&self, filepath: &Path, root: &Path) -> bool {
        let extension = filepath
            .extension()
            .map(|extension| format!(".{}", extension.to_string_lossy()));
        if !extension
            .as_deref()
            .is_some_and(|extension| extension.eq_ignore_ascii_case(&self.extension))
        {
            return false;
        }

        let relative = filepath.strip_prefix(root).unwrap_or(filepath);
        if relative.as_os_str().is_empty() || relative == Path::new(".") {
            return self
                .directories
                .iter()
                .any(|directory| directory.eq_ignore_ascii_case("root"));
        }
        let Some(directory) = relative.components().next() else {
            return false;
        };
        let directory = directory.as_os_str().to_string_lossy();
        self.directories
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(&directory))
    }
}

fn allowed(extension: &str, directories: &[&str], tes4_type_bits: u16) -> AllowedPath {
    AllowedPath {
        extension: extension.to_owned(),
        directories: directories
            .iter()
            .map(|directory| (*directory).to_owned())
            .collect(),
        tes4_type_bits,
    }
}

const DUMMY_TES5: &[u8] = &[
    0x54, 0x45, 0x53, 0x34, 0x19, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x2b, 0x00, 0x00, 0x00, 0x48, 0x45, 0x44, 0x52, 0x0c, 0x00, 0x9a, 0x99,
    0xd9, 0x3f, 0x00, 0x00, 0x00, 0x00, 0x00, 0x08, 0x00, 0x00, 0x43, 0x4e, 0x41, 0x4d, 0x01, 0x00,
    0x00,
];

const DUMMY_SSE: &[u8] = &[
    0x54, 0x45, 0x53, 0x34, 0x19, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x2c, 0x00, 0x00, 0x00, 0x48, 0x45, 0x44, 0x52, 0x0c, 0x00, 0x9a, 0x99,
    0xd9, 0x3f, 0x00, 0x00, 0x00, 0x00, 0x00, 0x08, 0x00, 0x00, 0x43, 0x4e, 0x41, 0x4d, 0x01, 0x00,
    0x00,
];

const DUMMY_TES4: &[u8] = &[
    0x54, 0x45, 0x53, 0x34, 0x20, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x48, 0x45, 0x44, 0x52, 0x0c, 0x00, 0x00, 0x00, 0x80, 0x3f, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x08, 0x00, 0x00, 0x43, 0x4e, 0x41, 0x4d, 0x08, 0x00, 0x44, 0x45, 0x46, 0x41,
    0x55, 0x4c, 0x54, 0x00,
];

const DUMMY_FNV: &[u8] = &[
    0x54, 0x45, 0x53, 0x34, 0x3b, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x2b, 0x00, 0x00, 0x00, 0x48, 0x45, 0x44, 0x52, 0x0c, 0x00, 0x1f, 0x85,
    0xab, 0x3f, 0x00, 0x00, 0x00, 0x00, 0x00, 0x08, 0x00, 0x00, 0x43, 0x4e, 0x41, 0x4d, 0x01, 0x00,
    0x00, 0x4d, 0x41, 0x53, 0x54, 0x0e, 0x00, 0x46, 0x61, 0x6c, 0x6c, 0x6f, 0x75, 0x74, 0x4e, 0x56,
    0x2e, 0x65, 0x73, 0x6d, 0x00, 0x44, 0x41, 0x54, 0x41, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00,
];

const DUMMY_FO4: &[u8] = &[
    0x54, 0x45, 0x53, 0x34, 0x44, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x83, 0x00, 0x00, 0x00, 0x48, 0x45, 0x44, 0x52, 0x0c, 0x00, 0x00, 0x00,
    0x80, 0x3f, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x43, 0x4e, 0x41, 0x4d, 0x01, 0x00,
    0x00, 0x4d, 0x41, 0x53, 0x54, 0x0d, 0x00, 0x46, 0x61, 0x6c, 0x6c, 0x6f, 0x75, 0x74, 0x34, 0x2e,
    0x65, 0x73, 0x6d, 0x00, 0x44, 0x41, 0x54, 0x41, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x49, 0x4e, 0x43, 0x43, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00,
];

const DUMMY_STARFIELD: &[u8] = &[
    0x54, 0x45, 0x53, 0x34, 0x50, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x2b, 0x02, 0x00, 0x00, 0x48, 0x45, 0x44, 0x52, 0x0c, 0x00, 0x8f, 0xc2,
    0x75, 0x3f, 0x00, 0x00, 0x00, 0x00, 0x00, 0x08, 0x00, 0x00, 0x43, 0x4e, 0x41, 0x4d, 0x01, 0x00,
    0x00, 0x4d, 0x41, 0x53, 0x54, 0x0e, 0x00, 0x53, 0x74, 0x61, 0x72, 0x66, 0x69, 0x65, 0x6c, 0x64,
    0x2e, 0x65, 0x73, 0x6d, 0x00, 0x4d, 0x41, 0x53, 0x54, 0x1d, 0x00, 0x42, 0x6c, 0x75, 0x65, 0x70,
    0x72, 0x69, 0x6e, 0x74, 0x53, 0x68, 0x69, 0x70, 0x73, 0x2d, 0x53, 0x74, 0x61, 0x72, 0x66, 0x69,
    0x65, 0x6c, 0x64, 0x2e, 0x65, 0x73, 0x6d, 0x00,
];

impl Settings {
    /// Returns the existing per-game BSA preset. `TES3` and `Custom` retain the C++ behavior of
    /// falling back to the Skyrim Special Edition defaults.
    #[must_use]
    pub fn for_game(game: Game) -> Self {
        match game {
            Game::Tes4 => tes4_settings(),
            Game::Fnv => {
                let mut settings = tes4_settings();
                settings.game = Game::Fnv;
                settings.version = ArchiveVersion::Tes5;
                settings.dummy_plugin = Some(DUMMY_FNV.to_vec());
                settings
            }
            Game::Sle => {
                let mut settings = sse_settings();
                settings.game = Game::Sle;
                settings.version = ArchiveVersion::Tes5;
                settings.has_texture_version = false;
                settings.suffix = None;
                settings.texture_suffix = None;
                settings.plugin_extensions = vec![".esm".to_owned(), ".esp".to_owned()];
                settings.dummy_plugin = Some(DUMMY_TES5.to_vec());
                settings
            }
            Game::Sse | Game::Tes3 | Game::Custom => sse_settings(),
            Game::Fo4 => fo4_settings(),
            Game::Starfield => {
                let mut settings = fo4_settings();
                settings.game = Game::Starfield;
                settings.version = ArchiveVersion::Starfield;
                settings.dummy_plugin = Some(DUMMY_STARFIELD.to_vec());
                ".esm".clone_into(&mut settings.dummy_extension);
                settings
            }
        }
    }

    /// Compatibility spelling for callers ported from the C++ `Settings::get` API.
    #[must_use]
    pub fn get(game: Game) -> Self {
        Self::for_game(game)
    }
}

fn tes4_settings() -> Settings {
    Settings {
        game: Game::Tes4,
        max_size: 2000 * MEBIBYTE,
        version: ArchiveVersion::Tes4,
        has_texture_version: false,
        suffix: None,
        texture_suffix: None,
        extension: ".bsa".to_owned(),
        plugin_extensions: vec![".esm".to_owned(), ".esp".to_owned()],
        dummy_plugin: Some(DUMMY_TES4.to_vec()),
        dummy_extension: ".esp".to_owned(),
        dummy_plugin_loading_mode: PluginLoadingMode::Unlimited,
        standard_files: vec![
            allowed(".nif", &["meshes"], TES4_TYPE_MESHES),
            allowed(".egm", &["meshes"], TES4_TYPE_MESHES),
            allowed(".egt", &["meshes"], TES4_TYPE_MESHES),
            allowed(".tri", &["meshes"], TES4_TYPE_MESHES),
            allowed(".cmp", &["meshes"], TES4_TYPE_MESHES),
            allowed(".lst", &["meshes"], TES4_TYPE_MESHES),
            allowed(".dtl", &["meshes"], TES4_TYPE_MESHES),
            allowed(".spt", &["trees"], TES4_TYPE_MESHES),
        ],
        texture_files: vec![
            allowed(".dds", &["textures"], TES4_TYPE_TEXTURES),
            allowed(".tai", &["textures"], TES4_TYPE_TEXTURES),
            allowed(".tga", &["textures"], TES4_TYPE_TEXTURES),
            allowed(".bmp", &["textures"], TES4_TYPE_TEXTURES),
            allowed(".fnt", &["textures"], TES4_TYPE_FONTS),
            allowed(".tex", &["textures"], TES4_TYPE_FONTS),
        ],
        incompressible_files: vec![
            allowed(".wav", &["sound"], TES4_TYPE_SOUNDS),
            allowed(".ogg", &["sound"], TES4_TYPE_VOICES),
            allowed(".lip", &["sound"], TES4_TYPE_VOICES),
            allowed(".txt", &["menus"], TES4_TYPE_MENUS),
            allowed(".vso", &["shaders"], TES4_TYPE_SHADERS),
            allowed(".pso", &["shaders"], TES4_TYPE_SHADERS),
            allowed(".vsh", &["shaders"], TES4_TYPE_SHADERS),
            allowed(".psh", &["shaders"], TES4_TYPE_SHADERS),
            allowed(".lsl", &["shaders"], TES4_TYPE_SHADERS),
            allowed(".h", &["shaders"], TES4_TYPE_SHADERS),
            allowed(".dat", &["lsdata"], TES4_TYPE_MISC),
            allowed(".dlodsettings", &["lodsettings"], TES4_TYPE_MISC),
            allowed(".ctl", &["facegen"], TES4_TYPE_MISC),
        ],
    }
}

fn sse_settings() -> Settings {
    Settings {
        game: Game::Sse,
        max_size: 2000 * MEBIBYTE,
        version: ArchiveVersion::Sse,
        has_texture_version: true,
        suffix: None,
        texture_suffix: Some("Textures".to_owned()),
        extension: ".bsa".to_owned(),
        plugin_extensions: vec![".esl".to_owned(), ".esm".to_owned(), ".esp".to_owned()],
        dummy_plugin: Some(DUMMY_SSE.to_vec()),
        dummy_extension: ".esp".to_owned(),
        dummy_plugin_loading_mode: PluginLoadingMode::Limited,
        standard_files: vec![
            allowed(".bgem", &["materials"], 0),
            allowed(".bgsm", &["materials"], 0),
            allowed(".bto", &["meshes"], TES4_TYPE_MESHES),
            allowed(".btr", &["meshes"], TES4_TYPE_MESHES),
            allowed(".btt", &["meshes"], TES4_TYPE_MESHES),
            allowed(".cgid", &["grass"], 0),
            allowed(".dlodsettings", &["lodsettings"], TES4_TYPE_MISC),
            allowed(".dtl", &["meshes"], TES4_TYPE_MESHES),
            allowed(".egm", &["meshes"], TES4_TYPE_MESHES),
            allowed(".jpg", &["root"], 0),
            allowed(".hkb", &["meshes"], TES4_TYPE_MESHES),
            allowed(".hkb", &["meshes"], TES4_TYPE_MESHES),
            allowed(".hkx", &["meshes"], TES4_TYPE_MESHES),
            allowed(".lst", &["meshes"], TES4_TYPE_MESHES),
            allowed(".nif", &["meshes"], TES4_TYPE_MESHES),
            allowed(".psc", &["scripts", "source"], TES4_TYPE_MISC),
            allowed(".tga", &["textures"], TES4_TYPE_TEXTURES),
            allowed(".tri", &["meshes"], TES4_TYPE_MESHES),
        ],
        texture_files: vec![
            allowed(".dds", &["textures", "interface"], TES4_TYPE_TEXTURES),
            allowed(".png", &["textures"], TES4_TYPE_TEXTURES),
        ],
        incompressible_files: vec![
            allowed(".dlstrings", &["strings"], 0),
            allowed(".fuz", &["sound"], TES4_TYPE_SOUNDS),
            allowed(".fxp", &["shadersfx"], TES4_TYPE_SHADERS),
            allowed(".gid", &["grass"], 0),
            allowed(".gfx", &["interface"], TES4_TYPE_MENUS),
            allowed(".hkc", &["meshes"], TES4_TYPE_MESHES),
            allowed(".hkt", &["meshes"], TES4_TYPE_MESHES),
            allowed(".hkp", &["meshes"], TES4_TYPE_MESHES),
            allowed(".ilstrings", &["strings"], 0),
            allowed(".ini", &["meshes"], 0),
            allowed(".lip", &["sound"], TES4_TYPE_VOICES),
            allowed(".lnk", &["grass"], 0),
            allowed(".lod", &["lodsettings"], 0),
            allowed(".ogg", &["sound"], TES4_TYPE_VOICES),
            allowed(".pex", &["scripts"], TES4_TYPE_MISC),
            allowed(".seq", &["seq"], 0),
            allowed(".strings", &["strings"], 0),
            allowed(".swf", &["interface"], 0),
            allowed(".txt", &["interface", "meshes", "scripts"], 0),
            allowed(".wav", &["sound"], TES4_TYPE_SOUNDS),
            allowed(".xml", &["dialogueviews"], TES4_TYPE_MENUS),
            allowed(".xwm", &["music", "sound"], TES4_TYPE_SOUNDS),
        ],
    }
}

fn fo4_settings() -> Settings {
    let mut settings = sse_settings();
    settings.game = Game::Fo4;
    settings.version = ArchiveVersion::Fo4;
    settings.max_size = 4000 * MEBIBYTE;
    ".ba2".clone_into(&mut settings.extension);
    settings.suffix = Some("Main".to_owned());
    settings.texture_files = vec![allowed(".dds", &["textures", "interface"], 0)];
    settings
        .standard_files
        .push(allowed(".png", &["textures"], 0));
    settings.standard_files.push(allowed(".uvd", &["vis"], 0));
    settings.dummy_plugin = Some(DUMMY_FO4.to_vec());
    settings
}

/// Classifies a file according to the game's pack/archive policy.
#[must_use]
pub fn get_filetype(filepath: &Path, root: &Path, settings: &Settings) -> FileType {
    if settings
        .standard_files
        .iter()
        .any(|allowed| allowed.check(filepath, root))
    {
        return FileType::Standard;
    }
    if settings
        .texture_files
        .iter()
        .any(|allowed| allowed.check(filepath, root))
    {
        return FileType::Texture;
    }
    if settings
        .incompressible_files
        .iter()
        .any(|allowed| allowed.check(filepath, root))
    {
        return FileType::Incompressible;
    }
    let extension = file_extension(filepath);
    if settings
        .plugin_extensions
        .iter()
        .any(|plugin_extension| plugin_extension.eq_ignore_ascii_case(&extension))
    {
        return FileType::Plugin;
    }
    if settings.extension.eq_ignore_ascii_case(&extension) {
        return FileType::Bsa;
    }
    FileType::Blacklist
}

/// Returns the TES4 type bits for a path extension, if a game rule assigns them.
#[must_use]
pub fn get_tes4_archive_type(filepath: &Path, settings: &Settings) -> Option<u16> {
    let extension = file_extension(filepath);
    settings
        .standard_files
        .iter()
        .chain(&settings.texture_files)
        .chain(&settings.incompressible_files)
        .find(|allowed| allowed.extension.eq_ignore_ascii_case(&extension))
        .map(|allowed| allowed.tes4_type_bits)
        .filter(|bits| *bits != 0)
}

fn file_extension(path: &Path) -> String {
    path.extension()
        .map(|extension| format!(".{}", extension.to_string_lossy()))
        .unwrap_or_default()
}

#[must_use]
pub fn archive_extension_matches(path: &Path, settings: &Settings) -> bool {
    file_extension(path).eq_ignore_ascii_case(&settings.extension)
}

#[must_use]
pub fn archive_type_for_filetype(filetype: FileType) -> Option<ArchiveType> {
    match filetype {
        FileType::Standard | FileType::Incompressible => Some(ArchiveType::Standard),
        FileType::Texture => Some(ArchiveType::Textures),
        FileType::Blacklist | FileType::Plugin | FileType::Bsa => None,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::{Game, bsa::ArchiveVersion};

    use super::{
        FileType, PluginLoadingMode, Settings, TES4_TYPE_MESHES, get_filetype,
        get_tes4_archive_type,
    };

    #[test]
    fn game_presets_keep_archive_versions_limits_and_plugin_policy() {
        let cases = [
            (
                Game::Tes4,
                ArchiveVersion::Tes4,
                ".bsa",
                2000 * 1024 * 1024,
                false,
                PluginLoadingMode::Unlimited,
                ".esp",
                52,
            ),
            (
                Game::Fnv,
                ArchiveVersion::Tes5,
                ".bsa",
                2000 * 1024 * 1024,
                false,
                PluginLoadingMode::Unlimited,
                ".esp",
                83,
            ),
            (
                Game::Sle,
                ArchiveVersion::Tes5,
                ".bsa",
                2000 * 1024 * 1024,
                false,
                PluginLoadingMode::Limited,
                ".esp",
                49,
            ),
            (
                Game::Sse,
                ArchiveVersion::Sse,
                ".bsa",
                2000 * 1024 * 1024,
                true,
                PluginLoadingMode::Limited,
                ".esp",
                49,
            ),
            (
                Game::Fo4,
                ArchiveVersion::Fo4,
                ".ba2",
                4000 * 1024 * 1024,
                true,
                PluginLoadingMode::Limited,
                ".esp",
                92,
            ),
            (
                Game::Starfield,
                ArchiveVersion::Starfield,
                ".ba2",
                4000 * 1024 * 1024,
                true,
                PluginLoadingMode::Limited,
                ".esm",
                104,
            ),
        ];

        for (
            game,
            version,
            extension,
            max_size,
            has_texture_version,
            loading_mode,
            dummy_extension,
            dummy_size,
        ) in cases
        {
            let settings = Settings::for_game(game);
            assert_eq!(settings.game, game);
            assert_eq!(settings.version, version);
            assert_eq!(settings.extension, extension);
            assert_eq!(settings.max_size, max_size);
            assert_eq!(settings.has_texture_version, has_texture_version);
            assert_eq!(settings.dummy_plugin_loading_mode, loading_mode);
            assert_eq!(settings.dummy_extension, dummy_extension);
            assert_eq!(settings.dummy_plugin.as_ref().unwrap().len(), dummy_size);
        }

        assert_eq!(Settings::for_game(Game::Custom).game, Game::Sse);
        assert_eq!(Settings::for_game(Game::Tes3).game, Game::Sse);

        let tes4 = Settings::for_game(Game::Tes4);
        assert_eq!(tes4.suffix, None);
        assert_eq!(tes4.texture_suffix, None);
        assert_eq!(tes4.plugin_extensions, [".esm", ".esp"]);
        let sse = Settings::for_game(Game::Sse);
        assert_eq!(sse.suffix, None);
        assert_eq!(sse.texture_suffix.as_deref(), Some("Textures"));
        assert_eq!(sse.plugin_extensions, [".esl", ".esm", ".esp"]);
        let fo4 = Settings::for_game(Game::Fo4);
        assert_eq!(fo4.suffix.as_deref(), Some("Main"));
        assert_eq!(fo4.texture_suffix.as_deref(), Some("Textures"));
        let starfield = Settings::for_game(Game::Starfield);
        assert_eq!(starfield.dummy_extension, ".esm");
    }

    #[test]
    fn sse_rules_classify_case_insensitively_and_keep_tes4_bits() {
        let settings = Settings::for_game(Game::Sse);
        let root = Path::new("/mods/example");
        assert_eq!(
            get_filetype(&root.join("Meshes/model.NIF"), root, &settings),
            FileType::Standard
        );
        assert_eq!(
            get_filetype(&root.join("textures/diffuse.DDS"), root, &settings),
            FileType::Texture
        );
        assert_eq!(
            get_filetype(&root.join("scripts/plugin.ESP"), root, &settings),
            FileType::Plugin
        );
        assert_eq!(
            get_filetype(&root.join("scripts/plugin.BSA"), root, &settings),
            FileType::Bsa
        );
        assert_eq!(
            get_filetype(&root.join("root/unknown.bin"), root, &settings),
            FileType::Blacklist
        );
        assert_eq!(
            get_tes4_archive_type(Path::new("model.NIF"), &settings),
            Some(TES4_TYPE_MESHES)
        );
        assert_eq!(
            get_tes4_archive_type(Path::new("localization.strings"), &settings),
            None
        );
    }
}
