use std::{
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

use bethutil::{
    Format, Texture, TextureInfo,
    bsa::{Archive, ArchiveType, ArchiveVersion},
};
use cao_core::run_cli_with_arguments;
use serde_json::{Value, json};

struct TempRoot(PathBuf);

impl TempRoot {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = env::temp_dir().join(format!(
            "cao-e2e-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).expect("create E2E root");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct EnvGuard {
    previous: Vec<(&'static str, Option<OsString>)>,
}

impl EnvGuard {
    fn set_home_and_xdg(root: &Path) -> Self {
        let values = [
            ("HOME", root.join("home")),
            ("XDG_CONFIG_HOME", root.join("config")),
            ("XDG_STATE_HOME", root.join("state")),
        ];
        for (_, value) in &values {
            fs::create_dir_all(&value).expect("create isolated user directory");
        }

        let previous = values
            .into_iter()
            .map(|(key, value)| {
                let old = env::var_os(key);
                // This integration executable contains one test, so no other test thread
                // observes the process-scoped environment change.
                unsafe { env::set_var(key, value) };
                (key, old)
            })
            .collect();
        Self { previous }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (key, value) in self.previous.drain(..) {
            match value {
                Some(value) => unsafe { env::set_var(key, value) },
                None => unsafe { env::remove_var(key) },
            }
        }
    }
}

struct EngineWorkspace {
    root: TempRoot,
    json_profile: PathBuf,
    named_input: PathBuf,
    json_input: PathBuf,
    bsa_input: PathBuf,
    mod_paths: [PathBuf; 2],
}

fn profile_json(input_path: &Path, optimize_texture: bool) -> Value {
    json!({
        "bsa_operation": null,
        "bsa_make_dummy_plugins": true,
        "bsa_allow_compression": true,
        "bsa_make_overrides": false,
        "dry_run": false,
        "gpu_index": 0,
        "optimization_mode": "SingleMod",
        "target_game": "sse",
        "input_path": input_path.to_string_lossy(),
        "mods_blacklist": [],
        "base_per_file_settings_": {
            "pack": true,
            "tex_optimize": if optimize_texture { 2 } else { 0 },
            "tex": {
                "game": "sse",
                "compress": false,
                "resize": if optimize_texture {
                    json!({"index": 2, "value": {"w": 8, "h": 8}})
                } else {
                    json!({"index": 0, "value": null})
                },
                "mipmaps": true,
                "landscape_textures": [],
            },
            "nif_optimize": 0,
            "nif": {
                "target_game": "sse",
                "rename_referenced_textures": true,
                "optimize": false,
            },
            "hkx_optimize": 0,
            "hkx_target": "sse",
            "pattern": {"pattern": "*", "type": 0},
        },
        "per_file_settings_": [],
    })
}

fn write_texture_fixture(path: &Path) {
    let mut texture = Texture::create(TextureInfo::new(16, 16, Format::R8G8B8A8_UNORM))
        .expect("create deterministic source texture");
    for y in 0..16_usize {
        for x in 0..16_usize {
            let pixel = (y * 16 + x) * 4;
            texture.data[pixel] = (x * 13) as u8;
            texture.data[pixel + 1] = (y * 13) as u8;
            texture.data[pixel + 2] = ((x + y) * 7) as u8;
            texture.data[pixel + 3] = 255;
        }
    }
    texture.save(path).expect("write source DDS fixture");
}

fn make_workspace(root: TempRoot, source_texture: &Path) -> EngineWorkspace {
    let json_input = root.path().join("json-input");
    let named_input = root.path().join("named-input");
    let bsa_input = root.path().join("bsa-roundtrip");
    let mod_paths = [root.path().join("mod-a"), root.path().join("mod-b")];
    for directory in [
        &json_input,
        &named_input,
        &bsa_input,
        &mod_paths[0],
        &mod_paths[1],
    ] {
        fs::create_dir_all(directory).expect("create mod fixture directory");
    }
    for input in [&json_input, &named_input] {
        let texture_path = input.join("textures/e2e.dds");
        fs::create_dir_all(texture_path.parent().unwrap()).expect("create texture fixture folder");
        fs::copy(source_texture, texture_path).expect("copy texture fixture");
    }
    fs::write(mod_paths[0].join("one.txt"), b"first mod").expect("write first mod marker");
    fs::write(mod_paths[1].join("two.txt"), b"second mod").expect("write second mod marker");
    fs::create_dir_all(bsa_input.join("meshes")).expect("create BSA mesh fixture folder");
    fs::write(bsa_input.join("meshes/model.nif"), b"fixture mesh payload")
        .expect("write BSA mesh fixture");

    let json_profile = root.path().join("profile.json");
    fs::write(
        &json_profile,
        serde_json::to_vec(&profile_json(&json_input, true)).unwrap(),
    )
    .expect("write JSON profile fixture");

    let saved_profile = profile_json(&named_input, true);
    let settings = json!({
        "gui": {
            "gui_theme": "Dark",
            "remember_gui_mode": false,
            "gui_mode": "QuickOptimize",
            "first_run": true,
            "selected_pattern": "*",
        },
        "profiles_": [["SSE", saved_profile]],
        "current_profile_index_": 0,
    });
    let config_dir = root.path().join("config/cathedral_assets_optimizer");
    fs::create_dir_all(&config_dir).expect("create isolated config directory");
    fs::write(
        config_dir.join("settings.json"),
        serde_json::to_vec(&settings).unwrap(),
    )
    .expect("write settings fixture");
    // PlatformFolders' Linux implementation may fall back to HOME/.config.
    let fallback_config = root.path().join("home/.config/cathedral_assets_optimizer");
    fs::create_dir_all(&fallback_config).expect("create PlatformFolders fallback config directory");
    fs::write(
        fallback_config.join("settings.json"),
        serde_json::to_vec(&settings).unwrap(),
    )
    .expect("write fallback settings fixture");

    EngineWorkspace {
        root,
        json_profile,
        named_input,
        json_input,
        bsa_input,
        mod_paths,
    }
}

struct RunResult {
    status: i32,
    transcript: String,
}

fn run_rust(arguments: &[String], root: &Path) -> RunResult {
    let log_path = root
        .join("state/cathedral_assets_optimizer")
        .join("cao.log");
    let start = fs::metadata(&log_path).map_or(0, |metadata| metadata.len() as usize);
    let result = run_cli_with_arguments(arguments);
    let mut transcript = fs::read(&log_path).ok().map_or_else(String::new, |bytes| {
        String::from_utf8_lossy(&bytes[start.min(bytes.len())..]).into_owned()
    });
    let status = match result {
        Ok(()) => 0,
        Err(error) => {
            transcript.push_str(&error);
            transcript.push('\n');
            1
        }
    };
    RunResult { status, transcript }
}

fn run_cpp(binary: &Path, arguments: &[String], root: &Path) -> RunResult {
    let output: Output = Command::new(binary)
        .args(arguments.iter().skip(1))
        .env("HOME", root.join("home"))
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_STATE_HOME", root.join("state"))
        .output()
        .expect("run legacy C++ CAO CLI");
    RunResult {
        status: output.status.code().unwrap_or(-1),
        transcript: format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ),
    }
}

fn assert_processed_texture(input_dir: &Path, transcript: &str) -> (u32, u32, u32) {
    let output_path = input_dir.join("textures/e2e.dds");
    let output = Texture::load(&output_path).expect("manager output remains a valid DDS");
    assert_eq!((output.width, output.height), (8, 8));
    assert!(output.mip_levels >= 1);
    assert!(transcript.contains("Processing mod:"));
    (output.width, output.height, output.mip_levels)
}

fn bsa_profile(root: &Path, input_dir: &Path, operation: &str) -> PathBuf {
    let mut profile = profile_json(input_dir, false);
    profile["bsa_operation"] = json!(operation);
    let path = root.join(format!("bsa-{operation}-profile.json"));
    fs::write(&path, serde_json::to_vec(&profile).unwrap()).expect("write BSA operation profile");
    path
}

fn run_bsa_roundtrip(workspace: &EngineWorkspace, run: impl Fn(&[String]) -> RunResult) {
    let create_profile = bsa_profile(workspace.root.path(), &workspace.bsa_input, "create");
    let create_args = [
        "cao".into(),
        "--cli".into(),
        "--json".into(),
        create_profile.to_string_lossy().into_owned(),
    ];
    let create = run(&create_args);
    assert_eq!(create.status, 0, "{}", create.transcript);

    let loose_file = workspace.bsa_input.join("meshes/model.nif");
    let archive_path = workspace.bsa_input.join("bsa-roundtrip.bsa");
    assert!(
        !loose_file.exists(),
        "BSA creation should remove packed loose files"
    );
    let archive = Archive::open(&archive_path).expect("CAO should create a readable BSA");
    assert_eq!(archive.version(), ArchiveVersion::Sse);
    assert_eq!(archive.archive_type(), ArchiveType::Standard);
    assert_eq!(
        archive.files().collect::<Vec<_>>(),
        [b"meshes/model.nif".as_slice()]
    );
    assert_eq!(
        archive.entries()[0]
            .file()
            .contents()
            .expect("read packed mesh"),
        b"fixture mesh payload"
    );
    assert!(workspace.bsa_input.join("bsa-roundtrip.esp").is_file());

    let extract_profile = bsa_profile(workspace.root.path(), &workspace.bsa_input, "extract");
    let extract_args = [
        "cao".into(),
        "--cli".into(),
        "--json".into(),
        extract_profile.to_string_lossy().into_owned(),
    ];
    let extract = run(&extract_args);
    assert_eq!(extract.status, 0, "{}", extract.transcript);
    assert!(
        !archive_path.exists(),
        "BSA extraction should remove its archive"
    );
    assert_eq!(
        fs::read(loose_file).expect("BSA extraction should restore the loose mesh"),
        b"fixture mesh payload"
    );
}

#[test]
fn cli_end_to_end_profiles_texture_runs_and_multi_mod_paths() {
    let root = TempRoot::new();
    let source_texture = root.path().join("source.dds");
    write_texture_fixture(&source_texture);

    let rust_workspace = make_workspace(TempRoot(root.path().join("rust")), &source_texture);
    let _rust_env = EnvGuard::set_home_and_xdg(rust_workspace.root.path());

    let json_profile = rust_workspace.json_profile.to_string_lossy().into_owned();
    let json_run = run_rust(
        &[
            "cao".into(),
            "--cli".into(),
            "--json".into(),
            json_profile.clone(),
        ],
        rust_workspace.root.path(),
    );
    assert_eq!(json_run.status, 0, "{}", json_run.transcript);
    let json_output = assert_processed_texture(&rust_workspace.json_input, &json_run.transcript);

    let named_run = run_rust(
        &["cao".into(), "--cli".into(), "SSE".into()],
        rust_workspace.root.path(),
    );
    assert_eq!(named_run.status, 0, "{}", named_run.transcript);
    let named_output = assert_processed_texture(&rust_workspace.named_input, &named_run.transcript);
    assert_eq!(named_output, json_output);

    let multi_run = run_rust(
        &[
            "cao".into(),
            "--cli".into(),
            "--json".into(),
            json_profile.clone(),
            rust_workspace.mod_paths[0].to_string_lossy().into_owned(),
            rust_workspace.mod_paths[1].to_string_lossy().into_owned(),
        ],
        rust_workspace.root.path(),
    );
    assert_eq!(multi_run.status, 0, "{}", multi_run.transcript);
    assert_eq!(multi_run.transcript.matches("Processing mod:").count(), 2);

    run_bsa_roundtrip(&rust_workspace, |arguments| {
        run_rust(arguments, rust_workspace.root.path())
    });

    let missing_profile = run_rust(&["cao".into(), "--cli".into()], rust_workspace.root.path());
    assert_eq!(missing_profile.status, 1);
    assert!(
        missing_profile
            .transcript
            .contains("Profile name is required when using --cli")
    );

    if let Some(cpp_binary) = env::var_os("CAO_CPP_BASELINE_BIN") {
        // Transitional differential leg: unset CAO_CPP_BASELINE_BIN after the C++ backend is retired;
        // the Rust scenarios above remain as the permanent E2E suite.
        let cpp_workspace = make_workspace(TempRoot(root.path().join("cpp")), &source_texture);
        let cpp_profile = cpp_workspace.json_profile.to_string_lossy().into_owned();

        let cpp_json = run_cpp(
            Path::new(&cpp_binary),
            &[
                "cao".into(),
                "--cli".into(),
                "--json".into(),
                cpp_profile.clone(),
            ],
            cpp_workspace.root.path(),
        );
        assert_eq!(cpp_json.status, 0, "{}", cpp_json.transcript);
        let cpp_json_output =
            assert_processed_texture(&cpp_workspace.json_input, &cpp_json.transcript);
        assert_eq!(cpp_json_output, json_output);

        let cpp_named = run_cpp(
            Path::new(&cpp_binary),
            &["cao".into(), "--cli".into(), "SSE".into()],
            cpp_workspace.root.path(),
        );
        assert_eq!(cpp_named.status, 0, "{}", cpp_named.transcript);
        let cpp_named_output =
            assert_processed_texture(&cpp_workspace.named_input, &cpp_named.transcript);
        assert_eq!(cpp_named_output, named_output);

        let cpp_multi = run_cpp(
            Path::new(&cpp_binary),
            &[
                "cao".into(),
                "--cli".into(),
                "--json".into(),
                cpp_profile,
                cpp_workspace.mod_paths[0].to_string_lossy().into_owned(),
                cpp_workspace.mod_paths[1].to_string_lossy().into_owned(),
            ],
            cpp_workspace.root.path(),
        );
        assert_eq!(cpp_multi.status, 0, "{}", cpp_multi.transcript);
        assert_eq!(cpp_multi.transcript.matches("Processing mod:").count(), 2);

        run_bsa_roundtrip(&cpp_workspace, |arguments| {
            run_cpp(Path::new(&cpp_binary), arguments, cpp_workspace.root.path())
        });

        let cpp_missing = run_cpp(
            Path::new(&cpp_binary),
            &["cao".into(), "--cli".into()],
            cpp_workspace.root.path(),
        );
        assert_eq!(cpp_missing.status, missing_profile.status);
        assert!(
            cpp_missing
                .transcript
                .contains("Profile name is required when using --cli")
        );
    }
}
