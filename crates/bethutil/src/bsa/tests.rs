use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

use super::*;

fn test_data_root() -> PathBuf {
    env::var_os("BETHUTIL_BSA_TEST_DATA_DIR").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../build/tests"),
        PathBuf::from,
    )
}

fn temporary_path(extension: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    env::temp_dir().join(format!(
        "bethutil-bsa-{}-{}.{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed),
        extension
    ))
}

fn round_trip(
    version: ArchiveVersion,
    archive_type: ArchiveType,
    name: &[u8],
    input: &[u8],
    compress: bool,
) {
    let mut file = ArchiveFile::from_contents(version, archive_type, input)
        .expect("source data should be accepted")
        .with_tes4_type_bits(1);
    if compress {
        assert!(file.compress().expect("compression should succeed"));
    }

    let mut archive = Archive::new(version, archive_type);
    archive
        .insert(name, file)
        .expect("file should be added to the archive");
    let path = temporary_path("bsa");
    archive
        .write_to_path(&path)
        .expect("archive write should succeed");

    let parsed = Archive::open(&path).expect("written archive should read");
    assert_eq!(parsed.version(), version_to_readback(version));
    if matches!(version, ArchiveVersion::Fo4 | ArchiveVersion::Starfield) {
        assert_eq!(parsed.archive_type(), archive_type);
    }
    assert_eq!(parsed.entries().len(), 1);
    let output = parsed.entries()[0]
        .file()
        .contents()
        .unwrap_or_else(|error| panic!("{version:?} {archive_type:?}: {error}"));
    assert_eq!(output, input);
    let extracted_path = temporary_path("extracted");
    parsed.entries()[0]
        .file()
        .write_path(&extracted_path)
        .expect("file should stream to disk");
    assert_eq!(
        fs::read(&extracted_path).expect("extracted file should be readable"),
        input
    );
    fs::remove_file(extracted_path).expect("temporary file cleanup should succeed");
    fs::remove_file(path).expect("temporary archive cleanup should succeed");
}

fn version_to_readback(version: ArchiveVersion) -> ArchiveVersion {
    match version {
        // The on-disk TES4 v104 header is shared by FO3, FNV, and Skyrim LE.
        ArchiveVersion::Tes5 => ArchiveVersion::Fo3,
        other => other,
    }
}

#[test]
fn opens_existing_bsa_and_ba2_fixtures_and_extracts_payloads() {
    let fixture_dir = test_data_root().join("bsa_unpack/in");
    let cases = [
        ("sse.bsa", ArchiveVersion::Sse, ArchiveType::Standard),
        ("sse-tex.bsa", ArchiveVersion::Sse, ArchiveType::Standard),
        ("fo4.bsa", ArchiveVersion::Fo4, ArchiveType::Standard),
        ("fo4-tex.bsa", ArchiveVersion::Fo4, ArchiveType::Textures),
    ];

    for (name, version, archive_type) in cases {
        let archive = Archive::open(fixture_dir.join(name))
            .unwrap_or_else(|_| panic!("failed to read fixture {name}"));
        assert_eq!(archive.version(), version, "{name}");
        assert_eq!(archive.archive_type(), archive_type, "{name}");
        assert!(!archive.entries().is_empty(), "{name}");
        let extracted = archive
            .entries()
            .iter()
            .find_map(|entry| entry.file().contents().ok())
            .expect("a fixture entry should extract");
        assert!(!extracted.is_empty(), "{name}");
    }

    let expected = test_data_root().join("pack/expected");
    for (name, version, archive_type) in [
        ("fnv - Main.bsa", ArchiveVersion::Fo3, ArchiveType::Standard),
        ("sse - Main.bsa", ArchiveVersion::Sse, ArchiveType::Standard),
        ("fo4 - Main.ba2", ArchiveVersion::Fo4, ArchiveType::Standard),
        (
            "starfield - Main.ba2",
            ArchiveVersion::Starfield,
            ArchiveType::Standard,
        ),
        (
            "starfield - Textures.ba2",
            ArchiveVersion::Starfield,
            ArchiveType::Textures,
        ),
    ] {
        let archive = Archive::open(expected.join(name))
            .unwrap_or_else(|_| panic!("failed to read packed fixture {name}"));
        assert_eq!(archive.version(), version, "{name}");
        assert_eq!(archive.archive_type(), archive_type, "{name}");
        assert!(!archive.entries().is_empty(), "{name}");
        let extracted = archive.entries()[0]
            .file()
            .contents()
            .unwrap_or_else(|error| panic!("failed to extract packed fixture {name}: {error}"));
        assert!(!extracted.is_empty(), "{name}");
    }
}

