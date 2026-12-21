use std::{
    collections::HashMap,
    ffi::c_void,
    fs, io,
    mem::size_of,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    ptr, slice,
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};

use serde::Deserialize;

mod cli;
mod esp;
mod logger;
mod profile;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Slice {
    data: *const u8,
    len: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SliceArray {
    data: *const Slice,
    len: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Buffer {
    data: *mut u8,
    len: usize,
}

impl Default for Buffer {
    fn default() -> Self {
        Self {
            data: ptr::null_mut(),
            len: 0,
        }
    }
}

#[repr(C)]
#[derive(Default)]
pub struct ProcessResult {
    status: Buffer,
    data: Buffer,
    steps: Buffer,
    error: Buffer,
    error_code: i32,
    error_category: u8,
}

#[derive(Clone, Deserialize)]
struct RuntimePerFileSettings {
    pack: bool,
    pattern: String,
    pattern_type: u8,
    tex_optimize: u8,
    tex: RuntimeTextureSettings,
    nif_optimize: u8,
    nif: RuntimeMeshSettings,
    hkx_optimize: u8,
    hkx_target: u8,
}

#[derive(Clone, Deserialize)]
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

#[derive(Clone, Deserialize)]
struct RuntimeMeshSettings {
    target_game: u8,
    rename_referenced_textures: bool,
    optimize: bool,
    headpart_meshes: Vec<String>,
}

#[derive(Clone, Deserialize)]
struct RuntimeProfile {
    optimization_mode: u8,
    bsa_operation: u8,
    bsa_make_dummy_plugins: bool,
    bsa_remove_files: bool,
    bsa_allow_compression: bool,
    bsa_make_overrides: bool,
    dry_run: bool,
    target_game: u8,
    per_file_settings: Vec<RuntimePerFileSettings>,
}

unsafe fn read_slice<'a>(value: Slice) -> Result<&'a [u8], &'static str> {
    if value.len == 0 {
        return Ok(&[]);
    }
    if value.data.is_null() || value.len > isize::MAX as usize {
        return Err("invalid byte range passed to CAO Rust backend");
    }
    // The C++ caller retains all input ranges for this synchronous call.
    Ok(unsafe { slice::from_raw_parts(value.data, value.len) })
}

/// Initializes Rust's rolling console/file logger in CAO's state directory.
#[unsafe(no_mangle)]
pub extern "C" fn cao_core_log_init() -> u8 {
    match catch_unwind(AssertUnwindSafe(logger::init)) {
        Ok(Ok(())) => 1,
        Ok(Err(_)) | Err(_) => 0,
    }
}

/// Writes one log record using Rust-owned severity, timestamp, and line formatting.
///
/// # Safety
/// The byte slices must remain valid for this synchronous call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cao_core_log_message(
    level: u8,
    message: Slice,
    function: Slice,
    line: u32,
) -> u8 {
    let message = match unsafe { read_slice(message) } {
        Ok(message) => String::from_utf8_lossy(message),
        Err(_) => return 0,
    };
    let function = match unsafe { read_slice(function) } {
        Ok(function) => String::from_utf8_lossy(function),
        Err(_) => return 0,
    };
    match catch_unwind(AssertUnwindSafe(|| {
        logger::log(level, &message, &function, line)
    })) {
        Ok(true) => 1,
        Ok(false) | Err(_) => 0,
    }
}

fn into_buffer(bytes: Vec<u8>) -> Buffer {
    let boxed = bytes.into_boxed_slice();
    let len = boxed.len();
    Buffer {
        data: Box::into_raw(boxed).cast::<u8>(),
        len,
    }
}

fn set_error(result: &mut ProcessResult, message: impl Into<String>) {
    result.status = into_buffer(b"error".to_vec());
    result.error = into_buffer(message.into().into_bytes());
    result.error_code = 1;
    result.error_category = 0;
}

