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