#[test]
fn round_trips_tes3_tes4_and_ba2_variants() {
    round_trip(
        ArchiveVersion::Tes3,
        ArchiveType::Standard,
        b"textures/test.dds",
        b"TES3 payload",
        false,
    );
    round_trip(
        ArchiveVersion::Tes4,
        ArchiveType::Standard,
        b"meshes/model.nif",
        b"TES4 v103 payload",
        true,
    );
    round_trip(
        ArchiveVersion::Fo3,
        ArchiveType::Standard,
        b"meshes/model.nif",
        b"TES4 v104 payload",
        true,
    );
    round_trip(
        ArchiveVersion::Tes5,
        ArchiveType::Standard,
        b"meshes/model.nif",
        b"TES5 v104 payload",
        true,
    );
    round_trip(
        ArchiveVersion::Sse,
        ArchiveType::Standard,
        b"meshes/model.nif",
        b"SSE v105 payload",
        true,
    );
    round_trip(
        ArchiveVersion::Fo4,
        ArchiveType::Standard,
        b"meshes/model.nif",
        b"FO4 BA2 GNRL payload",
        true,
    );
    round_trip(
        ArchiveVersion::Starfield,
        ArchiveType::Standard,
        b"meshes/model.nif",
        b"Starfield BA2 GNRL payload",
        true,
    );

    let dds_path = test_data_root().join("bsa_unpack/expected/textures/fo4/diffuse.dds");
    let dds = fs::read(&dds_path).expect("DX10 round-trip fixture should exist");
    round_trip(
        ArchiveVersion::Fo4,
        ArchiveType::Textures,
        b"textures/diffuse.dds",
        &dds,
        true,
    );
    round_trip(
        ArchiveVersion::Starfield,
        ArchiveType::Textures,
        b"textures/diffuse.dds",
        &dds,
        true,
    );
}

#[test]
fn archive_transform_and_version_conversion_use_the_rust_api() {
    let mut archive = Archive::new(ArchiveVersion::Tes3, ArchiveType::Standard);
    let file = ArchiveFile::from_contents(ArchiveVersion::Tes3, ArchiveType::Standard, b"before")
        .expect("initial contents should be accepted");
    archive
        .insert(b"meshes/model.nif", file)
        .expect("file should be inserted");

    let summary = archive
        .transform_files(ArchiveVersion::Tes4, |entry| {
            let mut contents = entry.file().contents()?;
            contents[0] = b'B';
            entry.file_mut().replace_contents(&contents)?;
            Ok::<_, ArchiveError>(true)
        })
        .expect("entry and archive version should transform");

    assert!(summary.files_changed);
    assert_eq!(summary.version, ArchiveVersion::Tes4);
    assert_eq!(archive.version(), ArchiveVersion::Tes4);
    assert_eq!(archive.entries()[0].file().contents().unwrap(), b"Before");
}

#[test]
fn archive_insert_rejects_duplicate_paths_and_incompatible_files() {
    let mut archive = Archive::new(ArchiveVersion::Tes3, ArchiveType::Standard);
    let file = ArchiveFile::from_contents(ArchiveVersion::Tes3, ArchiveType::Standard, b"first")
        .expect("file contents should be accepted");
    archive
        .insert("meshes/model.nif", file)
        .expect("first file should be inserted");

    let duplicate =
        ArchiveFile::from_contents(ArchiveVersion::Tes3, ArchiveType::Standard, b"second")
            .expect("file contents should be accepted");
    assert!(matches!(
        archive.insert("meshes/model.nif", duplicate),
        Err(ArchiveError::DuplicatePath)
    ));

    let incompatible = ArchiveFile::new(ArchiveVersion::Fo4, ArchiveType::Standard);
    assert!(matches!(
        archive.insert("meshes/other.nif", incompatible),
        Err(ArchiveError::FormatMismatch)
    ));
}

