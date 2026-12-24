use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
};

mod cli;
mod esp;
mod gui;
mod logger;
mod manager;
mod profile;

#[derive(Clone, Debug)]
struct RuntimePerFileSettings {
    pack: bool,
    pattern: String,
    pattern_type: u8,
    rule_name: String,
    simple_folder: String,
    simple_extension: String,
    tex_optimize: u8,
    tex: RuntimeTextureSettings,
    nif_optimize: u8,
    nif: RuntimeMeshSettings,
    hkx_optimize: u8,
    hkx_target: u8,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum AssetKind {
    Mesh,
    Texture,
    Animation,
}

#[derive(Clone, Debug)]
struct RuntimeTextureSettings {
    game: u8,
    compress: bool,
    mipmaps: bool,
    resize_kind: u8,
    width: usize,
    height: usize,
    ratio: u8,
    min_width: usize,
    min_height: usize,
    landscape_textures: Vec<String>,
}

#[derive(Clone, Debug)]
struct RuntimeMeshSettings {
    target_game: u8,
    rename_referenced_textures: bool,
    optimize: bool,
    headpart_meshes: Vec<String>,
}

#[derive(Clone, Debug)]
struct RuntimeProfile {
    optimization_mode: u8,
    bsa_operation: u8,
    bsa_make_dummy_plugins: bool,
    bsa_remove_files: bool,
    bsa_allow_compression: bool,
    bsa_make_overrides: bool,
    bsa_max_size_mb: u32,
    dry_run: bool,
    target_game: u8,
    per_file_settings: Vec<RuntimePerFileSettings>,
}

fn guess_file_type(path: &[u8]) -> Option<AssetKind> {
    let name = path.rsplit(|byte| *byte == b'/' || *byte == b'\\').next()?;
    let dot = name.iter().rposition(|byte| *byte == b'.')?;
    if dot == 0 && !name[1..].contains(&b'.') {
        return None;
    }
    let extension = &name[dot..];
    if extension.eq_ignore_ascii_case(b".nif") {
        Some(AssetKind::Mesh)
    } else if extension.eq_ignore_ascii_case(b".dds") || extension.eq_ignore_ascii_case(b".tga") {
        Some(AssetKind::Texture)
    } else if extension.eq_ignore_ascii_case(b".hkx") {
        Some(AssetKind::Animation)
    } else {
        None
    }
}

fn texture_game(code: u8) -> Result<bethutil::Game, String> {
    game_from_code(code).ok_or_else(|| format!("unknown texture target game: {code}"))
}

fn texture_resize(
    settings: &RuntimeTextureSettings,
) -> Result<bethutil::texture::optimize::ResizeSpec, String> {
    use bethutil::texture::dimension::{Dimension, ResizeRatio};
    use bethutil::texture::optimize::ResizeSpec;

    match settings.resize_kind {
        0 => Ok(ResizeSpec::None),
        1 if settings.ratio > 0 => Ok(ResizeSpec::Ratio(ResizeRatio {
            ratio: settings.ratio,
            min: Dimension {
                w: settings.min_width,
                h: settings.min_height,
            },
        })),
        1 => Err("resize ratio must be greater than zero".to_owned()),
        2 => Ok(ResizeSpec::Target(Dimension {
            w: settings.width,
            h: settings.height,
        })),
        other => Err(format!("unknown texture resize mode: {other}")),
    }
}

fn texture_steps_description(steps: &bethutil::OptimizationSteps) -> String {
    let mut descriptions = Vec::new();
    if steps.convert {
        descriptions.push(format!("convert to {:?}", steps.best_format));
    }
    if steps.mipmaps {
        descriptions.push("generate mipmaps".to_owned());
    }
    if steps.add_transparent_alpha {
        descriptions.push("add transparent alpha".to_owned());
    }
    if let Some(resize) = steps.resize {
        descriptions.push(format!("resize to {}x{}", resize.w, resize.h));
    }
    descriptions.join(", ")
}

fn process_texture_data(
    path: &Path,
    input: &[u8],
    runtime_settings: &RuntimeTextureSettings,
    optimize_type: u8,
) -> Result<(&'static str, String, Vec<u8>), String> {
    if optimize_type == 0 {
        return Ok(("no_work", String::new(), Vec::new()));
    }
    if !matches!(optimize_type, 1..=3) {
        return Err(format!("unknown CAO texture mode: {optimize_type}"));
    }

    let game = texture_game(runtime_settings.game)?;
    let mut settings = bethutil::Settings::for_game(game);
    settings.compress = runtime_settings.compress;
    settings.mipmaps = runtime_settings.mipmaps;
    settings.resize = texture_resize(runtime_settings)?;
    settings.landscape_textures = runtime_settings
        .landscape_textures
        .iter()
        .map(|texture| bethutil::NormalizedPath::new(texture, bethutil::TEXTURES_PREFIX))
        .collect();

    let mut texture = bethutil::Texture::from_bytes(input).map_err(|error| error.to_string())?;
    let mut steps = bethutil::compute_texture_steps(&texture, path, &settings)
        .map_err(|error| error.to_string())?;
    if optimize_type == 3 {
        steps.convert = true;
    }

    let is_empty =
        steps.resize.is_none() && !steps.add_transparent_alpha && !steps.mipmaps && !steps.convert;
    if is_empty {
        return Ok(("no_work", String::new(), Vec::new()));
    }
    let description = texture_steps_description(&steps);
    if optimize_type == 1 {
        return Ok(("dry_run", description, Vec::new()));
    }

    bethutil::optimize_texture(&mut texture, steps).map_err(|error| error.to_string())?;
    let output = texture.to_bytes().map_err(|error| error.to_string())?;
    Ok(("processed", description, output))
}

fn normalized_archive_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/").to_lowercase()
}

