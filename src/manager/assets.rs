use super::*;

pub(super) fn path_bytes(path: &Path) -> Vec<u8> {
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

#[derive(Debug)]
pub(crate) enum AssetResult {
    Skipped,
    NoWork,
    Planned {
        kind: crate::AssetKind,
        description: String,
    },
    Processed {
        description: String,
        output: Vec<u8>,
    },
}

pub(super) fn process_asset(
    relative_path: &Path,
    content: &[u8],
    settings: &RuntimePerFileSettings,
    dry_run: bool,
) -> Result<AssetResult, String> {
    let path_bytes = path_bytes(relative_path);
    let Some(kind) = crate::guess_file_type(&path_bytes) else {
        return Ok(AssetResult::Skipped);
    };
    let level = match kind {
        crate::AssetKind::Mesh => settings.nif_optimize,
        crate::AssetKind::Texture => settings.tex_optimize,
        crate::AssetKind::Animation => settings.hkx_optimize,
    };
    if !level.enabled() {
        return Ok(AssetResult::Skipped);
    }
    let level = if dry_run {
        crate::OptimizationLevel::Preview
    } else {
        level
    };
    match kind {
        crate::AssetKind::Mesh => {
            crate::process_mesh_data(&path_bytes, content, &settings.nif, level)
        }
        crate::AssetKind::Texture => {
            crate::process_texture_data(relative_path, content, &settings.tex, level)
        }
        crate::AssetKind::Animation => crate::process_animation_data(
            relative_path,
            Path::new("data"),
            settings.hkx_target,
            level,
            content,
        ),
    }
}

pub(super) fn collect_files(directory: &Path, output: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            collect_files(&path, output)?;
        } else if fs::metadata(&path).is_ok_and(|metadata| metadata.is_file()) {
            output.push(path);
        }
    }
    Ok(())
}

pub(super) fn is_archive(path: &Path, settings: &BsaSettings) -> bool {
    bethutil::bsa::archive_extension_matches(path, settings)
}

pub(super) fn relative_path(root: &Path, path: &Path) -> PathBuf {
    path.strip_prefix(root).unwrap_or(path).to_path_buf()
}

pub(super) fn add_plugin_info(
    root: &Path,
    profile: &mut RuntimeProfile,
    bsa_settings: &BsaSettings,
) -> Result<(), String> {
    let plugin_extensions = bsa_settings
        .plugin_extensions
        .iter()
        .map(|extension| extension.to_lowercase())
        .collect::<Vec<_>>();
    let mut files = Vec::new();
    collect_files(root, &mut files).map_err(|error| format!("failed to scan plugins: {error}"))?;
    let mut headparts = Vec::new();
    let mut landscapes = Vec::new();
    for path in files {
        if !path.extension().is_some_and(|extension| {
            let extension = format!(".{}", extension.to_string_lossy()).to_lowercase();
            plugin_extensions.contains(&extension)
        }) {
            continue;
        }
        let contents = fs::read(&path)
            .map_err(|error| format!("failed to read plugin {}: {error}", path.display()))?;
        headparts.extend(bethutil::esp::list_headparts_bytes(&contents));
        landscapes.extend(bethutil::esp::list_landscape_textures_bytes(&contents));
    }
    headparts.sort_unstable();
    headparts.dedup();
    landscapes.sort_unstable();
    landscapes.dedup();
    for rule in &mut profile.per_file_settings {
        rule.nif.headpart_meshes.extend(headparts.iter().cloned());
        rule.nif.headpart_meshes.sort_unstable();
        rule.nif.headpart_meshes.dedup();
        rule.tex
            .landscape_textures
            .extend(landscapes.iter().cloned());
        rule.tex.landscape_textures.sort_unstable();
        rule.tex.landscape_textures.dedup();
    }
    Ok(())
}