#[test]
fn packer_and_preview_are_rust_iterators_over_selected_paths() {
    let input_dir = temporary_path("input");
    fs::create_dir_all(input_dir.join("meshes")).expect("mesh directory should be created");
    fs::create_dir_all(input_dir.join("textures")).expect("texture directory should be created");
    fs::write(input_dir.join("meshes/model.nif"), b"mesh").expect("mesh should be written");
    fs::write(input_dir.join("meshes/filtered.nif"), b"filtered")
        .expect("filtered mesh should be written");
    fs::write(input_dir.join("textures/icon.dds"), b"texture").expect("texture should be written");
    fs::write(input_dir.join("ignored.bin"), b"ignored").expect("ignored file should be written");

    let settings = PackSettings {
        input_dir: input_dir.clone(),
        version: ArchiveVersion::Sse,
        max_size: 1024 * 1024,
        has_texture_archive: true,
        compress: false,
        standard_files: vec![AllowedPath {
            extension: ".NIF".to_owned(),
            directories: vec!["Meshes".to_owned()],
            tes4_type_bits: 1,
        }],
        texture_files: vec![AllowedPath {
            extension: ".DDS".to_owned(),
            directories: vec!["Textures".to_owned()],
            tes4_type_bits: 2,
        }],
        incompressible_files: Vec::new(),
        file_filter: Some(Box::new(|path| {
            path.file_name().is_some_and(|name| name != "filtered.nif")
        })),
    };

    let preview = preview(&settings).expect("preview scan should succeed");
    assert_eq!(
        preview.standard_files,
        vec![PathBuf::from("meshes/model.nif")]
    );
    assert_eq!(
        preview.texture_files,
        vec![PathBuf::from("textures/icon.dds")]
    );

    let archives = Packer::new(settings)
        .expect("packer scan should succeed")
        .collect::<Result<Vec<_>, _>>()
        .expect("every selected file should pack");
    assert_eq!(archives.len(), 2);
    assert_eq!(archives[0].archive_type(), ArchiveType::Standard);
    assert_eq!(
        archives[0].files().collect::<Vec<_>>(),
        [b"meshes/model.nif".as_slice()]
    );
    assert_eq!(archives[1].archive_type(), ArchiveType::Textures);
    assert_eq!(
        archives[1].files().collect::<Vec<_>>(),
        [b"textures/icon.dds".as_slice()]
    );

    fs::remove_dir_all(input_dir).expect("temporary pack input should be removed");
}

#[test]
fn unpack_extracts_files_and_honors_overwrite_and_remove_options() {
    let root = temporary_path("unpack-root");
    let archive_path = root.join("sample.bsa");
    let output_dir = root.join("output");
    let output_file = output_dir.join("meshes/model.nif");
    fs::create_dir_all(&root).expect("temporary unpack root should be created");

    let mut archive = Archive::new(ArchiveVersion::Tes3, ArchiveType::Standard);
    archive
        .insert(
            "meshes/model.nif",
            ArchiveFile::from_contents(ArchiveVersion::Tes3, ArchiveType::Standard, b"mesh")
                .expect("file contents should be accepted"),
        )
        .expect("file should be inserted");
    archive
        .write_to_path(&archive_path)
        .expect("archive should be written");

    unpack(UnpackSettings {
        archive_path: archive_path.clone(),
        extract_to_dir: Some(output_dir.clone()),
        remove_archive: false,
        overwrite_existing: true,
    })
    .expect("archive should extract");
    assert_eq!(fs::read(&output_file).unwrap(), b"mesh");

    fs::write(&output_file, b"keep").expect("existing output should be updated");
    unpack(UnpackSettings {
        archive_path: archive_path.clone(),
        extract_to_dir: Some(output_dir.clone()),
        remove_archive: false,
        overwrite_existing: false,
    })
    .expect("existing output should be preserved");
    assert_eq!(fs::read(&output_file).unwrap(), b"keep");

    unpack(UnpackSettings {
        archive_path: archive_path.clone(),
        extract_to_dir: Some(output_dir),
        remove_archive: true,
        overwrite_existing: true,
    })
    .expect("archive should extract and remove its source");
    assert_eq!(fs::read(output_file).unwrap(), b"mesh");
    assert!(!archive_path.exists());
    fs::remove_dir_all(root).expect("temporary unpack root should be removed");
}

