use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use bethutil::{
    Game,
    bsa::{
        Archive, ArchiveType, BsaSettings, PackSettings, Packer, Settings as ArchiveSettings,
        UnpackSettings, unpack,
    },
    esp,
    hkx::AnimExe,
    modmanager::{
        ArchiveTooLargeAction, ModFile, ModFolder, ModFolderCallbacks, ModFolderSettings,
        ModManager, find_manager,
    },
    nif::NifMesh,
};

struct TempRoot(PathBuf);

impl TempRoot {
    fn new(label: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = env::temp_dir().join(format!(
            "bethutil-e2e-{label}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).expect("create temporary E2E root");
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

fn fixture_root() -> PathBuf {
    env::var_os("BETHUTIL_TEST_DATA_DIR")
        .or_else(|| env::var_os("BETHUTIL_BSA_TEST_DATA_DIR"))
        .or_else(|| env::var_os("BETHUTIL_TEX_TEST_DATA_DIR"))
        .map_or_else(
            || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../build/tests"),
            PathBuf::from,
        )
}

fn snapshot(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn visit(root: &Path, directory: &Path, files: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in fs::read_dir(directory).expect("read fixture directory") {
            let path = entry.expect("read fixture entry").path();
            let file_type = fs::symlink_metadata(&path)
                .expect("read fixture metadata")
                .file_type();
            if file_type.is_dir() {
                visit(root, &path, files);
            } else if file_type.is_file() {
                files.insert(
                    path.strip_prefix(root)
                        .expect("fixture remains under root")
                        .to_path_buf(),
                    fs::read(path).expect("read fixture file"),
                );
            }
        }
    }

    let mut files = BTreeMap::new();
    if root.exists() {
        visit(root, root, &mut files);
    }
    files
}

fn copy_tree(source: &Path, destination: &Path) {
    fs::create_dir_all(destination).expect("create copied fixture directory");
    for entry in fs::read_dir(source).expect("read copied fixture source") {
        let path = entry.expect("read copied fixture entry").path();
        let target = destination.join(path.file_name().expect("fixture entry has a name"));
        if path.is_dir() {
            copy_tree(&path, &target);
        } else {
            fs::copy(path, target).expect("copy fixture file");
        }
    }
}

fn archive_payloads(archive: &Archive) -> BTreeMap<Vec<u8>, Vec<u8>> {
    archive
        .entries()
        .iter()
        .map(|entry| {
            (
                entry.path().to_vec(),
                entry.file().contents().expect("decode archive entry"),
            )
        })
        .collect()
}

fn pack_settings(input_dir: &Path, game: Game) -> PackSettings {
    let policy = BsaSettings::for_game(game);
    PackSettings {
        input_dir: input_dir.to_path_buf(),
        version: policy.version,
        max_size: policy.max_size,
        has_texture_archive: policy.has_texture_version,
        compress: true,
        standard_files: policy.standard_files,
        texture_files: policy.texture_files,
        incompressible_files: policy.incompressible_files,
        file_filter: None,
    }
}

fn mod_folder_settings(
    policy: &ArchiveSettings,
    ignore_existing_archives: bool,
) -> ModFolderSettings {
    ModFolderSettings {
        archive_version: policy.version,
        max_archive_size: policy.max_size,
        archive_extension: policy.extension.clone(),
        ignore_existing_archives,
    }
}

#[test]
fn esp_file_and_memory_readers_match_the_legacy_fixture_cases() {
    let root = fixture_root();
    let headparts_path = root.join("esp/headparts.esp");
    let headparts_bytes = fs::read(&headparts_path).expect("read headparts plugin fixture");
    let headparts = esp::list_headparts(&headparts_path).expect("read headparts from disk");
    assert_eq!(headparts, esp::list_headparts_bytes(&headparts_bytes));
    assert_eq!(headparts.len(), 52);
    for (index, expected) in [
        (0, "actors/character/character assets/eyesfemale.nif"),
        (
            10,
            "actors/character/character assets/hair/femaleredguardhair02.nif",
        ),
        (
            20,
            "actors/character/ranaline/character assets/childmaskrightside.nif",
        ),
        (30, "actors/character/ranaline/hair/children/female02.nif"),
        (40, "actors/character/ranaline/hair/children/male03.nif"),
        (50, "actors/character/ranaline/hair/hairginko04.nif"),
    ] {
        assert_eq!(headparts[index], expected);
    }

    let landscape_path = root.join("esp/landscape.esp");
    let landscape_bytes = fs::read(&landscape_path).expect("read landscape plugin fixture");
    let landscape =
        esp::list_landscape_textures(&landscape_path).expect("read landscape textures from disk");
    assert_eq!(
        landscape,
        esp::list_landscape_textures_bytes(&landscape_bytes)
    );
    assert_eq!(
        landscape,
        [
            "dlc01/landscape/glowingforestdirt01.dds",
            "dlc01/landscape/soulcairnbones01.dds",
            "dlc01/landscape/soulcairndirt01.dds",
            "dlc01/landscape/winterforestleaves02.dds",
        ]
    );
}

#[test]
fn pack_and_unpack_fixture_archives_preserve_paths_and_payloads() {
    let root = fixture_root();
    let temporary = TempRoot::new("archives");
    let cases = [
        (Game::Fnv, "fnv"),
        (Game::Sse, "sse"),
        (Game::Fo4, "fo4"),
        (Game::Starfield, "starfield"),
    ];

    for (game, prefix) in cases {
        let policy = BsaSettings::for_game(game);
        let output_dir = temporary.path().join(prefix);
        fs::create_dir_all(&output_dir).expect("create archive output directory");

        for result in
            Packer::new(pack_settings(&root.join("pack/input"), game)).expect("scan pack fixture")
        {
            let archive = result.expect("pack selected fixture files");
            let suffix = if archive.archive_type() == ArchiveType::Textures {
                "Textures"
            } else {
                "Main"
            };
            archive
                .write_to_path(output_dir.join(format!("{prefix} - {suffix}{}", policy.extension)))
                .expect("write packed archive");
        }

        let expected_dir = root.join("pack/expected");
        let generated_names = snapshot(&output_dir)
            .into_keys()
            .map(|path| path.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        let expected_names = snapshot(&expected_dir)
            .into_keys()
            .map(|path| path.to_string_lossy().into_owned())
            .filter(|name| name.starts_with(&format!("{prefix} - ")))
            .collect::<Vec<_>>();
        assert_eq!(generated_names, expected_names, "{prefix} archive names");

        for name in expected_names {
            let generated = Archive::open(output_dir.join(&name))
                .unwrap_or_else(|error| panic!("open generated {name}: {error}"));
            let expected = Archive::open(expected_dir.join(&name))
                .unwrap_or_else(|error| panic!("open expected {name}: {error}"));
            assert_eq!(generated.version(), expected.version(), "{name}");
            assert_eq!(generated.archive_type(), expected.archive_type(), "{name}");
            assert_eq!(
                archive_payloads(&generated),
                archive_payloads(&expected),
                "{name}"
            );
        }
    }

    let extraction = temporary.path().join("extracted");
    let archive_dir = root.join("bsa_unpack/in");
    let mut archives = fs::read_dir(&archive_dir)
        .expect("read archive fixture directory")
        .map(|entry| entry.expect("read archive fixture entry").path())
        .collect::<Vec<_>>();
    archives.sort();
    for archive_path in archives {
        unpack(UnpackSettings {
            archive_path,
            extract_to_dir: Some(extraction.clone()),
            remove_archive: false,
            overwrite_existing: true,
        })
        .expect("extract BSA or BA2 fixture");
    }
    assert_eq!(
        snapshot(&extraction),
        snapshot(&root.join("bsa_unpack/expected"))
    );
}

#[test]
fn nif_disk_fixture_conversions_match_reference_outputs_and_memory_roundtrips() {
    let root = fixture_root();
    let input_dir = root.join("nif_convert/in");
    let expected_dir = root.join("nif_convert/expected");
    for entry in fs::read_dir(&input_dir).expect("read NIF conversion fixtures") {
        let input_path = entry.expect("read NIF fixture entry").path();
        if input_path
            .extension()
            .is_none_or(|extension| extension != "nif")
        {
            continue;
        }
        let input = fs::read(&input_path).expect("read NIF fixture bytes");
        let mut mesh = NifMesh::from_bytes(&input).expect("parse NIF fixture");
        mesh.convert(Game::Sse, false)
            .expect("convert NIF to Skyrim SE");
        let actual = mesh.to_bytes().expect("serialize converted NIF");
        let expected_path = expected_dir.join(input_path.file_name().unwrap());
        assert_eq!(
            actual,
            fs::read(expected_path).expect("read expected NIF output")
        );
    }

    let memory_input =
        fs::read(root.join("nif_memory_io/in/crashing.nif")).expect("read NIF memory-I/O fixture");
    let mut first = NifMesh::from_bytes(&memory_input).expect("load NIF from memory");
    let saved = first.to_bytes().expect("save NIF to memory");
    let mut second = NifMesh::from_bytes(&saved).expect("reload serialized NIF");
    assert_eq!(second.to_bytes().expect("serialize reloaded NIF"), saved);
}

#[test]
fn hkx_file_and_memory_converters_match_the_legacy_fixture() {
    let root = fixture_root();
    let converter = AnimExe::detect(root.join("exe")).expect("detect HKX converter fixture");
    let input_path = root.join("convert-hkx/LE_INPUT.hkx");
    let expected = fs::read(root.join("convert-hkx/LE_EXPECTED.hkx"))
        .expect("read expected converted HKX fixture");
    let input = fs::read(&input_path).expect("read HKX input fixture");
    assert_eq!(
        converter
            .convert_bytes(Game::Sse, &input)
            .expect("convert HKX in memory"),
        expected
    );

    let temporary = TempRoot::new("hkx");
    let output_path = temporary.path().join("converted.hkx");
    converter
        .convert_file(Game::Sse, &input_path, &output_path)
        .expect("convert HKX from disk");
    assert_eq!(
        fs::read(output_path).expect("read converted HKX file"),
        expected
    );
}

struct CollectFiles(Mutex<BTreeMap<PathBuf, Vec<u8>>>);

impl ModFolderCallbacks for CollectFiles {
    fn transform_file(&self, mut file: ModFile<'_>) -> Option<Vec<u8>> {
        let path = file.relative_path().to_path_buf();
        let contents = file
            .read_content()
            .expect("read loose or archived mod file");
        self.0
            .lock()
            .expect("lock collected mod files")
            .insert(path, contents);
        None
    }
}

struct ChangeLastByte;

impl ModFolderCallbacks for ChangeLastByte {
    fn transform_file(&self, mut file: ModFile<'_>) -> Option<Vec<u8>> {
        let mut contents = file.read_content().expect("read mod file to transform");
        if let Some(last) = contents.last_mut() {
            *last = b'0';
        }
        Some(contents)
    }

    fn archive_too_large(
        &self,
        _archive_path: &Path,
        _state: bethutil::modmanager::ArchiveTooLargeState,
    ) -> ArchiveTooLargeAction {
        ArchiveTooLargeAction::Process
    }
}

#[test]
fn mod_folder_scans_and_transforms_loose_and_archived_files() {
    let root = fixture_root();
    let policy = ArchiveSettings::for_game(Game::Fo4);
    let collector = CollectFiles(Mutex::new(BTreeMap::new()));
    let folder = ModFolder::new(
        root.join("modfolder/input"),
        mod_folder_settings(&policy, false),
    );
    folder
        .transform(&collector)
        .expect("scan mod folder contents");
    assert_eq!(
        *collector.0.lock().expect("lock collected mod files"),
        snapshot(&root.join("modfolder/expected"))
    );

    let input = root.join("modfolder_transform/input");
    let temporary = TempRoot::new("modfolder");
    let output = temporary.path().join("output");
    copy_tree(&input, &output);
    let policy = ArchiveSettings::for_game(Game::Sse);
    ModFolder::new(output.clone(), mod_folder_settings(&policy, false))
        .transform(&ChangeLastByte)
        .expect("transform loose and archived mod files");
    assert_eq!(
        snapshot(&output),
        snapshot(&root.join("modfolder_transform/expected"))
    );
}

#[test]
fn mod_manager_fixture_detection_preserves_marker_precedence() {
    let root = fixture_root().join("mod_manager");
    assert_eq!(
        find_manager(root.join("forced")).expect("detect forced manager"),
        ModManager::ManualForced
    );
    assert_eq!(
        find_manager(root.join("vortex")).expect("detect Vortex manager"),
        ModManager::Vortex
    );
    assert_eq!(
        find_manager(root.join("mo2")).expect("detect MO2 manager"),
        ModManager::Mo2
    );
    assert_eq!(
        find_manager(root.join("none")).expect("detect absent manager"),
        ModManager::None
    );
    let error = find_manager(root.join("does-not-exist")).unwrap_err();
    assert_eq!(
        error
            .downcast_ref::<std::io::Error>()
            .expect("manager error preserves the underlying I/O error")
            .kind(),
        std::io::ErrorKind::NotFound
    );
}
