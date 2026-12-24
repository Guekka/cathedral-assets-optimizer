use super::*;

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
    fs::write(directory.path().join(executable), b"not executed").expect("create converter marker");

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

    let removed = remove_packed_files(directory.path(), &[PathBuf::from("textures/SUB/tree.dds")])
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
    fs::create_dir_all(mesh_path.parent().expect("mesh parent")).expect("create mesh directory");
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