/// Classifies a file by its final extension: 1=NIF, 2=texture, 3=HKX, 0=other.
///
/// # Safety
/// `path` must describe a readable byte range for this call.
pub(crate) unsafe fn cao_core_guess_file_type(path: Slice) -> u8 {
    let Ok(path) = (unsafe { read_slice(path) }) else {
        return 0;
    };
    let Some(name) = path.rsplit(|byte| *byte == b'/' || *byte == b'\\').next() else {
        return 0;
    };
    let Some(dot) = name.iter().rposition(|byte| *byte == b'.') else {
        return 0;
    };
    if dot == 0 && !name[1..].contains(&b'.') {
        return 0;
    }
    let extension = &name[dot..];
    if extension.eq_ignore_ascii_case(b".nif") {
        1
    } else if extension.eq_ignore_ascii_case(b".dds") || extension.eq_ignore_ascii_case(b".tga") {
        2
    } else if extension.eq_ignore_ascii_case(b".hkx") {
        3
    } else {
        0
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

fn set_status(result: &mut ProcessResult, status: &'static [u8], steps: String, data: Vec<u8>) {
    result.status = into_buffer(status.to_vec());
    if !steps.is_empty() {
        result.steps = into_buffer(steps.into_bytes());
    }
    if !data.is_empty() {
        result.data = into_buffer(data);
    }
}

fn set_error_code(result: &mut ProcessResult, code: i32, category: u8, message: impl Into<String>) {
    set_error(result, message);
    result.error_code = code.max(1);
    result.error_category = category;
}

#[cfg(test)]
fn native_path(bytes: &[u8]) -> Result<PathBuf, String> {
    #[cfg(unix)]
    {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        Ok(PathBuf::from(OsStr::from_bytes(bytes)))
    }
    #[cfg(not(unix))]
    {
        let value = std::str::from_utf8(bytes)
            .map_err(|_| "filesystem path was not valid UTF-8".to_owned())?;
        Ok(PathBuf::from(value))
    }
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

/// Completes CAO's BSA post-write actions: remove packed loose files and create an override marker.
///
/// # Safety
/// All byte slices and the path list must remain readable for this call. `removed_count` and
/// `result` must point to writable storage; `result` must be zero-initialized or already freed.
#[cfg(test)]
#[cfg(test)]
pub(crate) unsafe fn cao_core_finalize_bsa_write(
    directory: Slice,
    archive_path: Slice,
    packed_paths: *const Slice,
    packed_paths_len: usize,
    remove_files: u8,
    make_override: u8,
    removed_count: *mut usize,
    result: *mut ProcessResult,
) -> u8 {
    if result.is_null() || removed_count.is_null() {
        return 0;
    }
    let result = unsafe { &mut *result };
    let removed_count = unsafe { &mut *removed_count };
    *result = ProcessResult::default();
    *removed_count = 0;

    let directory = match unsafe { read_slice(directory) }
        .and_then(|bytes| native_path(bytes).map_err(|_| "invalid mod directory path"))
    {
        Ok(path) => path,
        Err(error) => {
            set_error(result, error);
            return 1;
        }
    };
    let archive_path = match unsafe { read_slice(archive_path) }
        .and_then(|bytes| native_path(bytes).map_err(|_| "invalid archive path"))
    {
        Ok(path) => path,
        Err(error) => {
            set_error(result, error);
            return 1;
        }
    };

    let paths = if packed_paths_len == 0 {
        &[][..]
    } else {
        if packed_paths.is_null() || packed_paths_len > isize::MAX as usize / size_of::<Slice>() {
            set_error(
                result,
                "invalid packed path list passed to CAO Rust backend",
            );
            return 1;
        }
        unsafe { slice::from_raw_parts(packed_paths, packed_paths_len) }
    };
    let packed_paths = match paths
        .iter()
        .map(|path| {
            unsafe { read_slice(*path) }
                .and_then(|bytes| native_path(bytes).map_err(|_| "invalid packed path"))
        })
        .collect::<Result<Vec<_>, _>>()
    {
        Ok(paths) => paths,
        Err(error) => {
            set_error(result, error);
            return 1;
        }
    };

    let outcome = catch_unwind(AssertUnwindSafe(|| {
        if remove_files != 0 {
            *removed_count = remove_packed_files(&directory, &packed_paths)?;
        }
        if make_override != 0 {
            create_override(&archive_path)?;
        }
        Ok::<(), io::Error>(())
    }));
    match outcome {
        Ok(Ok(())) => set_status(result, b"done", String::new(), Vec::new()),
        Ok(Err(error)) => set_error_code(
            result,
            error.raw_os_error().unwrap_or(1),
            2,
            format!("BSA output finalization failed: {error}"),
        ),
        Err(_) => set_error(result, "Rust BSA finalizer panicked"),
    }
    1
}

#[cfg(windows)]
type NativePathUnit = u16;
#[cfg(unix)]
type NativePathUnit = u8;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NativePath {
    data: *const NativePathUnit,
    len: usize,
}

type StopRequested = unsafe extern "C" fn(*mut c_void) -> u8;
type FilesCounted = unsafe extern "C" fn(*mut c_void, usize);
type FileProcessed = unsafe extern "C" fn(*mut c_void, NativePath, usize);
type JsonOutput = unsafe extern "C" fn(*mut c_void, Slice);

#[repr(C)]
pub struct UiCallbacks {
    context: *mut c_void,
    stop_requested: Option<StopRequested>,
    files_counted: Option<FilesCounted>,
    file_processed: Option<FileProcessed>,
}

/// Runs a non-GUI command using Rust's CLI parser, profile/settings store, logger,
/// and manager orchestration.
///
/// # Errors
/// Returns argument, profile-loading, or logger initialization failures.
pub fn run_cli_with_arguments(arguments: &[String]) -> Result<(), String> {
    let plan = cli::parse_arguments(arguments);
    match cli::launch_mode(&plan) {
        cli::CliLaunchMode::Gui => return Err(cli::CliError::NotCliLaunch.to_string()),
        cli::CliLaunchMode::Error => {
            let Err(error) = plan else {
                unreachable!("error launch mode has an error plan")
            };
            return Err(error.to_string());
        }
        cli::CliLaunchMode::Cli => {}
    }

    logger::init().map_err(|error| format!("Failed to initialize logging: {error}"))?;
    let callbacks = UiCallbacks {
        context: ptr::null_mut(),
        stop_requested: None,
        files_counted: None,
        file_processed: None,
    };
    cli::run(&plan, &callbacks).map_err(|error| error.to_string())
}

unsafe fn read_string_array(arguments: SliceArray) -> Result<Vec<String>, String> {
    if arguments.len == 0 {
        return Ok(Vec::new());
    }
    if arguments.data.is_null() || arguments.len > isize::MAX as usize / size_of::<Slice>() {
        return Err("invalid argument array passed to Rust CLI".to_owned());
    }
    let arguments = unsafe { slice::from_raw_parts(arguments.data, arguments.len) };
    arguments
        .iter()
        .map(|argument| {
            let bytes = unsafe { read_slice(*argument) }.map_err(str::to_owned)?;
            std::str::from_utf8(bytes)
                .map(str::to_owned)
                .map_err(|error| format!("CLI argument is not valid UTF-8: {error}"))
        })
        .collect()
}

/// Parses the process arguments in Rust and returns 0 for GUI, 1 for CLI, or 2
/// for a parse error. The opaque plan must be passed to `cao_core_cli_run` or
/// `cao_core_cli_drop`.
///
/// # Safety
/// `arguments` must point to a valid array of borrowed UTF-8 slices, and `plan`
/// must point to a caller-owned opaque pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cao_core_cli_prepare(arguments: SliceArray, plan: *mut *mut c_void) -> u8 {
    if plan.is_null() || unsafe { !(*plan).is_null() } {
        return u8::MAX;
    }
    let parsed = match catch_unwind(AssertUnwindSafe(|| unsafe { read_string_array(arguments) })) {
        Ok(Ok(arguments)) => cli::parse_arguments(&arguments),
        Ok(Err(error)) => Err(cli::CliError::InvalidArguments(error)),
        Err(_) => Err(cli::CliError::Internal(
            "Rust CLI argument parsing panicked".to_owned(),
        )),
    };
    let mode = match cli::launch_mode(&parsed) {
        cli::CliLaunchMode::Gui => 0,
        cli::CliLaunchMode::Cli => 1,
        cli::CliLaunchMode::Error => 2,
    };
    unsafe { *plan = Box::into_raw(Box::new(parsed)).cast::<c_void>() };
    mode
}

/// Runs a parsed Rust CLI plan. Errors are returned as `{"error":"..."}` JSON.
/// A parse-error plan returns its stored message without running the manager.
///
/// # Safety
/// `plan`, callbacks, output context, and output callback must remain valid for
/// this synchronous call. The plan must not be used concurrently.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cao_core_cli_run(
    plan: *mut c_void,
    callbacks: *const UiCallbacks,
    output_context: *mut c_void,
    output: Option<JsonOutput>,
) -> u8 {
    if plan.is_null() || output_context.is_null() {
        return 0;
    }
    let Some(output) = output else {
        return 0;
    };
    let empty_callbacks = UiCallbacks {
        context: ptr::null_mut(),
        stop_requested: None,
        files_counted: None,
        file_processed: None,
    };
    let callbacks = if callbacks.is_null() {
        &empty_callbacks
    } else {
        unsafe { &*callbacks }
    };
    let plan = unsafe { &*plan.cast::<cli::CliPlan>() };
    let result = catch_unwind(AssertUnwindSafe(|| cli::run(plan, callbacks)));
    let response = match result {
        Ok(Ok(())) => serde_json::json!({"ok": true}).to_string(),
        Ok(Err(error)) => serde_json::json!({"error": error.to_string()}).to_string(),
        Err(_) => serde_json::json!({"error": "Rust CLI orchestration panicked"}).to_string(),
    };
    unsafe {
        output(
            output_context,
            Slice {
                data: response.as_ptr(),
                len: response.len(),
            },
        );
    }
    1
}

/// Releases an opaque CLI plan created by `cao_core_cli_prepare`.
///
/// # Safety
/// `plan` must be null or a live plan pointer returned by `cao_core_cli_prepare`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cao_core_cli_drop(plan: *mut c_void) {
    if !plan.is_null() {
        drop(unsafe { Box::from_raw(plan.cast::<cli::CliPlan>()) });
    }
}