fn collect_directory_paths(
    root: &Path,
    directory: &Path,
    paths: &mut HashMap<String, PathBuf>,
) -> io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        let relative = path.strip_prefix(root).unwrap_or(path.as_path());
        paths.insert(normalized_archive_path(relative), path.clone());
        if entry.file_type()?.is_dir() {
            collect_directory_paths(root, &path, paths)?;
        }
    }
    Ok(())
}

fn remove_path(path: &Path) -> io::Result<()> {
    let file_type = fs::symlink_metadata(path)?.file_type();
    if file_type.is_dir() {
        fs::remove_dir(path)
    } else {
        fs::remove_file(path)
    }
}

fn remove_packed_files(directory: &Path, packed_paths: &[PathBuf]) -> io::Result<usize> {
    if !directory.exists() {
        return Ok(0);
    }
    let root = fs::canonicalize(directory)?;
    let mut existing = HashMap::new();
    collect_directory_paths(&root, &root, &mut existing)?;

    let mut removed = 0;
    for relative in packed_paths {
        let Some(real_path) = existing.get(&normalized_archive_path(relative)) else {
            continue;
        };
        if remove_path(real_path).is_ok() {
            removed += 1;
        }

        let mut parent = real_path.parent();
        while let Some(path) = parent {
            if path == root || !fs::metadata(path).is_ok_and(|metadata| metadata.is_dir()) {
                break;
            }
            if fs::read_dir(path)
                .and_then(|mut entries| entries.next().transpose())
                .is_ok_and(|entry| entry.is_none())
            {
                let _ = fs::remove_dir(path);
                parent = path.parent();
            } else {
                break;
            }
        }
    }
    Ok(removed)
}

