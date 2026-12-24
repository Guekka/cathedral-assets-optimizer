use std::{
    env, fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

use super::*;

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
fn round_trips_representative_archive_versions() {
    for (version, payload, compress) in [
        (ArchiveVersion::Tes3, b"TES3 payload".as_slice(), false),
        (ArchiveVersion::Tes4, b"TES4 payload".as_slice(), true),
        (ArchiveVersion::Sse, b"SSE payload".as_slice(), true),
        (ArchiveVersion::Fo4, b"FO4 payload".as_slice(), true),
        (
            ArchiveVersion::Starfield,
            b"Starfield payload".as_slice(),
            true,
        ),
    ] {
        round_trip(
            version,
            ArchiveType::Standard,
            b"meshes/model.nif",
            payload,
            compress,
        );
    }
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