fn native_path_from_ffi(path: NativePath) -> Result<PathBuf, String> {
    if path.len == 0 {
        return Ok(PathBuf::new());
    }
    if path.data.is_null() || path.len > isize::MAX as usize / size_of::<NativePathUnit>() {
        return Err("invalid native path passed to CAO Rust manager".to_owned());
    }
    #[cfg(unix)]
    {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        let bytes = unsafe { slice::from_raw_parts(path.data, path.len) };
        Ok(PathBuf::from(OsStr::from_bytes(bytes)))
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        let units = unsafe { slice::from_raw_parts(path.data, path.len) };
        Ok(PathBuf::from(std::ffi::OsString::from_wide(units)))
    }
}

mod manager;

/// Runs CAO's full non-GUI manager in Rust. Callbacks are limited to GUI stop/progress/log events.
///
/// # Safety
/// The native path, JSON settings, and GUI callback context must remain valid for this synchronous
/// call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cao_core_run_manager(
    input_path: NativePath,
    settings_json: Slice,
    callbacks: *const UiCallbacks,
) -> u8 {
    if callbacks.is_null() {
        return 0;
    }
    let callbacks = unsafe { &*callbacks };
    let settings_bytes = match unsafe { read_slice(settings_json) } {
        Ok(bytes) => bytes,
        Err(error) => {
            manager::report_error(
                callbacks,
                &format!("invalid CAO profile passed to Rust manager: {error}"),
            );
            return 0;
        }
    };
    let settings = match profile::runtime_profile_from_json(settings_bytes) {
        Ok(settings) => settings,
        Err(profile_error) => match serde_json::from_slice::<RuntimeProfile>(settings_bytes) {
            Ok(settings) => settings,
            Err(runtime_error) => {
                manager::report_error(
                    callbacks,
                    &format!(
                        "invalid CAO profile passed to Rust manager: {profile_error}; legacy runtime config: {runtime_error}"
                    ),
                );
                return 0;
            }
        },
    };
    let input_path = match native_path_from_ffi(input_path) {
        Ok(path) => path,
        Err(error) => {
            manager::report_error(callbacks, &error);
            return 0;
        }
    };
    match catch_unwind(AssertUnwindSafe(|| {
        manager::run(input_path, settings, callbacks)
    })) {
        Ok(Ok(())) => 1,
        Ok(Err(message)) => {
            manager::report_error(callbacks, &message);
            0
        }
        Err(_) => {
            manager::report_error(callbacks, "Rust CAO manager panicked");
            0
        }
    }
}

