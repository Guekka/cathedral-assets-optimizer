use std::{
    fs, io,
    path::{Path, PathBuf},
};

use regex::{Regex, RegexBuilder};

use bethutil::bsa::{
    Archive, BsaSettings, PackSettings, Packer, TransformError, UnpackSettings, find_archive_name,
    list_archives, remake_dummy_plugins, unpack,
};

use crate::{
    NativePath, ProcessResult, RuntimePerFileSettings, RuntimeProfile, Slice, UiCallbacks,
};

#[derive(Clone)]
struct CompiledRule {
    settings: RuntimePerFileSettings,
    pattern: Regex,
}

fn wildcard_regex(pattern: &str) -> String {
    let mut result = String::from("^(?:");
    let mut chars = pattern.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '*' => result.push_str(".*"),
            '?' => result.push('.'),
            '[' => {
                result.push('[');
                if matches!(chars.peek(), Some('!')) {
                    result.push('^');
                    chars.next();
                } else if matches!(chars.peek(), Some('^')) {
                    result.push('\\');
                }
                let mut closed = false;
                for member in chars.by_ref() {
                    result.push(member);
                    if member == ']' {
                        closed = true;
                        break;
                    }
                }
                if !closed {
                    result.push(']');
                }
            }
            _ => result.push_str(&regex::escape(&character.to_string())),
        }
    }
    result.push_str(")$");
    result
}

fn compile_rules(settings: Vec<RuntimePerFileSettings>) -> Result<Vec<CompiledRule>, String> {
    settings
        .into_iter()
        .map(|settings| {
            let pattern = if settings.pattern_type == 0 {
                wildcard_regex(&settings.pattern)
            } else {
                format!("^(?:{})$", settings.pattern)
            };
            let regex = RegexBuilder::new(&pattern)
                .case_insensitive(true)
                .build()
                .map_err(|error| format!("invalid file pattern {}: {error}", settings.pattern))?;
            Ok(CompiledRule {
                settings,
                pattern: regex,
            })
        })
        .collect()
}

pub(super) fn validate_profile_rules(settings: Vec<RuntimePerFileSettings>) -> Result<(), String> {
    compile_rules(settings).map(|_| ())
}

fn detect_manager(directory: &Path) -> io::Result<u8> {
    if directory.join("ForceProcess.cao").exists() {
        return Ok(2);
    }
    if directory.join("__vortex_staging_folder").exists() {
        return Ok(0);
    }
    let mut checked_directories = 0;
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        if !fs::metadata(entry.path())?.is_dir() {
            continue;
        }
        if checked_directories == 10 {
            break;
        }
        checked_directories += 1;
        if entry.path().join("meta.ini").exists() {
            return Ok(1);
        }
    }
    Ok(3)
}

fn canonical_path(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "/")
        .trim_matches(|character: char| character.is_whitespace() || character == '\0')
        .to_lowercase()
}

fn settings_for<'a>(rules: &'a [CompiledRule], path: &Path) -> Option<&'a RuntimePerFileSettings> {
    let path = canonical_path(path);
    rules
        .iter()
        .find(|rule| rule.pattern.is_match(&path))
        .map(|rule| &rule.settings)
        .or_else(|| rules.last().map(|rule| &rule.settings))
}

pub(super) fn log(_callbacks: &UiCallbacks, level: u8, message: &str) {
    let level = match level {
        0 => 4,
        1 => 2,
        _ => 6,
    };
    crate::logger::log(level, message, module_path!(), line!());
}

pub(super) fn report_error(callbacks: &UiCallbacks, message: &str) {
    log(callbacks, 1, message);
}

fn is_cancelled(callbacks: &UiCallbacks) -> bool {
    callbacks
        .stop_requested
        .is_some_and(|callback| unsafe { callback(callbacks.context) != 0 })
}

fn emit_files_counted(callbacks: &UiCallbacks, count: usize) {
    if let Some(callback) = callbacks.files_counted {
        unsafe { callback(callbacks.context, count) };
    }
}

fn emit_file_processed(callbacks: &UiCallbacks, path: &Path) {
    if let Some(callback) = callbacks.file_processed {
        let _ = with_native_path(path, |path| unsafe { callback(callbacks.context, path, 1) });
    }
}