#[test]
fn unpack_preview_is_read_only_and_report_counts_existing_file_skips() {
    let root = temporary_path("unpack-preview-root");
    let archive_path = root.join("sample.bsa");
    let output_dir = root.join("output");
    let output_file = output_dir.join("meshes/model.nif");
    fs::create_dir_all(output_file.parent().unwrap()).expect("output folder should be created");
    fs::create_dir_all(&root).expect("temporary unpack root should be created");
    fs::write(&output_file, b"keep existing").expect("existing output should be written");

    let mut archive = Archive::new(ArchiveVersion::Tes3, ArchiveType::Standard);
    archive
        .insert(
            "meshes/model.nif",
            ArchiveFile::from_contents(ArchiveVersion::Tes3, ArchiveType::Standard, b"new mesh")
                .expect("file contents should be accepted"),
        )
        .expect("file should be inserted");
    archive
        .write_to_path(&archive_path)
        .expect("archive should be written");
    let original_archive = fs::read(&archive_path).expect("archive bytes should be readable");

    let settings = UnpackSettings {
        archive_path: archive_path.clone(),
        extract_to_dir: Some(output_dir),
        remove_archive: true,
        overwrite_existing: false,
    };
    let preview = preview_unpack(&settings).expect("unpack preview should succeed");
    assert_eq!(preview.files_to_extract.len(), 0);
    assert_eq!(
        preview.skipped_existing.as_slice(),
        std::slice::from_ref(&output_file)
    );
    assert_eq!(preview.overwritten.len(), 0);
    assert!(preview.remove_archive);
    assert_eq!(fs::read(&archive_path).unwrap(), original_archive);
    assert_eq!(fs::read(&output_file).unwrap(), b"keep existing");

    let report = unpack_with_report(settings).expect("archive should extract without overwrite");
    assert_eq!(report.extracted_files, 0);
    assert_eq!(report.skipped_existing_files, 1);
    assert_eq!(report.overwritten_files, 0);
    assert!(report.archive_removed);
    assert!(!archive_path.exists());
    assert_eq!(fs::read(&output_file).unwrap(), b"keep existing");
    fs::remove_dir_all(root).expect("temporary unpack root should be removed");
}

#[test]
fn unpack_rejects_archive_paths_that_escape_the_output_directory() {
    let root = temporary_path("unsafe-unpack-root");
    let archive_path = root.join("unsafe.bsa");
    let output_dir = root.join("output");
    let escaped_path = root.join("outside.txt");
    fs::create_dir_all(&root).expect("temporary unpack root should be created");

    let mut archive = Archive::new(ArchiveVersion::Tes3, ArchiveType::Standard);
    archive
        .insert(
            b"../outside.txt",
            ArchiveFile::from_contents(ArchiveVersion::Tes3, ArchiveType::Standard, b"outside")
                .expect("file contents should be accepted"),
        )
        .expect("file should be inserted");
    archive
        .write_to_path(&archive_path)
        .expect("archive should be written");

    assert!(matches!(
        unpack(UnpackSettings {
            archive_path: archive_path.clone(),
            extract_to_dir: Some(output_dir),
            remove_archive: false,
            overwrite_existing: true,
        }),
        Err(UnpackError::UnsafePath(_))
    ));
    assert!(!escaped_path.exists());
    fs::remove_dir_all(root).expect("temporary unpack root should be removed");
}