/// Writes one-shot Rust-owned profile/settings JSON to the callback.
///
/// `request` is 0 for one default profile, 1 for default settings, 2 to normalize
/// persisted profile JSON, 3 to normalize persisted settings JSON, or 4 to
/// create a single-mod profile from a JSON object with `profile` and `path`
/// fields. Requests 7 and 8 resolve config and state paths; request 14 loads and
/// normalizes a profile file. Mutable settings operations use the persistent
/// settings-store handle. Operation errors are returned as
/// `{"__cao_error":"..."}` JSON. The callback receives borrowed bytes valid only
/// for this synchronous call.
///
/// # Safety
/// `input_json`, `context`, and `output` must be valid for this call and the
/// callback must not retain the supplied byte range.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cao_core_profile_json(
    request: u8,
    target_game: u8,
    input_json: Slice,
    context: *mut c_void,
    output: Option<JsonOutput>,
) -> u8 {
    let Some(output) = output else {
        return 0;
    };
    if context.is_null() {
        return 0;
    }
    let input = match unsafe { read_slice(input_json) } {
        Ok(input) => input,
        Err(_) => return 0,
    };

    let response = match catch_unwind(AssertUnwindSafe(|| {
        profile::profile_json(request, target_game, input)
    })) {
        Ok(Ok(json)) => json,
        Ok(Err(error)) => serde_json::json!({"__cao_error": error}).to_string(),
        Err(_) => {
            serde_json::json!({"__cao_error": "Rust settings operation panicked"}).to_string()
        }
    };
    unsafe {
        output(
            context,
            Slice {
                data: response.as_ptr(),
                len: response.len(),
            },
        );
    }
    1
}

/// Owns one CAO settings store for the lifetime of the caller's opaque handle.
///
/// Requests: 0 initialize from a settings JSON snapshot, 1 drop, 2 get a
/// snapshot, 3 persist, 4 get the current profile, 5 initialize defaults, 6 load
/// the settings file, and 7-18 execute profile/per-file/GUI settings commands.
///
/// # Safety
/// `store` must point to a caller-owned opaque pointer. Input and callback ranges
/// must remain valid during this synchronous call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cao_core_settings_store(
    store: *mut *mut c_void,
    request: u8,
    input_json: Slice,
    context: *mut c_void,
    output: Option<JsonOutput>,
) -> u8 {
    if store.is_null() {
        return 0;
    }
    if request == 1 {
        let current = unsafe { *store };
        if !current.is_null() {
            drop(unsafe { Box::from_raw(current.cast::<profile::SettingsStore>()) });
            unsafe { *store = ptr::null_mut() };
        }
        return 1;
    }

    let Some(output) = output else {
        return 0;
    };
    if context.is_null() {
        return 0;
    }
    let input = match unsafe { read_slice(input_json) } {
        Ok(input) => input,
        Err(_) => return 0,
    };

    let response = match catch_unwind(AssertUnwindSafe(|| {
        let current = unsafe { *store };
        if matches!(request, 0 | 5 | 6) {
            if !current.is_null() {
                return Err("Rust settings store is already initialized".to_owned());
            }
            let settings = match request {
                0 => profile::settings_store_from_json(input)?,
                5 => profile::settings_store_default()?,
                6 => profile::settings_store_from_file()?,
                _ => unreachable!("initialized request was validated"),
            };
            let boxed = Box::new(settings);
            let pointer = Box::into_raw(boxed);
            unsafe { *store = pointer.cast::<c_void>() };
            return profile::settings_store_snapshot(unsafe { &*pointer });
        }
        if current.is_null() {
            return Err("Rust settings store is not initialized".to_owned());
        }
        let current = unsafe { &mut *current.cast::<profile::SettingsStore>() };
        match request {
            2 => profile::settings_store_snapshot(current),
            3 => profile::settings_store_save(current),
            4 => profile::settings_store_current_profile(current),
            7..=18 => profile::settings_store_command(current, request, input),
            other => Err(format!("unknown Rust settings store request: {other}")),
        }
    })) {
        Ok(Ok(response)) => response,
        Ok(Err(error)) => serde_json::json!({"__cao_error": error}).to_string(),
        Err(_) => serde_json::json!({"__cao_error": "Rust settings store panicked"}).to_string(),
    };

    unsafe {
        output(
            context,
            Slice {
                data: response.as_ptr(),
                len: response.len(),
            },
        );
    }
    1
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

const LE_TO_SE: u8 = 1;
const SE_TO_LE: u8 = 2;

#[derive(Clone, Copy)]
enum Converter {
    LeToSe,
    SeToLe,
}

impl Converter {
    const fn mask(self) -> u8 {
        match self {
            Self::LeToSe => LE_TO_SE,
            Self::SeToLe => SE_TO_LE,
        }
    }

    const fn executable(self) -> &'static str {
        match self {
            Self::LeToSe if cfg!(unix) => "hkx32to64",
            Self::LeToSe => "hkx32to64.exe",
            Self::SeToLe => "hkx64to32.exe",
        }
    }

    const fn output_name(self) -> &'static str {
        match self {
            Self::LeToSe => "OUTFILE64.hkx",
            Self::SeToLe => "OUTFILE32.hkx",
        }
    }

    const fn required_files(self) -> &'static [&'static str] {
        match self {
            Self::LeToSe if cfg!(unix) => &["hkx32to64.exe"],
            Self::LeToSe => &[],
            Self::SeToLe => &["filters", "hctFilterManager.dll", "32ref.hko"],
        }
    }

    const fn supported_on_this_os(self) -> bool {
        match self {
            Self::LeToSe => true,
            Self::SeToLe => !cfg!(unix),
        }
    }
}

