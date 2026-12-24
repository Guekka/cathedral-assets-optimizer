use super::*;

#[test]
fn asset_classification_and_disabled_work_use_typed_results() {
    for (path, expected) in [
        (b"meshes/armor.NIF".as_slice(), Some(AssetKind::Mesh)),
        (b"textures/diffuse.DDS".as_slice(), Some(AssetKind::Texture)),
        (b"meshes/walk.HkX".as_slice(), Some(AssetKind::Animation)),
        (b".nif".as_slice(), None),
    ] {
        assert_eq!(guess_file_type(path), expected);
    }

    let settings = RuntimeTextureSettings {
        game: bethutil::Game::Sse,
        compress: false,
        mipmaps: false,
        resize: bethutil::texture::optimize::ResizeSpec::None,
        landscape_textures: Vec::new(),
    };
    assert!(matches!(
        process_texture_data(
            Path::new("invalid.dds"),
            &[],
            &settings,
            OptimizationLevel::Disabled
        ),
        Ok(manager::AssetResult::NoWork)
    ));
}

#[test]
fn texture_and_mesh_processors_return_typed_plans_and_outputs() {
    let texture = bethutil::Texture::create(bethutil::TextureInfo::new(
        8,
        8,
        bethutil::Format::R8G8B8A8_UNORM,
    ))
    .unwrap();
    let input = texture.to_bytes().unwrap();
    let texture_settings = RuntimeTextureSettings {
        game: bethutil::Game::Sse,
        compress: true,
        mipmaps: true,
        resize: bethutil::texture::optimize::ResizeSpec::None,
        landscape_textures: Vec::new(),
    };
    let result = process_texture_data(
        Path::new("textures/test.dds"),
        &input,
        &texture_settings,
        OptimizationLevel::Optimize,
    )
    .unwrap();
    let manager::AssetResult::Processed {
        description,
        output,
    } = result
    else {
        panic!("texture should be processed")
    };
    assert!(description.contains("generate mipmaps"));
    assert_eq!(
        bethutil::Texture::from_bytes(&output).unwrap().mip_levels,
        4
    );

    let mut nif = NifFile::create(NifVersion::SKYRIM_SE);
    let bytes = nif
        .to_bytes(Some(SaveOptions {
            optimize: false,
            sort_blocks: true,
        }))
        .unwrap();
    let mesh_settings = RuntimeMeshSettings {
        target_game: bethutil::Game::Sle,
        rename_referenced_textures: false,
        optimize: false,
        headpart_meshes: Vec::new(),
    };
    let result = process_mesh_data(
        b"C:\\mods\\Meshes\\Actors\\Character\\Character Assets\\Hair\\Female\\Hair01.NIF",
        &bytes,
        &mesh_settings,
        OptimizationLevel::Preview,
    )
    .unwrap();
    let manager::AssetResult::Planned { description, .. } = result else {
        panic!("mesh preview should be planned")
    };
    assert!(description.contains("processing as headpart"));
}

#[test]
fn manager_packs_selected_files_and_creates_sidecar_plugins() {
    let directory = TempDirectory::new("pack");
    let mesh_path = directory.path().join("meshes/model.nif");
    fs::create_dir_all(mesh_path.parent().unwrap()).unwrap();
    fs::write(&mesh_path, b"mesh bytes").unwrap();

    manager::run(
        directory.path().to_path_buf(),
        runtime_profile(
            ArchiveJobOperation::Create,
            bethutil::Game::Sse,
            true,
            true,
            true,
        ),
    )
    .unwrap();

    assert!(!mesh_path.exists());
    let name = directory.path().file_name().unwrap().to_string_lossy();
    assert!(directory.path().join(format!("{name}.bsa")).is_file());
    assert!(directory.path().join(format!("{name}.override")).is_file());
    assert!(directory.path().join(format!("{name}.esp")).is_file());
}

#[test]
fn manager_extracts_ba2_and_preserves_existing_loose_files() {
    let directory = TempDirectory::new("extract");
    let archive_path = directory.path().join("main.ba2");
    let version = bethutil::bsa::ArchiveVersion::Fo4;
    let kind = bethutil::bsa::ArchiveType::Standard;
    let mut archive = bethutil::bsa::Archive::new(version, kind);
    archive
        .insert(
            b"meshes/extracted.txt",
            bethutil::bsa::ArchiveFile::from_contents(version, kind, b"from archive").unwrap(),
        )
        .unwrap();
    archive.write_to_path(&archive_path).unwrap();

    manager::run(
        directory.path().to_path_buf(),
        runtime_profile(
            ArchiveJobOperation::Extract,
            bethutil::Game::Fo4,
            false,
            false,
            false,
        ),
    )
    .unwrap();
    assert_eq!(
        fs::read(directory.path().join("meshes/extracted.txt")).unwrap(),
        b"from archive"
    );
    assert!(!archive_path.exists());
}

#[test]
fn animation_preview_only_detects_converter() {
    let directory = TempDirectory::new("hkx-preview");
    let executable = if cfg!(unix) {
        "hkx32to64"
    } else {
        "hkx32to64.exe"
    };
    fs::write(directory.path().join(executable), b"not executed").unwrap();
    assert!(matches!(
        process_animation_data(
            Path::new("meshes/animation.hkx"),
            directory.path(),
            bethutil::Game::Sse,
            OptimizationLevel::Preview,
            &[],
        ),
        Ok(manager::AssetResult::Planned {
            kind: AssetKind::Animation,
            ..
        })
    ));
}