fn with_native_path<T>(path: &Path, call: impl FnOnce(NativePath) -> T) -> T {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let bytes = path.as_os_str().as_bytes();
        call(NativePath {
            data: bytes.as_ptr(),
            len: bytes.len(),
        })
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let units = path.as_os_str().encode_wide().collect::<Vec<_>>();
        call(NativePath {
            data: units.as_ptr(),
            len: units.len(),
        })
    }
}

fn path_bytes(path: &Path) -> Vec<u8> {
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

fn result_string(buffer: crate::Buffer) -> String {
    if buffer.data.is_null() || buffer.len == 0 {
        return String::new();
    }
    String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(buffer.data, buffer.len) })
        .into_owned()
}

fn consume_result(mut result: ProcessResult) -> Result<(String, String, Vec<u8>), String> {
    let status = result_string(result.status);
    let steps = result_string(result.steps);
    let error = result_string(result.error);
    let data = if result.data.data.is_null() || result.data.len == 0 {
        Vec::new()
    } else {
        unsafe { std::slice::from_raw_parts(result.data.data, result.data.len) }.to_vec()
    };
    unsafe { crate::free_result(&mut result) };
    if status == "error" {
        Err(error)
    } else {
        Ok((status, steps, data))
    }
}

fn process_asset(
    relative_path: &Path,
    content: &[u8],
    settings: &RuntimePerFileSettings,
    dry_run: bool,
    callbacks: &UiCallbacks,
) -> Result<Option<Vec<u8>>, String> {
    let path_bytes = path_bytes(relative_path);
    let path_slice = Slice {
        data: path_bytes.as_ptr(),
        len: path_bytes.len(),
    };
    let input_slice = Slice {
        data: content.as_ptr(),
        len: content.len(),
    };
    let game_type = unsafe { crate::cao_core_guess_file_type(path_slice) };

    match game_type {
        1 => {
            if settings.nif_optimize == 0 {
                return Ok(None);
            }
            let optimize_type = if dry_run && settings.nif_optimize != 0 {
                1
            } else {
                settings.nif_optimize
            };
            let (status, steps, output) =
                crate::process_mesh_data(&path_bytes, content, &settings.nif, optimize_type)?;
            if status == b"dry_run" {
                log(
                    callbacks,
                    0,
                    &format!("Processing {}. Steps: {steps}", relative_path.display()),
                );
                return Ok(None);
            }
            if status == b"no_work_required" {
                log(
                    callbacks,
                    2,
                    &format!("No work required for {}", relative_path.display()),
                );
                return Ok(None);
            }
            log(
                callbacks,
                0,
                &format!("Processing {}. Steps: {steps}", relative_path.display()),
            );
            Ok(Some(output))
        }
        2 => {
            if settings.tex_optimize == 0 {
                return Ok(None);
            }
            let optimize_type = if dry_run && settings.tex_optimize != 0 {
                1
            } else {
                settings.tex_optimize
            };
            let (status, steps, output) =
                crate::process_texture_data(relative_path, content, &settings.tex, optimize_type)?;
            if status == "dry_run" {
                log(
                    callbacks,
                    0,
                    &format!("Processing {}. Steps: {steps}", relative_path.display()),
                );
                return Ok(None);
            }
            if status == "no_work" {
                log(
                    callbacks,
                    2,
                    &format!("No work required for {}", relative_path.display()),
                );
                return Ok(None);
            }
            if status != "processed" {
                return Err(format!("unexpected texture result status: {status}"));
            }
            log(
                callbacks,
                0,
                &format!("Processing {}. Steps: {steps}", relative_path.display()),
            );
            Ok(Some(output))
        }
        3 => {
            if settings.hkx_optimize == 0 {
                return Ok(None);
            }
            let optimize_type = if dry_run && settings.hkx_optimize != 0 {
                1
            } else {
                settings.hkx_optimize
            };
            let exe_dir = b"data";
            let mut result = ProcessResult::default();
            let initialized = unsafe {
                crate::cao_core_process_animation(
                    path_slice,
                    Slice {
                        data: exe_dir.as_ptr(),
                        len: exe_dir.len(),
                    },
                    settings.hkx_target,
                    optimize_type,
                    input_slice,
                    &mut result,
                )
            };
            if initialized == 0 {
                return Err("Rust animation backend could not initialize".to_owned());
            }
            let (status, steps, output) = consume_result(result)?;
            if status == "dry_run" {
                log(callbacks, 0, &steps);
                return Ok(None);
            }
            if status == "no_work" {
                return Ok(None);
            }
            if status != "processed" {
                return Err(format!("unexpected animation result status: {status}"));
            }
            Ok(Some(output))
        }
        _ => Ok(None),
    }
}