#[derive(Debug)]
enum AnimationError {
    NoAppropriateExe,
    ExeFailed,
    NoExeFound,
    OsNotSupported,
    NoOutputFile,
    Io(io::Error),
}

impl AnimationError {
    fn ffi_parts(&self) -> (i32, u8, String) {
        match self {
            Self::NoAppropriateExe => (2, 1, "no appropriate animation converter found".into()),
            Self::ExeFailed => (3, 1, "animation converter failed".into()),
            Self::NoExeFound => (4, 1, "no animation converter found".into()),
            Self::OsNotSupported => (
                5,
                1,
                "animation converter is not supported on this OS".into(),
            ),
            Self::NoOutputFile => (
                6,
                1,
                "animation converter did not produce an output file".into(),
            ),
            Self::Io(error) => (
                error.raw_os_error().unwrap_or(1),
                2,
                format!("animation converter I/O failed: {error}"),
            ),
        }
    }
}

fn path_from_bytes(bytes: &[u8]) -> Result<PathBuf, AnimationError> {
    #[cfg(unix)]
    {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        Ok(PathBuf::from(OsStr::from_bytes(bytes)))
    }
    #[cfg(not(unix))]
    {
        let value = std::str::from_utf8(bytes).map_err(|_| {
            AnimationError::Io(io::Error::new(
                io::ErrorKind::InvalidInput,
                "animation path is not valid UTF-8",
            ))
        })?;
        Ok(PathBuf::from(value))
    }
}

fn absolute_path(path: &Path) -> Result<PathBuf, AnimationError> {
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .map_err(AnimationError::Io)
    }
}

fn detect_converters(exe_dir: &Path) -> Result<u8, AnimationError> {
    let exe_dir = absolute_path(exe_dir)?;
    let mut available = 0;
    for converter in [Converter::LeToSe, Converter::SeToLe] {
        if exe_dir.join(converter.executable()).exists() {
            available |= converter.mask();
        }
    }
    if available == 0 {
        return Err(AnimationError::NoExeFound);
    }
    Ok(available)
}

fn converter_for(game: u8) -> Result<Converter, AnimationError> {
    match game {
        3 => Ok(Converter::SeToLe),
        4 => Ok(Converter::LeToSe),
        _ => Err(AnimationError::NoAppropriateExe),
    }
}

static WORKING_DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

struct WorkingDirectory(PathBuf);

impl WorkingDirectory {
    fn create() -> Result<Self, AnimationError> {
        let parent = std::env::temp_dir();
        loop {
            let id = WORKING_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!("TEMPDIR_cao_hkx_{}_{}", std::process::id(), id));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(AnimationError::Io(error)),
            }
        }
    }
}

impl Drop for WorkingDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn link_or_copy(source: &Path, destination: &Path) -> io::Result<()> {
    if source.is_dir() {
        fs::create_dir_all(destination)?;
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            link_or_copy(&entry.path(), &destination.join(entry.file_name()))?;
        }
    } else {
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        match fs::hard_link(source, destination) {
            Ok(()) => {}
            Err(_) => {
                fs::copy(source, destination)?;
            }
        }
    }
    Ok(())
}