fn create_override(archive_path: &Path) -> io::Result<()> {
    let mut override_path = archive_path.to_path_buf();
    override_path.set_extension("override");
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(override_path)
    {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

fn run_cli_with_arguments(arguments: &[String]) -> Result<(), String> {
    let command = cli::parse_arguments(arguments).map_err(|error| error.to_string())?;
    logger::init().map_err(|error| format!("Failed to initialize logging: {error}"))?;
    cli::run(&command).map_err(|error| error.to_string())
}

fn main() {
    let arguments = std::env::args().collect::<Vec<_>>();
    if arguments.len() == 1 {
        if let Err(error) = gui::run() {
            tinyfiledialogs::message_box_ok(
                "Cathedral Assets Optimizer",
                &error,
                tinyfiledialogs::MessageBoxIcon::Error,
            );
            eprintln!("Failed to start CAO desktop UI: {error}");
            std::process::exit(1);
        }
        return;
    }
    if let Err(error) = run_cli_with_arguments(&arguments) {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

fn game_display_name(game: u8) -> Option<&'static str> {
    match game {
        0 => Some("Morrowind"),
        1 => Some("Oblivion"),
        2 => Some("Fallout New Vegas"),
        3 => Some("Skyrim LE"),
        4 => Some("Skyrim SE"),
        5 => Some("Fallout 4"),
        6 => Some("Starfield"),
        7 => Some("Custom"),
        _ => None,
    }
}

pub(crate) fn game_from_code(code: u8) -> Option<bethutil::Game> {
    match code {
        0 => Some(bethutil::Game::Tes3),
        1 => Some(bethutil::Game::Tes4),
        2 => Some(bethutil::Game::Fnv),
        3 => Some(bethutil::Game::Sle),
        4 => Some(bethutil::Game::Sse),
        5 => Some(bethutil::Game::Fo4),
        6 => Some(bethutil::Game::Starfield),
        7 => Some(bethutil::Game::Custom),
        _ => None,
    }
}

fn canonical_mesh_path(path: &[u8]) -> String {
    let path = String::from_utf8_lossy(path)
        .replace('\\', "/")
        .to_lowercase();
    let path = path.trim();
    path.find("meshes/").map_or_else(
        || path.to_owned(),
        |index| path[index + "meshes/".len()..].to_owned(),
    )
}

fn process_mesh_data(
    path: &[u8],
    input: &[u8],
    runtime_settings: &RuntimeMeshSettings,
    optimize_type: u8,
) -> Result<(&'static [u8], String, Vec<u8>), String> {
    if optimize_type == 0 {
        return Ok((b"no_work_required", String::new(), Vec::new()));
    }
    if !matches!(optimize_type, 1..=3) {
        return Err(format!("unknown CAO NIF mode: {optimize_type}"));
    }

    let game = game_from_code(runtime_settings.target_game)
        .ok_or_else(|| format!("unknown NIF target game: {}", runtime_settings.target_game))?;
    let target_name = game_display_name(runtime_settings.target_game)
        .ok_or_else(|| format!("unknown NIF target game: {}", runtime_settings.target_game))?;
    let relative_path = canonical_mesh_path(path);
    let relative_path = Path::new(&relative_path);
    let mut mesh = bethutil::nif::NifMesh::from_bytes(input).map_err(|error| error.to_string())?;
    let mut settings = bethutil::nif::Settings::for_game(game);
    settings
        .headpart_meshes
        .extend(runtime_settings.headpart_meshes.iter().cloned());
    settings.headpart_meshes.sort_unstable();
    settings.headpart_meshes.dedup();
    settings.rename_referenced_textures = runtime_settings.rename_referenced_textures;
    settings.optimize = runtime_settings.optimize;

    let steps = bethutil::nif::compute_optimization_steps(&mesh, relative_path, &settings);
    let mut format = steps.format;
    if optimize_type == 3 {
        format = Some(game);
    }

    let mut descriptions = Vec::new();
    if format.is_some() {
        descriptions.push(format!("format: {target_name}"));
    }
    if steps.rename_referenced_textures {
        descriptions.push("rename textures tga -> dds".to_owned());
    }
    if steps.headpart {
        descriptions.push("processing as headpart".to_owned());
    }
    if steps.optimize {
        descriptions.push("optimizing".to_owned());
    }
    let description = descriptions.join(", ");

    if format.is_none() && !steps.rename_referenced_textures && !steps.headpart && !steps.optimize {
        return Ok((b"no_work_required", String::new(), Vec::new()));
    }
    if optimize_type == 1 {
        return Ok((b"dry_run", description, Vec::new()));
    }

    if steps.rename_referenced_textures {
        mesh.rename_referenced_textures();
    }
    if let Some(target) = format {
        let applicable = mesh
            .convert_if_applicable(target, steps.headpart)
            .map_err(|error| error.to_string())?;
        if !applicable {
            return Err(format!(
                "NIF conversion to {target_name} was not applicable"
            ));
        }
    }
    if steps.optimize {
        mesh.optimize();
    }

    let output = mesh.to_bytes().map_err(|error| error.to_string())?;
    Ok((b"processed", description, output))
}

fn process_animation_data(
    path: &Path,
    exe_dir: &Path,
    target_game: u8,
    optimize_type: u8,
    input: &[u8],
) -> Result<(&'static str, String, Vec<u8>), String> {
    if optimize_type == 0 {
        return Ok(("no_work", String::new(), Vec::new()));
    }
    if !matches!(optimize_type, 1..=3) {
        return Err(format!("unknown CAO animation mode: {optimize_type}"));
    }

    let converter = bethutil::hkx::AnimExe::detect(exe_dir).map_err(|error| error.to_string())?;
    if optimize_type == 1 {
        return Ok((
            "dry_run",
            format!("{} might be optimized", path.display()),
            Vec::new(),
        ));
    }

    let target = game_from_code(target_game)
        .ok_or_else(|| format!("unknown animation target game: {target_game}"))?;
    let output = converter
        .convert_bytes(target, input)
        .map_err(|error| error.to_string())?;
    Ok(("processed", String::new(), output))
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::{Path, PathBuf},
        sync::{
            Arc,
            atomic::{AtomicBool, AtomicUsize, Ordering},
        },
    };

    use nifly::{
        NifFile,
        file::{NifVersion, SaveOptions},
    };

    use super::{
        AssetKind, RuntimeMeshSettings, RuntimePerFileSettings, RuntimeProfile,
        RuntimeTextureSettings, create_override, game_from_code, guess_file_type, manager,
        process_animation_data, process_mesh_data, process_texture_data, remove_packed_files,
    };

    struct TempDirectory(PathBuf);

    impl TempDirectory {
        fn new(name: &str) -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "cao-{name}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).expect("create temporary directory");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn runtime_profile(
        bsa_operation: u8,
        target_game: u8,
        remove_files: bool,
        make_overrides: bool,
        make_dummy_plugins: bool,
    ) -> RuntimeProfile {
        RuntimeProfile {
            optimization_mode: 0,
            bsa_operation,
            bsa_make_dummy_plugins: make_dummy_plugins,
            bsa_remove_files: remove_files,
            bsa_allow_compression: false,
            bsa_make_overrides: make_overrides,
            bsa_max_size_mb: 0,
            dry_run: false,
            target_game,
            per_file_settings: vec![RuntimePerFileSettings {
                pack: true,
                pattern: "*".to_owned(),
                pattern_type: 0,
                rule_name: String::new(),
                simple_folder: String::new(),
                simple_extension: String::new(),
                tex_optimize: 0,
                tex: RuntimeTextureSettings {
                    game: target_game,
                    compress: false,
                    mipmaps: true,
                    resize_kind: 0,
                    width: 0,
                    height: 0,
                    ratio: 0,
                    min_width: 0,
                    min_height: 0,
                    landscape_textures: Vec::new(),
                },
                nif_optimize: 0,
                nif: RuntimeMeshSettings {
                    target_game,
                    rename_referenced_textures: false,
                    optimize: false,
                    headpart_meshes: Vec::new(),
                },
                hkx_optimize: 0,
                hkx_target: target_game,
            }],
        }
    }

    #[test]
    fn classifies_supported_file_extensions_case_insensitively() {
        for (path, expected) in [
            (b"meshes/armor.NIF".as_slice(), Some(AssetKind::Mesh)),
            (b"textures/diffuse.DDS".as_slice(), Some(AssetKind::Texture)),
            (b"textures/legacy.TGA".as_slice(), Some(AssetKind::Texture)),
            (b"meshes/walk.HkX".as_slice(), Some(AssetKind::Animation)),
            (b"meshes/readme.txt".as_slice(), None),
            (b".nif".as_slice(), None),
        ] {
            assert_eq!(guess_file_type(path), expected);
        }
    }

    #[test]
    fn no_optimize_returns_no_work_without_reading_texture_bytes() {
        let settings = RuntimeTextureSettings {
            game: u8::MAX,
            compress: false,
            mipmaps: false,
            resize_kind: u8::MAX,
            width: 0,
            height: 0,
            ratio: 0,
            min_width: 0,
            min_height: 0,
            landscape_textures: Vec::new(),
        };
        let (status, steps, output) =
            process_texture_data(Path::new("invalid.dds"), &[], &settings, 0).unwrap();
        assert_eq!(status, "no_work");
        assert!(steps.is_empty());
        assert!(output.is_empty());
    }

    #[test]
    fn texture_processing_uses_bethutil_rust_api_directly() {
        let texture = bethutil::Texture::create(bethutil::TextureInfo::new(
            8,
            8,
            bethutil::Format::R8G8B8A8_UNORM,
        ))
        .expect("create DDS fixture");
        let input = texture.to_bytes().expect("serialize DDS fixture");
        let settings = RuntimeTextureSettings {
            game: 4,
            compress: true,
            mipmaps: true,
            resize_kind: 0,
            width: 0,
            height: 0,
            ratio: 0,
            min_width: 0,
            min_height: 0,
            landscape_textures: Vec::new(),
        };
        let (status, steps, output) =
            process_texture_data(Path::new("textures/test.dds"), &input, &settings, 2)
                .expect("texture optimization should succeed");
        assert_eq!(status, "processed");
        assert!(steps.contains("generate mipmaps"));
        assert!(!output.is_empty());
        assert_eq!(
            bethutil::Texture::from_bytes(&output).unwrap().mip_levels,
            4
        );
    }

    #[test]
    fn mesh_backend_preserves_dry_run_and_no_work_modes() {
        let mut nif = NifFile::create(NifVersion::SKYRIM_SE);
        let bytes = nif
            .to_bytes(Some(SaveOptions {
                optimize: false,
                sort_blocks: true,
            }))
            .expect("serialize NIF fixture");
        let settings = RuntimeMeshSettings {
            target_game: 4,
            rename_referenced_textures: true,
            optimize: false,
            headpart_meshes: Vec::new(),
        };
        let (status, steps, output) =
            process_mesh_data(b"meshes/test.nif", &bytes, &settings, 1).expect("dry-run result");
        assert_eq!(status, b"dry_run");
        assert_eq!(steps, "rename textures tga -> dds");
        assert!(output.is_empty());

        let (status, steps, output) = process_mesh_data(b"", b"", &settings, 0).unwrap();
        assert_eq!(status, b"no_work_required");
        assert!(steps.is_empty());
        assert!(output.is_empty());
    }

    #[test]
    fn mesh_backend_applies_skyrim_format_and_headpart_steps() {
        let mut nif = NifFile::create(NifVersion::SKYRIM_SE);
        let bytes = nif
            .to_bytes(Some(SaveOptions {
                optimize: false,
                sort_blocks: true,
            }))
            .expect("serialize NIF fixture");
        let settings = RuntimeMeshSettings {
            target_game: 3,
            rename_referenced_textures: false,
            optimize: false,
            headpart_meshes: vec!["actors/character/face.nif".to_owned()],
        };
        let (status, steps, output) = process_mesh_data(
            b"C:\\mods\\Meshes\\Actors\\Character\\Face.NIF",
            &bytes,
            &settings,
            2,
        )
        .expect("convert NIF fixture");
        assert_eq!(status, b"processed");
        assert_eq!(steps, "format: Skyrim LE, processing as headpart");
        let output = NifFile::load(std::io::Cursor::new(output), None).expect("load converted NIF");
        assert_eq!(output.version(), NifVersion::SKYRIM);
    }

    #[test]
    fn animation_dry_run_detects_a_converter_without_reading_input() {
        let directory = TempDirectory::new("hkx-dry-run");
        let executable = if cfg!(unix) {
            "hkx32to64"
        } else {
            "hkx32to64.exe"
        };
        fs::write(directory.path().join(executable), b"not executed")
            .expect("create converter marker");

        let (status, steps, output) = process_animation_data(
            Path::new("meshes/animation.hkx"),
            directory.path(),
            4,
            1,
            &[],
        )
        .expect("dry run only detects the converter");
        assert_eq!(status, "dry_run");
        assert_eq!(steps, "meshes/animation.hkx might be optimized");
        assert!(output.is_empty());
    }

    #[test]
    fn bsa_cleanup_removes_case_insensitive_paths_and_creates_override_marker() {
        let directory = TempDirectory::new("bsa-finalize");
        let packed_file = directory.path().join("Textures/sub/Tree.DDS");
        fs::create_dir_all(packed_file.parent().expect("file parent"))
            .expect("create packed file parents");
        fs::write(&packed_file, b"packed").expect("create packed file");
        fs::write(directory.path().join("keep.txt"), b"keep").expect("create retained file");

        let removed =
            remove_packed_files(directory.path(), &[PathBuf::from("textures/SUB/tree.dds")])
                .expect("remove archive payload files");
        create_override(&directory.path().join("Textures.ba2")).expect("create override marker");

        assert_eq!(removed, 1);
        assert!(!packed_file.exists());
        assert!(!directory.path().join("Textures/sub").exists());
        assert!(!directory.path().join("Textures").exists());
        assert!(directory.path().join("keep.txt").exists());
        assert!(directory.path().join("Textures.override").exists());
    }

    #[test]
    fn manager_converts_meshes_with_the_rust_cli_backend() {
        let directory = TempDirectory::new("manager-nif");
        let mesh_path = directory.path().join("meshes/model.nif");
        fs::create_dir_all(mesh_path.parent().expect("mesh parent"))
            .expect("create mesh directory");
        let mut source_mesh = NifFile::create(NifVersion::SKYRIM_SE);
        fs::write(
            &mesh_path,
            source_mesh
                .to_bytes(Some(SaveOptions {
                    optimize: false,
                    sort_blocks: true,
                }))
                .expect("serialize input mesh"),
        )
        .expect("write input mesh");

        let mut profile = runtime_profile(0, 3, false, false, false);
        profile.per_file_settings[0].nif_optimize = 2;
        manager::run(directory.path().to_path_buf(), profile).expect("process mod directory");
        assert_eq!(
            NifFile::open(&mesh_path, None)
                .expect("read output mesh")
                .version(),
            NifVersion::SKYRIM
        );
    }

    #[test]
    fn manager_extracts_ba2_archives_internally() {
        let directory = TempDirectory::new("extract");
        let archive_path = directory.path().join("main.ba2");
        let version = bethutil::bsa::ArchiveVersion::Fo4;
        let kind = bethutil::bsa::ArchiveType::Standard;
        let mut archive = bethutil::bsa::Archive::new(version, kind);
        archive
            .insert(
                b"meshes/extracted.txt",
                bethutil::bsa::ArchiveFile::from_contents(version, kind, b"from archive")
                    .expect("build archive file"),
            )
            .expect("insert archive entry");
        archive
            .write_to_path(&archive_path)
            .expect("write input archive");

        manager::run(
            directory.path().to_path_buf(),
            runtime_profile(2, 5, false, false, false),
        )
        .expect("extract archive");
        assert_eq!(
            fs::read(directory.path().join("meshes/extracted.txt")).unwrap(),
            b"from archive"
        );
        assert!(!archive_path.exists());
    }

    #[test]
    fn dry_run_does_not_rewrite_archive_when_target_version_differs() {
        let directory = TempDirectory::new("archive-dry-run");
        let archive_path = directory.path().join("legacy.bsa");
        let version = bethutil::bsa::ArchiveVersion::Tes4;
        let kind = bethutil::bsa::ArchiveType::Standard;
        let mut archive = bethutil::bsa::Archive::new(version, kind);
        archive
            .insert(
                b"readme.txt",
                bethutil::bsa::ArchiveFile::from_contents(version, kind, b"unchanged")
                    .expect("build archive entry"),
            )
            .expect("insert archive entry");
        archive
            .write_to_path(&archive_path)
            .expect("write input archive");
        let original = fs::read(&archive_path).expect("read original archive");

        let mut profile = runtime_profile(0, 4, false, false, false);
        profile.dry_run = true;
        manager::run(archive_path.parent().unwrap().to_path_buf(), profile)
            .expect("run read-only archive preview");

        assert_eq!(fs::read(&archive_path).unwrap(), original);
        assert_eq!(
            bethutil::bsa::Archive::open(&archive_path)
                .unwrap()
                .version(),
            bethutil::bsa::ArchiveVersion::Tes4
        );
    }

    #[test]
    fn file_preview_uses_the_first_matching_rule_and_does_not_write() {
        let directory = TempDirectory::new("rule-preview");
        let texture_path = directory.path().join("textures/landscape/preview.dds");
        fs::create_dir_all(texture_path.parent().unwrap()).unwrap();
        fs::write(
            &texture_path,
            b"not parsed because the rule disables texture work",
        )
        .unwrap();
        let original = fs::read(&texture_path).unwrap();

        let mut profile = runtime_profile(0, 4, false, false, false);
        let mut first = profile.per_file_settings[0].clone();
        first.pattern = "textures/landscape/*.dds".to_owned();
        first.tex_optimize = 0;
        let mut second = first.clone();
        second.pattern = "*.dds".to_owned();
        profile.per_file_settings = vec![first, second];

        let mut progress = Vec::new();
        let preview = manager::preview_job_with_progress(
            &[directory.path().to_path_buf()],
            &profile,
            None,
            |update| progress.push(update),
        )
        .expect("build file and processing preview");
        assert_eq!(preview.files.texture_files, 1);
        assert_eq!(preview.files.examples.len(), 1);
        assert_eq!(preview.files.examples[0].rule.number, Some(1));
        assert_eq!(
            preview.files.examples[0].rule.pattern,
            "textures/landscape/*.dds"
        );
        assert!(matches!(
            preview.files.examples[0].handling,
            manager::AssetHandling::Disabled
        ));
        assert!(progress.iter().any(|update| {
            update.current == 1
                && update.total == 1
                && update.path == texture_path.display().to_string()
        }));
        assert_eq!(fs::read(&texture_path).unwrap(), original);
    }

    #[test]
    fn processing_preview_discloses_bsa_file_removal_without_creating_archive() {
        let directory = TempDirectory::new("bsa-preview");
        let mesh_path = directory.path().join("meshes/model.nif");
        fs::create_dir_all(mesh_path.parent().unwrap()).unwrap();
        fs::write(&mesh_path, b"mesh bytes").unwrap();
        let archive_path = directory.path().join(format!(
            "{}.bsa",
            directory.path().file_name().unwrap().to_string_lossy()
        ));

        let profile = runtime_profile(1, 4, true, true, true);
        let preview = manager::preview_job(&[directory.path().to_path_buf()], &profile, None)
            .expect("build archive creation preview");

        assert!(
            preview
                .processing
                .side_effects
                .iter()
                .any(|effect| effect.kind == manager::SideEffectKind::RemovePackedLooseFiles)
        );
        assert!(
            preview
                .processing
                .side_effects
                .iter()
                .any(|effect| effect.kind == manager::SideEffectKind::CreateArchives)
        );
        assert!(mesh_path.exists());
        assert!(!archive_path.exists());
    }

    #[test]
    fn archive_size_override_previews_and_dry_run_never_renames_oversized_archives() {
        const MEBIBYTE: usize = 1024 * 1024;
        let directory = TempDirectory::new("archive-size-override");
        let archive_path = directory.path().join("oversized.bsa");
        let rejected_path = directory.path().join("oversized.bsa.caobad");
        fs::write(&archive_path, vec![0_u8; MEBIBYTE + 1]).unwrap();

        let mut profile = runtime_profile(0, 4, false, false, false);
        profile.bsa_max_size_mb = 1;

        let preview = manager::preview_job(&[directory.path().to_path_buf()], &profile, None)
            .expect("preview the size override");
        assert!(
            preview
                .processing
                .actions
                .iter()
                .any(|action| { action.kind == manager::PlannedActionKind::RenameOversizeArchive })
        );
        assert!(archive_path.exists());
        assert!(!rejected_path.exists());

        profile.dry_run = true;
        let report = manager::run_job(
            &[directory.path().to_path_buf()],
            profile.clone(),
            None,
            |_| {},
        )
        .expect("dry run the size override");
        assert_eq!(report.planned, 1);
        assert!(archive_path.exists());
        assert!(!rejected_path.exists());

        profile.dry_run = false;
        let report = manager::run_job(&[directory.path().to_path_buf()], profile, None, |_| {})
            .expect("apply the size override");
        assert_eq!(report.completed, 1);
        assert!(!archive_path.exists());
        assert!(rejected_path.exists());
    }

    #[test]
    fn quick_archive_tasks_do_not_run_asset_optimization() {
        let extract_dir = TempDirectory::new("quick-extract-task");
        let archive_path = extract_dir.path().join("quick.bsa");
        let broken_mesh = extract_dir.path().join("meshes/broken.nif");
        fs::create_dir_all(broken_mesh.parent().unwrap()).unwrap();
        fs::write(&broken_mesh, b"not a mesh").unwrap();
        let version = bethutil::bsa::ArchiveVersion::Tes5;
        let kind = bethutil::bsa::ArchiveType::Standard;
        let mut archive = bethutil::bsa::Archive::new(version, kind);
        archive
            .insert(
                b"readme.txt",
                bethutil::bsa::ArchiveFile::from_contents(version, kind, b"archive member")
                    .expect("build archive member"),
            )
            .expect("insert archive member");
        archive.write_to_path(&archive_path).expect("write archive");

        let extract_operations = crate::profile::quick_task_operations(
            crate::profile::Game::Sse,
            crate::profile::QuickTask::ExtractBsa,
            false,
            true,
        )
        .expect("build quick extraction operations");
        let extract_profile = crate::profile::runtime_profile_for_quick_task(
            crate::profile::Game::Sse,
            extract_operations,
        )
        .expect("build quick extraction profile");
        let extract_report = manager::run_job(
            &[extract_dir.path().to_path_buf()],
            extract_profile,
            Some(crate::profile::QuickTask::ExtractBsa),
            |_| {},
        )
        .expect("preview quick extraction");
        assert_eq!(extract_report.planned, 1);
        assert_eq!(extract_report.failed, 0);
        assert!(archive_path.exists());
        assert!(broken_mesh.exists());

        let create_dir = TempDirectory::new("quick-create-task");
        let create_mesh = create_dir.path().join("meshes/broken.nif");
        fs::create_dir_all(create_mesh.parent().unwrap()).unwrap();
        fs::write(&create_mesh, b"not a mesh").unwrap();
        let create_operations = crate::profile::quick_task_operations(
            crate::profile::Game::Sse,
            crate::profile::QuickTask::CreateBsa,
            false,
            true,
        )
        .expect("build quick creation operations");
        let create_profile = crate::profile::runtime_profile_for_quick_task(
            crate::profile::Game::Sse,
            create_operations,
        )
        .expect("build quick creation profile");
        let create_report = manager::run_job(
            &[create_dir.path().to_path_buf()],
            create_profile,
            Some(crate::profile::QuickTask::CreateBsa),
            |_| {},
        )
        .expect("preview quick archive creation");
        assert_eq!(create_report.failed, 0);
        assert!(create_report.planned > 0);
        assert!(create_mesh.exists());
        assert_eq!(fs::read_dir(create_dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn file_preview_uses_the_same_pack_filter_as_archive_creation() {
        let directory = TempDirectory::new("pack-rule-preview");
        let included_mesh = directory.path().join("meshes/include.nif");
        let excluded_mesh = directory.path().join("meshes/exclude.nif");
        fs::create_dir_all(included_mesh.parent().unwrap()).unwrap();
        fs::write(&included_mesh, b"mesh").unwrap();
        fs::write(&excluded_mesh, b"mesh").unwrap();

        let mut profile = runtime_profile(1, 4, false, false, false);
        let mut excluded = profile.per_file_settings[0].clone();
        excluded.pattern = "meshes/exclude.nif".to_owned();
        excluded.pack = false;
        let mut fallback = profile.per_file_settings[0].clone();
        fallback.pattern = "*".to_owned();
        fallback.pack = true;
        profile.per_file_settings = vec![excluded, fallback];

        let preview = manager::preview_job(&[directory.path().to_path_buf()], &profile, None)
            .expect("build archive inclusion preview");
        let included = preview
            .files
            .examples
            .iter()
            .find(|entry| entry.path == "meshes/include.nif")
            .expect("included mesh sample");
        let excluded = preview
            .files
            .examples
            .iter()
            .find(|entry| entry.path == "meshes/exclude.nif")
            .expect("excluded mesh sample");
        assert_eq!(
            included.pack_selection,
            Some(manager::PackSelection::Selected)
        );
        assert_eq!(
            excluded.pack_selection,
            Some(manager::PackSelection::NotSelected)
        );
        assert_eq!(excluded.rule.number, Some(1));
    }

    #[test]
    fn archive_extraction_preview_and_report_disclose_preserved_files_and_deleted_archive() {
        let directory = TempDirectory::new("extract-preview");
        let archive_path = directory.path().join("main.ba2");
        let existing_path = directory.path().join("meshes/model.nif");
        fs::create_dir_all(existing_path.parent().unwrap()).unwrap();
        fs::write(&existing_path, b"keep existing loose file").unwrap();
        let version = bethutil::bsa::ArchiveVersion::Fo4;
        let kind = bethutil::bsa::ArchiveType::Standard;
        let mut archive = bethutil::bsa::Archive::new(version, kind);
        archive
            .insert(
                b"meshes/model.nif",
                bethutil::bsa::ArchiveFile::from_contents(version, kind, b"archive mesh")
                    .expect("build archive member"),
            )
            .expect("insert archive member");
        archive.write_to_path(&archive_path).expect("write archive");

        let profile = runtime_profile(2, 5, false, false, false);
        let preview = manager::preview_job(&[directory.path().to_path_buf()], &profile, None)
            .expect("preview extraction job");
        assert!(
            preview
                .processing
                .side_effects
                .iter()
                .any(|effect| effect.kind == manager::SideEffectKind::RemoveExtractedArchives)
        );
        assert!(preview.processing.side_effects.iter().any(|effect| {
            effect.kind == manager::SideEffectKind::PreserveExistingFiles && effect.count == Some(1)
        }));
        assert!(archive_path.exists());

        let mut events = Vec::new();
        let report = manager::run_job(&[directory.path().to_path_buf()], profile, None, |event| {
            events.push(event)
        })
        .expect("run extraction job");
        assert_eq!(report.completed, 1);
        assert_eq!(report.skipped, 2);
        assert_eq!(report.failed, 0);
        assert!(!archive_path.exists());
        assert_eq!(
            fs::read(&existing_path).unwrap(),
            b"keep existing loose file"
        );
        assert!(events.iter().any(|event| matches!(
            event,
            manager::RunEvent::BatchOutcome {
                status: manager::WorkStatus::Skipped,
                count: 1,
                ..
            }
        )));
    }

    #[test]
    fn gui_run_report_counts_skips_and_emits_typed_progress() {
        let directory = TempDirectory::new("run-report");
        fs::write(directory.path().join("readme.txt"), b"not a CAO asset").unwrap();
        let mut events = Vec::new();

        let report = manager::run_job(
            &[directory.path().to_path_buf()],
            runtime_profile(0, 4, false, false, false),
            None,
            |event| events.push(event),
        )
        .expect("run selected mod folder");

        assert_eq!(report.completed, 0);
        assert_eq!(report.skipped, 1);
        assert_eq!(report.failed, 0);
        assert!(events.iter().any(|event| matches!(
            event,
            manager::RunEvent::Progress {
                stage: manager::RunStage::Processing,
                total: Some(1),
                ..
            }
        )));
        assert!(events.iter().any(|event| matches!(
            event,
            manager::RunEvent::ItemFinished(outcome)
                if outcome.status == manager::WorkStatus::Skipped
        )));
    }

    #[test]
    fn cancelled_gui_run_returns_partial_results_without_starting_more_work() {
        let directory = TempDirectory::new("cancel-run");
        fs::write(directory.path().join("readme.txt"), b"not a CAO asset").unwrap();
        let cancellation = Arc::new(AtomicBool::new(true));
        let mut events = Vec::new();

        let report = manager::run_job_cancellable(
            &[directory.path().to_path_buf()],
            runtime_profile(0, 4, false, false, false),
            None,
            cancellation,
            |event| events.push(event),
        )
        .expect("cancel the run before work starts");

        assert!(report.cancelled);
        assert_eq!(report.completed, 0);
        assert_eq!(report.skipped, 0);
        assert!(events.iter().any(|event| matches!(
            event,
            manager::RunEvent::StageChanged {
                stage: manager::RunStage::Cancelled,
                ..
            }
        )));
    }

    #[test]
    fn manager_packs_and_removes_selected_loose_files() {
        let directory = TempDirectory::new("pack");
        let mesh_path = directory.path().join("meshes/model.nif");
        fs::create_dir_all(mesh_path.parent().unwrap()).expect("create mesh directory");
        fs::write(&mesh_path, b"mesh bytes").expect("write mesh");

        manager::run(
            directory.path().to_path_buf(),
            runtime_profile(1, 4, true, true, true),
        )
        .expect("pack mod directory");
        assert!(!mesh_path.exists());
        assert!(!directory.path().join("meshes").exists());
        assert!(
            directory
                .path()
                .join(format!(
                    "{}.bsa",
                    directory.path().file_name().unwrap().to_string_lossy()
                ))
                .exists()
        );
        assert!(
            directory
                .path()
                .join(format!(
                    "{}.override",
                    directory.path().file_name().unwrap().to_string_lossy()
                ))
                .exists()
        );
        let dummy_plugin = directory.path().join(format!(
            "{}.esp",
            directory.path().file_name().unwrap().to_string_lossy()
        ));
        assert_eq!(
            fs::read(dummy_plugin).expect("Bethutil policy creates a dummy plugin"),
            bethutil::bsa::Settings::for_game(bethutil::Game::Sse)
                .dummy_plugin
                .unwrap()
        );
    }

    #[test]
    fn game_codes_match_the_persisted_profile_format() {
        assert_eq!(game_from_code(3), Some(bethutil::Game::Sle));
        assert_eq!(game_from_code(4), Some(bethutil::Game::Sse));
        assert_eq!(game_from_code(u8::MAX), None);
    }
}