#[cfg(unix)]
#[test]
fn unpack_rejects_symbolic_linked_parent_directories() {
    use std::os::unix::fs::symlink;

    let root = temporary_path("symlink-unpack-root");
    let archive_path = root.join("archive.bsa");
    let output_dir = root.join("output");
    let outside_dir = root.join("outside");
    fs::create_dir_all(&output_dir).expect("output directory should be created");
    fs::create_dir_all(&outside_dir).expect("outside directory should be created");
    symlink(&outside_dir, output_dir.join("meshes")).expect("parent symlink should be created");

    let mut archive = Archive::new(ArchiveVersion::Tes3, ArchiveType::Standard);
    archive
        .insert(
            "meshes/model.nif",
            ArchiveFile::from_contents(ArchiveVersion::Tes3, ArchiveType::Standard, b"mesh")
                .expect("file contents should be accepted"),
        )
        .expect("file should be inserted");
    archive
        .write_to_path(&archive_path)
        .expect("archive should be written");

    assert!(matches!(
        unpack(UnpackSettings {
            archive_path,
            extract_to_dir: Some(output_dir),
            remove_archive: false,
            overwrite_existing: true,
        }),
        Err(UnpackError::WriteFile { .. })
    ));
    assert!(!outside_dir.join("model.nif").exists());
    fs::remove_dir_all(root).expect("temporary unpack root should be removed");
}

#[test]
fn packer_reports_file_errors_and_then_stops() {
    let input_dir = temporary_path("missing-pack-input");
    let file_path = input_dir.join("meshes/model.nif");
    fs::create_dir_all(file_path.parent().unwrap()).expect("mesh directory should be created");
    fs::write(&file_path, b"mesh").expect("mesh should be written");
    let settings = PackSettings {
        input_dir: input_dir.clone(),
        version: ArchiveVersion::Sse,
        max_size: 1024,
        has_texture_archive: false,
        compress: false,
        standard_files: vec![AllowedPath {
            extension: ".nif".to_owned(),
            directories: vec!["meshes".to_owned()],
            tes4_type_bits: 1,
        }],
        texture_files: Vec::new(),
        incompressible_files: Vec::new(),
        file_filter: None,
    };
    let mut packer = Packer::new(settings).expect("input directory scan should succeed");
    fs::remove_file(&file_path).expect("selected mesh should be removed");

    assert!(matches!(
        packer.next(),
        Some(Err(PackError::Read { path, .. })) if path == file_path
    ));
    assert!(packer.next().is_none());
    fs::remove_dir_all(input_dir).expect("temporary pack input should be removed");
}

#[test]
fn malformed_unknown_and_unavailable_xmem_archives_fail_explicitly() {
    let unknown_path = temporary_path("bsa");
    fs::write(&unknown_path, b"not an archive").expect("unknown fixture should be written");
    assert!(matches!(
        Archive::open(&unknown_path),
        Err(ArchiveError::UnknownFormat)
    ));
    fs::remove_file(&unknown_path).expect("unknown fixture should be removed");

    let malformed_path = temporary_path("bsa");
    fs::write(&malformed_path, b"BSA\0").expect("malformed fixture should be written");
    assert!(matches!(
        Archive::open(&malformed_path),
        Err(ArchiveError::Malformed)
    ));
    fs::remove_file(&malformed_path).expect("malformed fixture should be removed");

    let unsupported_path = temporary_path("bsa");
    let mut header = vec![0_u8; 36];
    header[..4].copy_from_slice(b"BSA\0");
    header[4..8].copy_from_slice(&104_u32.to_le_bytes());
    header[8..12].copy_from_slice(&36_u32.to_le_bytes());
    header[12..16].copy_from_slice(&(1_u32 << 9).to_le_bytes());
    fs::write(&unsupported_path, header).expect("XMem header should be written");
    assert!(matches!(
        Archive::open(&unsupported_path),
        Err(ArchiveError::Unsupported)
    ));
    fs::remove_file(unsupported_path).expect("XMem fixture should be removed");
}
