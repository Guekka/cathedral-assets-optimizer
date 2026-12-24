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
mod tests;