fn collect_files(directory: &Path, output: &mut Vec<PathBuf>) -> io::Result<()> {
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

fn is_archive(path: &Path, settings: &BsaSettings) -> bool {
    bethutil::bsa::archive_extension_matches(path, settings)
}

fn relative_path(root: &Path, path: &Path) -> PathBuf {
    path.strip_prefix(root).unwrap_or(path).to_path_buf()
}

fn add_plugin_info(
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
        let Ok(contents) = fs::read(&path) else {
            continue;
        };
        headparts.extend(crate::esp::list_headparts_bytes(&contents));
        landscapes.extend(crate::esp::list_landscape_textures_bytes(&contents));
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

fn mark_bad_archive(path: &Path, callbacks: &UiCallbacks) {
    let mut bad_path = path.to_path_buf();
    bad_path.push(".caobad");
    log(
        callbacks,
        1,
        &format!("Archive {} is too large; renaming it", path.display()),
    );
    if let Err(error) = fs::rename(path, &bad_path) {
        log(
            callbacks,
            1,
            &format!(
                "Failed to rename archive to {}: {error}",
                bad_path.display()
            ),
        );
    }
}

fn write_archive_atomic(archive: &Archive, path: &Path) -> Result<(), String> {
    let mut temp = path.file_name().unwrap_or_default().to_os_string();
    temp.push(".tmp");
    let temp_path = path.with_file_name(temp);
    let _ = fs::remove_file(&temp_path);
    archive
        .write_to_path(&temp_path)
        .map_err(|error| error.to_string())?;
    Archive::open(&temp_path).map_err(|error| error.to_string())?;
    if cfg!(windows) && path.exists() {
        fs::remove_file(path).map_err(|error| error.to_string())?;
    }
    fs::rename(&temp_path, path).map_err(|error| error.to_string())
}

fn process_archive(
    archive_path: &Path,
    profile: &RuntimeProfile,
    bsa_settings: &BsaSettings,
    rules: &[CompiledRule],
    callbacks: &UiCallbacks,
) {
    let Ok(metadata) = fs::metadata(archive_path) else {
        return;
    };
    if metadata.len() > bsa_settings.max_size {
        mark_bad_archive(archive_path, callbacks);
        return;
    }
    let mut archive = match Archive::open(archive_path) {
        Ok(archive) => archive,
        Err(error) => {
            log(
                callbacks,
                1,
                &format!("Failed to read archive {}: {error}", archive_path.display()),
            );
            return;
        }
    };
    let original_version = archive.version();
    let transformed = archive.transform_files(bsa_settings.version, |entry| {
        if is_cancelled(callbacks) {
            return Err("cancelled".to_owned());
        }
        let relative = PathBuf::from(String::from_utf8_lossy(entry.path()).replace('\\', "/"));
        let bytes = entry.file().contents().map_err(|error| error.to_string())?;
        match process_asset(
            &relative,
            &bytes,
            settings_for(rules, &relative).expect("run config has a base per-file rule"),
            profile.dry_run,
            callbacks,
        ) {
            Ok(Some(output)) => {
                entry
                    .file_mut()
                    .replace_contents(&output)
                    .map_err(|error| error.to_string())?;
                emit_file_processed(callbacks, &relative);
                Ok(true)
            }
            Ok(None) => {
                emit_file_processed(callbacks, &relative);
                Ok(false)
            }
            Err(error) => {
                log(
                    callbacks,
                    1,
                    &format!("Failed to process {}: {error}", relative.display()),
                );
                emit_file_processed(callbacks, &relative);
                Ok(false)
            }
        }
    });
    let summary = match transformed {
        Ok(summary) => summary,
        Err(TransformError::Archive(error)) => {
            log(
                callbacks,
                1,
                &format!("Failed to transform archive: {error}"),
            );
            return;
        }
        Err(TransformError::Callback(error)) => {
            if error != "cancelled" {
                log(
                    callbacks,
                    1,
                    &format!("Failed to transform archive: {error}"),
                );
            }
            return;
        }
    };
    if summary.file_size > bsa_settings.max_size {
        log(
            callbacks,
            1,
            &format!(
                "Archive {} became too large; ignoring it",
                archive_path.display()
            ),
        );
        return;
    }
    if summary.files_changed || summary.version != original_version {
        let mut output_path = archive_path.to_path_buf();
        output_path.set_extension(bsa_settings.extension.trim_start_matches('.'));
        if let Err(error) = write_archive_atomic(&archive, &output_path) {
            log(
                callbacks,
                1,
                &format!("Failed to write archive {}: {error}", output_path.display()),
            );
            return;
        }
        if output_path != archive_path {
            let _ = fs::remove_file(archive_path);
        }
    }
}

fn process_loose_file(
    root: &Path,
    path: &Path,
    rules: &[CompiledRule],
    dry_run: bool,
    callbacks: &UiCallbacks,
) {
    let relative = relative_path(root, path);
    let content = match fs::read(path) {
        Ok(content) => content,
        Err(error) => {
            log(
                callbacks,
                1,
                &format!("Failed to read {}: {error}", relative.display()),
            );
            emit_file_processed(callbacks, &relative);
            return;
        }
    };
    let settings = settings_for(rules, &relative).expect("run config has a base per-file rule");
    match process_asset(&relative, &content, settings, dry_run, callbacks) {
        Ok(Some(output)) if !dry_run => {
            if let Err(error) = fs::write(path, output) {
                log(
                    callbacks,
                    1,
                    &format!("Failed to write {}: {error}", relative.display()),
                );
            }
        }
        Ok(_) => {}
        Err(error) => log(
            callbacks,
            1,
            &format!("Failed to process {}: {error}", relative.display()),
        ),
    }
    emit_file_processed(callbacks, &relative);
}

fn pack_directory(
    root: &Path,
    profile: &RuntimeProfile,
    bsa_settings: &BsaSettings,
    rules: &[CompiledRule],
    callbacks: &UiCallbacks,
) -> Result<(), String> {
    let filter_rules = rules.to_vec();
    let pack_settings = PackSettings {
        input_dir: root.to_path_buf(),
        version: bsa_settings.version,
        max_size: bsa_settings.max_size,
        has_texture_archive: bsa_settings.has_texture_version,
        compress: profile.bsa_allow_compression,
        standard_files: bsa_settings.standard_files.clone(),
        texture_files: bsa_settings.texture_files.clone(),
        incompressible_files: bsa_settings.incompressible_files.clone(),
        file_filter: Some(Box::new(move |path| {
            settings_for(&filter_rules, path).is_none_or(|settings| settings.pack)
        })),
    };
    let packer = Packer::new(pack_settings).map_err(|error| error.to_string())?;
    for archive in packer {
        if is_cancelled(callbacks) {
            return Ok(());
        }
        let archive = archive.map_err(|error| error.to_string())?;
        let archive_path = find_archive_name(root, bsa_settings, archive.archive_type())
            .ok_or_else(|| "no unique archive name is available".to_owned())?;
        archive
            .write_to_path(&archive_path)
            .map_err(|error| error.to_string())?;
        let written = Archive::open(&archive_path).map_err(|error| {
            let _ = fs::remove_file(&archive_path);
            error.to_string()
        })?;
        if profile.bsa_remove_files {
            let paths = written
                .files()
                .map(|path| PathBuf::from(String::from_utf8_lossy(path).replace('\\', "/")))
                .collect::<Vec<_>>();
            drop(written);
            let removed =
                crate::remove_packed_files(root, &paths).map_err(|error| error.to_string())?;
            log(
                callbacks,
                0,
                &format!(
                    "Attempted to remove {} files, {removed} were removed",
                    paths.len()
                ),
            );
        }
        if profile.bsa_make_overrides {
            crate::create_override(&archive_path).map_err(|error| error.to_string())?;
        }
    }
    if profile.bsa_make_dummy_plugins {
        remake_dummy_plugins(root, bsa_settings);
    }
    Ok(())
}

fn unpack_directory(
    root: &Path,
    bsa_settings: &BsaSettings,
    callbacks: &UiCallbacks,
) -> Result<usize, String> {
    let archives = list_archives(root, bsa_settings);
    if archives.is_empty() {
        log(callbacks, 0, "No archives found to extract");
        return Ok(0);
    }
    emit_files_counted(callbacks, archives.len());

    let mut extracted = 0;
    for archive_path in archives {
        if is_cancelled(callbacks) {
            break;
        }
        let result = unpack(UnpackSettings {
            archive_path: archive_path.clone(),
            extract_to_dir: None,
            remove_archive: true,
            overwrite_existing: false,
        });
        emit_file_processed(callbacks, &archive_path);
        match result {
            Ok(()) => extracted += 1,
            Err(error) => log(
                callbacks,
                1,
                &format!(
                    "Failed to unpack archive {}: {error}",
                    archive_path.display()
                ),
            ),
        }
    }
    Ok(extracted)
}

fn run_mod(
    root: &Path,
    profile: &mut RuntimeProfile,
    bsa_settings: &BsaSettings,
    rules: &[CompiledRule],
    callbacks: &UiCallbacks,
) -> Result<(), String> {
    add_plugin_info(root, profile, bsa_settings)?;
    if is_cancelled(callbacks) {
        return Ok(());
    }
    if profile.bsa_operation == 2 && !profile.dry_run {
        match unpack_directory(root, bsa_settings, callbacks) {
            Ok(count) => log(callbacks, 0, &format!("Extracted {count} archives")),
            Err(error) => log(
                callbacks,
                1,
                &format!("Failed to extract archives: {error}"),
            ),
        }
    }

    let mut files = Vec::new();
    collect_files(root, &mut files)
        .map_err(|error| format!("failed to scan mod files: {error}"))?;
    let total = files
        .iter()
        .map(|path| {
            if is_archive(path, bsa_settings) {
                Archive::open(path)
                    .map(|archive| archive.entries().len())
                    .unwrap_or(0)
            } else {
                1
            }
        })
        .sum();
    emit_files_counted(callbacks, total);

    for path in files {
        if is_cancelled(callbacks) {
            return Ok(());
        }
        if is_archive(&path, bsa_settings) {
            process_archive(&path, profile, bsa_settings, rules, callbacks);
            continue;
        }
        process_loose_file(root, &path, rules, profile.dry_run, callbacks);
    }
    if is_cancelled(callbacks) {
        return Ok(());
    }
    if profile.bsa_operation == 1 && !profile.dry_run {
        pack_directory(root, profile, bsa_settings, rules, callbacks)?;
    }
    Ok(())
}

pub(super) fn run(
    input_path: PathBuf,
    mut profile: RuntimeProfile,
    callbacks: &UiCallbacks,
) -> Result<(), String> {
    let started = std::time::Instant::now();
    log(
        callbacks,
        0,
        &format!("Processing mod: {}", input_path.display()),
    );
    log(callbacks, 0, "Beginning optimization");
    let result = (|| {
        let game = crate::game_from_code(profile.target_game)
            .ok_or_else(|| format!("unknown target game: {}", profile.target_game))?;
        let bsa_settings = BsaSettings::for_game(game);
        let rules = compile_rules(profile.per_file_settings.clone())?;
        if rules.is_empty() {
            return Err("CAO run config must include a base per-file rule".to_owned());
        }
        match profile.optimization_mode {
            0 => run_mod(&input_path, &mut profile, &bsa_settings, &rules, callbacks),
            1 => {
                let manager = detect_manager(&input_path)
                    .map_err(|error| format!("failed to detect mod manager: {error}"))?;
                log(
                    callbacks,
                    0,
                    &format!(
                        "Processing several mods in {} (manager {manager})",
                        input_path.display()
                    ),
                );
                for entry in fs::read_dir(&input_path)
                    .map_err(|error| format!("failed to enumerate mod directories: {error}"))?
                {
                    if is_cancelled(callbacks) {
                        return Ok(());
                    }
                    let entry =
                        entry.map_err(|error| format!("failed to read mod entry: {error}"))?;
                    let path = entry.path();
                    if !fs::metadata(&path)
                        .map_err(|error| format!("failed to inspect mod entry: {error}"))?
                        .is_dir()
                    {
                        continue;
                    }
                    run_mod(&path, &mut profile, &bsa_settings, &rules, callbacks)?;
                }
                Ok(())
            }
            _ => Err(format!(
                "unknown CAO optimization mode: {}",
                profile.optimization_mode
            )),
        }
    })();
    log(
        callbacks,
        0,
        &format!("Finished. Elapsed time: {}s", started.elapsed().as_secs()),
    );
    result
}