fn run_converter(
    exe_dir: &Path,
    work_dir: &Path,
    converter: Converter,
) -> Result<(), AnimationError> {
    let mut command = Command::new(exe_dir.join(converter.executable()));
    command
        .current_dir(work_dir)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .arg("input.hkx");
    if matches!(converter, Converter::SeToLe) {
        command.args(["-s", "32ref.hko"]);
    }

    let mut child = command.spawn().map_err(AnimationError::Io)?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = child.try_wait().map_err(AnimationError::Io)? {
            return if status.success() {
                Ok(())
            } else {
                Err(AnimationError::ExeFailed)
            };
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(AnimationError::ExeFailed);
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn convert_animation(
    exe_dir: &Path,
    available: u8,
    target_game: u8,
    input: &[u8],
) -> Result<Vec<u8>, AnimationError> {
    let converter = converter_for(target_game)?;
    if available & converter.mask() == 0 {
        return Err(AnimationError::NoAppropriateExe);
    }
    if !converter.supported_on_this_os() {
        return Err(AnimationError::OsNotSupported);
    }

    let exe_dir = absolute_path(exe_dir)?;
    let working = WorkingDirectory::create()?;
    for required in converter.required_files() {
        link_or_copy(&exe_dir.join(required), &working.0.join(required))
            .map_err(AnimationError::Io)?;
    }
    fs::write(working.0.join("input.hkx"), input).map_err(AnimationError::Io)?;
    run_converter(&exe_dir, &working.0, converter)?;
    let output = working.0.join(converter.output_name());
    if !output.exists() {
        return Err(AnimationError::NoOutputFile);
    }
    fs::read(output).map_err(AnimationError::Io)
}

/// Converts Havok animation bytes with CAO's configured data-folder tools.
///
/// # Safety
/// All byte ranges must remain readable for this call. `result` must be writable and zero-
/// initialized or previously freed with `free_result`.
pub(crate) unsafe fn cao_core_process_animation(
    path: Slice,
    exe_dir: Slice,
    target_game: u8,
    optimize_type: u8,
    input: Slice,
    result: *mut ProcessResult,
) -> u8 {
    if result.is_null() {
        return 0;
    }
    let result = unsafe { &mut *result };
    *result = ProcessResult::default();
    if optimize_type == 0 {
        set_status(result, b"no_work", String::new(), Vec::new());
        return 1;
    }

    let exe_dir_bytes = match unsafe { read_slice(exe_dir) } {
        Ok(path) => path,
        Err(error) => {
            set_error(result, error);
            return 1;
        }
    };
    let path_bytes = match unsafe { read_slice(path) } {
        Ok(path) => path,
        Err(error) => {
            set_error(result, error);
            return 1;
        }
    };
    let exe_dir = match path_from_bytes(exe_dir_bytes) {
        Ok(path) => path,
        Err(error) => {
            let (code, category, message) = error.ffi_parts();
            set_error_code(result, code, category, message);
            return 1;
        }
    };

    let outcome = catch_unwind(AssertUnwindSafe(|| {
        let available = detect_converters(&exe_dir)?;
        if optimize_type == 1 {
            let path = String::from_utf8_lossy(path_bytes);
            return Ok::<_, AnimationError>((
                b"dry_run" as &'static [u8],
                format!("{path} might be optimized"),
                Vec::new(),
            ));
        }
        let input = unsafe { read_slice(input) }.map_err(|message| {
            AnimationError::Io(io::Error::new(io::ErrorKind::InvalidInput, message))
        })?;
        let output = convert_animation(&exe_dir, available, target_game, input)?;
        Ok((b"processed" as &'static [u8], String::new(), output))
    }));
    match outcome {
        Ok(Ok((status, steps, data))) => set_status(result, status, steps, data),
        Ok(Err(error)) => {
            let (code, category, message) = error.ffi_parts();
            set_error_code(result, code, category, message);
        }
        Err(_) => set_error(result, "Rust animation backend panicked"),
    }
    1
}

/// Releases result buffers allocated by the CAO Rust backend.
///
/// # Safety
/// `result` must point to a result previously initialized by one of the internal process helpers
/// functions and not already freed.
pub(crate) unsafe fn free_result(result: *mut ProcessResult) {
    if result.is_null() {
        return;
    }
    let result = unsafe { &mut *result };
    for buffer in [result.status, result.data, result.steps, result.error] {
        if !buffer.data.is_null() {
            let slice = ptr::slice_from_raw_parts_mut(buffer.data, buffer.len);
            drop(unsafe { Box::from_raw(slice) });
        }
    }
    *result = ProcessResult::default();
}

#[cfg(test)]
mod tests {
    use std::{fs, sync::atomic::Ordering};

    use nifly::{
        NifFile,
        file::{NifVersion, SaveOptions},
    };
    use serde_json::json;

    use super::{
        NativePath, Path, PathBuf, ProcessResult, RuntimeMeshSettings, RuntimeTextureSettings,
        Slice, UiCallbacks, WORKING_DIR_COUNTER, c_void, cao_core_finalize_bsa_write,
        cao_core_guess_file_type, cao_core_process_animation, cao_core_run_manager, free_result,
        process_mesh_data, process_texture_data,
    };

    #[test]
    fn classifies_supported_file_extensions_case_insensitively() {
        for (path, expected) in [
            (b"meshes/armor.NIF".as_slice(), 1),
            (b"textures/diffuse.DDS".as_slice(), 2),
            (b"textures/legacy.TGA".as_slice(), 2),
            (b"meshes/walk.HkX".as_slice(), 3),
            (b"meshes/readme.txt".as_slice(), 0),
            (b".nif".as_slice(), 0),
        ] {
            assert_eq!(
                unsafe {
                    cao_core_guess_file_type(Slice {
                        data: path.as_ptr(),
                        len: path.len(),
                    })
                },
                expected
            );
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
    fn mesh_backend_preserves_dry_run_mode() {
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
        let directory = std::env::temp_dir().join(format!(
            "cao-hkx-dry-run-{}-{}",
            std::process::id(),
            WORKING_DIR_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&directory).expect("create temporary data directory");
        let executable = if cfg!(unix) {
            "hkx32to64"
        } else {
            "hkx32to64.exe"
        };
        fs::write(directory.join(executable), b"not executed").expect("create converter marker");
        let directory_bytes = directory.to_string_lossy().as_bytes().to_vec();
        let path = b"meshes/animation.hkx";
        let mut result = ProcessResult::default();
        let initialized = unsafe {
            cao_core_process_animation(
                Slice {
                    data: path.as_ptr(),
                    len: path.len(),
                },
                Slice {
                    data: directory_bytes.as_ptr(),
                    len: directory_bytes.len(),
                },
                4,
                1,
                Slice {
                    data: std::ptr::null(),
                    len: 0,
                },
                &mut result,
            )
        };
        assert_eq!(initialized, 1);
        assert_eq!(buffer_text(result.status), b"dry_run");
        assert_eq!(
            buffer_text(result.steps),
            b"meshes/animation.hkx might be optimized"
        );
        unsafe { free_result(&mut result) };
        fs::remove_dir_all(directory).expect("remove temporary data directory");
    }

    #[test]
    fn bsa_finalizer_removes_case_insensitive_paths_and_creates_override_marker() {
        let directory = std::env::temp_dir().join(format!(
            "cao-bsa-finalize-{}-{}",
            std::process::id(),
            WORKING_DIR_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let packed_file = directory.join("Textures/sub/Tree.DDS");
        fs::create_dir_all(packed_file.parent().expect("file parent"))
            .expect("create packed file parents");
        fs::write(&packed_file, b"packed").expect("create packed file");
        fs::write(directory.join("keep.txt"), b"keep").expect("create retained file");

        let directory_bytes = directory.to_string_lossy().as_bytes().to_vec();
        let archive_path = directory.join("Textures.ba2");
        let archive_bytes = archive_path.to_string_lossy().as_bytes().to_vec();
        let packed_path = b"textures/SUB/tree.dds";
        let packed_paths = [Slice {
            data: packed_path.as_ptr(),
            len: packed_path.len(),
        }];
        let mut removed_count = 0;
        let mut result = ProcessResult::default();
        let initialized = unsafe {
            cao_core_finalize_bsa_write(
                Slice {
                    data: directory_bytes.as_ptr(),
                    len: directory_bytes.len(),
                },
                Slice {
                    data: archive_bytes.as_ptr(),
                    len: archive_bytes.len(),
                },
                packed_paths.as_ptr(),
                packed_paths.len(),
                1,
                1,
                &mut removed_count,
                &mut result,
            )
        };
        assert_eq!(initialized, 1);
        assert_eq!(buffer_text(result.status), b"done");
        assert_eq!(removed_count, 1);
        assert!(!packed_file.exists());
        assert!(!directory.join("Textures/sub").exists());
        assert!(!directory.join("Textures").exists());
        assert!(directory.join("keep.txt").exists());
        assert!(directory.join("Textures.override").exists());
        unsafe { free_result(&mut result) };
        fs::remove_dir_all(directory).expect("remove temporary test directory");
    }

    #[test]
    fn rust_manager_runs_from_one_gui_entrypoint() {
        let directory = std::env::temp_dir().join(format!(
            "cao-manager-test-{}-{}",
            std::process::id(),
            WORKING_DIR_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let mesh_path = directory.join("meshes/model.nif");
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

        let config = json!({
            "optimization_mode": 0,
            "bsa_operation": 0,
            "bsa_make_dummy_plugins": false,
            "bsa_remove_files": false,
            "bsa_allow_compression": false,
            "bsa_make_overrides": false,
            "dry_run": false,
            "target_game": 3,
            "per_file_settings": [{
                "pack": true,
                "pattern": "*",
                "pattern_type": 0,
                "tex_optimize": 0,
                "tex": {"game": 3, "compress": false, "mipmaps": true,
                        "resize_kind": 0, "width": 0, "height": 0, "ratio": 0,
                        "min_width": 0, "min_height": 0, "landscape_textures": []},
                "nif_optimize": 2,
                "nif": {"target_game": 3, "rename_referenced_textures": false,
                        "optimize": false, "headpart_meshes": []},
                "hkx_optimize": 0,
                "hkx_target": 3
            }]
        })
        .to_string();
        let mut context = GuiTestContext::default();
        let callbacks = UiCallbacks {
            context: (&mut context as *mut GuiTestContext).cast(),
            stop_requested: Some(gui_test_stop),
            files_counted: Some(gui_test_files_counted),
            file_processed: Some(gui_test_file_processed),
        };
        let initialized = with_native_path(&directory, |input_path| unsafe {
            cao_core_run_manager(
                input_path,
                Slice {
                    data: config.as_bytes().as_ptr(),
                    len: config.len(),
                },
                &callbacks,
            )
        });
        assert_eq!(initialized, 1);
        assert_eq!(context.files_counted, vec![1]);
        assert_eq!(context.files_processed, 1);
        assert_eq!(
            NifFile::open(&mesh_path, None)
                .expect("read output mesh")
                .version(),
            NifVersion::SKYRIM
        );
        fs::remove_dir_all(directory).expect("remove temporary manager directory");
    }

    #[test]
    fn rust_manager_extracts_ba2_archives_internally() {
        let directory = new_manager_test_dir("extract");
        let archive_path = directory.join("main.ba2");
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

        let config = manager_config(2, 5, false, false, false);
        let mut events = GuiTestContext::default();
        assert_eq!(run_manager_for_test(&directory, &config, &mut events), 1);
        assert_eq!(
            fs::read(directory.join("meshes/extracted.txt")).unwrap(),
            b"from archive"
        );
        assert!(!archive_path.exists());
        assert_eq!(events.files_counted, vec![1, 1]);
        assert_eq!(events.files_processed, 2);
        fs::remove_dir_all(directory).expect("remove manager test directory");
    }

    #[test]
    fn rust_manager_packs_and_removes_selected_loose_files() {
        let directory = new_manager_test_dir("pack");
        let mesh_path = directory.join("meshes/model.nif");
        fs::create_dir_all(mesh_path.parent().unwrap()).expect("create mesh directory");
        fs::write(&mesh_path, b"mesh bytes").expect("write mesh");

        let config = manager_config(1, 4, true, true, true);
        let mut events = GuiTestContext::default();
        assert_eq!(run_manager_for_test(&directory, &config, &mut events), 1);
        assert_eq!(events.files_counted, vec![1]);
        assert_eq!(events.files_processed, 1);
        assert!(!mesh_path.exists());
        assert!(!directory.join("meshes").exists());
        assert!(
            directory
                .join(format!(
                    "{}.bsa",
                    directory.file_name().unwrap().to_string_lossy()
                ))
                .exists()
        );
        assert!(
            directory
                .join(format!(
                    "{}.override",
                    directory.file_name().unwrap().to_string_lossy()
                ))
                .exists()
        );
        let dummy_plugin = directory.join(format!(
            "{}.esp",
            directory.file_name().unwrap().to_string_lossy()
        ));
        assert_eq!(
            fs::read(dummy_plugin).expect("Bethutil policy creates a dummy plugin"),
            bethutil::bsa::Settings::for_game(bethutil::Game::Sse)
                .dummy_plugin
                .unwrap()
        );
        fs::remove_dir_all(directory).expect("remove manager test directory");
    }

    fn new_manager_test_dir(kind: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!(
            "cao-manager-{kind}-{}-{}",
            std::process::id(),
            WORKING_DIR_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&directory).expect("create manager test directory");
        directory
    }

    fn manager_config(
        bsa_operation: u8,
        target_game: u8,
        remove_files: bool,
        make_overrides: bool,
        make_dummy_plugins: bool,
    ) -> String {
        json!({
            "optimization_mode": 0,
            "bsa_operation": bsa_operation,
            "bsa_make_dummy_plugins": make_dummy_plugins,
            "bsa_remove_files": remove_files,
            "bsa_allow_compression": false,
            "bsa_make_overrides": make_overrides,
            "dry_run": false,
            "target_game": target_game,
            "per_file_settings": [{
                "pack": true,
                "pattern": "*",
                "pattern_type": 0,
                "tex_optimize": 0,
                "tex": {"game": target_game, "compress": false, "mipmaps": true,
                        "resize_kind": 0, "width": 0, "height": 0, "ratio": 0,
                        "min_width": 0, "min_height": 0, "landscape_textures": []},
                "nif_optimize": 0,
                "nif": {"target_game": target_game, "rename_referenced_textures": false,
                        "optimize": false, "headpart_meshes": []},
                "hkx_optimize": 0,
                "hkx_target": target_game
            }]
        })
        .to_string()
    }

    fn run_manager_for_test(directory: &Path, config: &str, events: &mut GuiTestContext) -> u8 {
        let callbacks = UiCallbacks {
            context: (events as *mut GuiTestContext).cast(),
            stop_requested: Some(gui_test_stop),
            files_counted: Some(gui_test_files_counted),
            file_processed: Some(gui_test_file_processed),
        };
        with_native_path(directory, |input_path| unsafe {
            cao_core_run_manager(
                input_path,
                Slice {
                    data: config.as_bytes().as_ptr(),
                    len: config.len(),
                },
                &callbacks,
            )
        })
    }

    #[derive(Default)]
    struct GuiTestContext {
        files_counted: Vec<usize>,
        files_processed: usize,
    }

    unsafe extern "C" fn gui_test_stop(_: *mut c_void) -> u8 {
        0
    }

    unsafe extern "C" fn gui_test_files_counted(context: *mut c_void, count: usize) {
        let context = unsafe { &mut *context.cast::<GuiTestContext>() };
        context.files_counted.push(count);
    }

    unsafe extern "C" fn gui_test_file_processed(
        context: *mut c_void,
        _: NativePath,
        count: usize,
    ) {
        let context = unsafe { &mut *context.cast::<GuiTestContext>() };
        context.files_processed += count;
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

    fn buffer_text(buffer: super::Buffer) -> Vec<u8> {
        if buffer.data.is_null() {
            return Vec::new();
        }
        unsafe { std::slice::from_raw_parts(buffer.data, buffer.len).to_vec() }
    }
}
