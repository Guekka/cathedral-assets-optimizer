use std::{
    fs,
    path::{Path, PathBuf},
};

use bethutil::{
    Game, Texture, TextureError, compute_texture_steps,
    dimension::{Dimension, ResizeRatio, compute_resize_dimension_ratio},
    format::Format,
    optimize::{BestFormatFor, ResizeSpec, Settings},
    optimize_texture,
    texture::mse,
};

fn fixture_root() -> Option<PathBuf> {
    std::env::var_os("BETHUTIL_TEX_TEST_DATA_DIR").map(PathBuf::from)
}

fn dds_files(directory: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    if !directory.exists() {
        return Ok(files);
    }
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.is_dir() {
            files.extend(dds_files(&path)?);
        } else if path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("dds"))
        {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

fn assert_same_layout(left: &Texture, right: &Texture) {
    assert_same_layout_except_format(left, right);
    assert_eq!(left.info().format, right.info().format);
}

fn assert_same_layout_except_format(left: &Texture, right: &Texture) {
    let left = left.info();
    let right = right.info();
    assert_eq!(left.width, right.width);
    assert_eq!(left.height, right.height);
    assert_eq!(left.depth, right.depth);
    assert_eq!(left.array_size, right.array_size);
    assert_eq!(left.mip_levels, right.mip_levels);
    assert_eq!(left.is_cubemap, right.is_cubemap);
}

fn mip_has_transparency(texture: &Texture, mip: u32) -> bool {
    let info = texture.info();
    let layers = info.array_size * if info.is_cubemap != 0 { 6 } else { 1 };
    (0..layers).any(|layer| {
        texture
            .mip_rgba8(layer, mip)
            .expect("decode fixture mip")
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel[3] != 255)
    })
}

fn assert_expected(
    root: &str,
    name: &str,
    mut operation: impl FnMut(&mut Texture, &Path) -> Result<(), TextureError>,
) {
    let Some(fixture_root) = fixture_root() else {
        eprintln!("fixture checks need BETHUTIL_TEX_TEST_DATA_DIR; skipping {name}");
        return;
    };
    let input_root = fixture_root.join(root).join("in");
    let expected_root = fixture_root.join(root).join("expected");
    let inputs = dds_files(&input_root).expect("enumerate input fixtures");
    assert!(
        !inputs.is_empty(),
        "no DDS fixtures under {}",
        input_root.display()
    );

    for input_path in inputs {
        let relative = input_path.strip_prefix(&input_root).unwrap();
        let expected_path = expected_root.join(relative);
        let mut output = Texture::load(&input_path).expect("load input DDS");
        operation(&mut output, &input_path).expect("run texture operation");
        let expected = Texture::load(&expected_path).expect("load expected DDS");
        assert_same_layout(&output, &expected);
        let error = mse(&output, &expected).expect("compare texture output");
        assert!(
            error <= 0.002,
            "{name}: {} MSE was {error}",
            relative.display()
        );
    }
}

#[test]
fn legacy_processing_outputs_remain_compatible() {
    assert_expected("decompress", "decompress", |texture, _| {
        texture.decompress()
    });
    assert_expected(
        "make_transparent_alpha",
        "make_transparent_alpha",
        |texture, _| texture.make_transparent_alpha(),
    );
    assert_expected("convert", "convert to BC7", |texture, _| {
        texture.convert(Format::BC7_UNORM)
    });
    assert_expected("convert2", "convert2 to BC7", |texture, _| {
        texture.convert(Format::BC7_UNORM)
    });
    assert_expected("generate_mipmaps", "generate mipmaps", |texture, _| {
        texture.generate_mipmaps()
    });
    assert_expected("resize", "resize", |texture, _| {
        let target = compute_resize_dimension_ratio(
            Dimension {
                w: texture.width as usize,
                h: texture.height as usize,
            },
            ResizeRatio {
                ratio: 3,
                min: Dimension { w: 200, h: 200 },
            },
        );
        texture.resize(
            u32::try_from(target.w).map_err(|_| TextureError::BadInput)?,
            u32::try_from(target.h).map_err(|_| TextureError::BadInput)?,
        )
    });

    let Some(root) = fixture_root() else {
        eprintln!("fixture checks need BETHUTIL_TEX_TEST_DATA_DIR; skipping BC1 fixture");
        return;
    };
    let path = root.join("convert_bc1/in/01.dds");
    let mut texture = Texture::load(path).expect("load BC1 input fixture");
    texture.convert(Format::BC1_UNORM).expect("convert to BC1");
    let expected =
        Texture::load(root.join("convert_bc1/expected/01.dds")).expect("load BC1 expected fixture");
    assert_same_layout(&texture, &expected);
    assert!(mse(&texture, &expected).unwrap() <= 0.002);
}

fn assert_crunch_compression_quality(
    dataset: &str,
    name: &str,
    format: Format,
    max_relative_mse: f32,
) {
    let Some(root) = fixture_root() else {
        eprintln!("fixture checks need BETHUTIL_TEX_TEST_DATA_DIR; skipping {dataset}");
        return;
    };
    let input_path = root.join(dataset).join("in").join(name);
    let input =
        Texture::load(&input_path).unwrap_or_else(|error| panic!("load {dataset} input: {error}"));
    let crunch = Texture::load(root.join(dataset).join("expected").join(name))
        .unwrap_or_else(|error| panic!("load {dataset} Crunch output: {error}"));
    let mut rust = Texture::load(input_path)
        .unwrap_or_else(|error| panic!("load {dataset} input for Rust: {error}"));
    rust.convert(format)
        .unwrap_or_else(|error| panic!("encode {dataset} as {format:?}: {error}"));

    assert_same_layout(&rust, &crunch);
    let crunch_mse = mse(&input, &crunch).expect("measure Crunch error against source");
    let rust_mse = mse(&input, &rust).expect("measure Rust error against source");
    let relative_mse = rust_mse / crunch_mse;
    let output_mse = mse(&rust, &crunch).expect("compare decoded Crunch and Rust output");
    eprintln!(
        "{dataset}: Rust/Crunch source MSE ratio {relative_mse:.5}; Rust MSE {rust_mse:.8}, Crunch MSE {crunch_mse:.8}, output agreement MSE {output_mse:.8}"
    );
    assert!(
        relative_mse <= max_relative_mse,
        "{dataset}: Rust error is {:.3}% of Crunch error (maximum {:.3}%; Rust {rust_mse:.8}, Crunch {crunch_mse:.8})",
        relative_mse * 100.0,
        max_relative_mse * 100.0,
    );
}

#[test]
fn rust_bc1_and_bc3_stay_within_crunch_quality_budget() {
    assert_crunch_compression_quality("crunch_compress_dxt1", "rock.dds", Format::BC1_UNORM, 1.012);
    // Balanced BC3 trades a small amount of Crunch-fixture quality for speed;
    // the corpus benchmark still favors it over DirectXTex CPU for BC3.
    assert_crunch_compression_quality(
        "crunch_compress_dxt5",
        "rock_n.dds",
        Format::BC3_UNORM,
        1.15,
    );
}

#[test]
fn rust_resize_and_mipmap_outputs_match_crunch_references() {
    assert_expected("crunch_mipmaps", "Crunch mipmaps", |texture, _| {
        texture.generate_mipmaps()
    });
    assert_expected("crunch_resize", "Crunch resize", |texture, _| {
        let target = compute_resize_dimension_ratio(
            Dimension {
                w: texture.width as usize,
                h: texture.height as usize,
            },
            ResizeRatio {
                ratio: 3,
                min: Dimension { w: 200, h: 200 },
            },
        );
        texture.resize(
            u32::try_from(target.w).map_err(|_| TextureError::BadInput)?,
            u32::try_from(target.h).map_err(|_| TextureError::BadInput)?,
        )
    });
}

#[test]
fn legacy_optimize_pipeline_output_remains_compatible() {
    let Some(root) = fixture_root() else {
        eprintln!("fixture checks need BETHUTIL_TEX_TEST_DATA_DIR; skipping optimize fixtures");
        return;
    };
    let input_root = root.join("optimize/in");
    let expected_root = root.join("optimize/expected");
    let inputs = dds_files(&input_root).expect("enumerate optimize fixtures");
    assert!(
        !inputs.is_empty(),
        "no DDS fixtures under {}",
        input_root.display()
    );

    let mut settings = Settings::for_game(Game::Sse);
    settings.output_format = BestFormatFor {
        uncompressed: Format::B8G8R8A8_UNORM,
        uncompressed_opaque: Format::R8G8B8A8_UNORM,
        compressed: Format::BC7_UNORM,
        compressed_opaque: Format::BC1_UNORM,
    };
    settings.use_format_whitelist = true;
    settings.allowed_formats = vec![Format::BC7_UNORM, Format::R8G8B8A8_UNORM];
    settings.compress = true;
    settings.mipmaps = true;
    settings.resize = ResizeSpec::Target(Dimension { w: 128, h: 128 });

    for input_path in inputs {
        let relative = input_path.strip_prefix(&input_root).unwrap();
        let expected_path = expected_root.join(relative);
        let mut texture = Texture::load(&input_path).expect("load optimize input");
        let source_top_mip_is_opaque = !mip_has_transparency(&texture, 0);
        let source_lower_mips_have_alpha =
            (1..texture.mip_levels).any(|mip| mip_has_transparency(&texture, mip));
        let steps = compute_texture_steps(&texture, &input_path, &settings)
            .expect("analyze optimize pipeline");
        let rebuilds_mips = steps.resize.is_some() || steps.mipmaps;
        optimize_texture(&mut texture, steps).expect("run optimize pipeline");
        let expected = Texture::load(&expected_path).expect("load optimize expected output");
        if texture.info().format == expected.info().format {
            assert_same_layout(&texture, &expected);
        } else {
            // If resizing discards all source mips except mip zero, alpha confined to
            // lower source mips no longer requires BC7 in the rebuilt output.
            assert!(rebuilds_mips && source_top_mip_is_opaque && source_lower_mips_have_alpha);
            assert_eq!(texture.info().format, Format::BC1_UNORM);
            assert_eq!(expected.info().format, Format::BC7_UNORM);
            assert_same_layout_except_format(&texture, &expected);
        }
        let error = mse(&texture, &expected).expect("compare optimized texture");
        assert!(
            error <= 0.002,
            "optimize: {} MSE was {error}",
            relative.display()
        );
    }
}

#[test]
fn load_save_and_memory_io_match_for_fixture() {
    let Some(root) = fixture_root() else {
        eprintln!("fixture checks need BETHUTIL_TEX_TEST_DATA_DIR; skipping memory I/O");
        return;
    };
    let input_path = root.join("tex_memory_io/in/tex.dds");
    let raw = fs::read(&input_path).expect("read memory I/O fixture");
    let from_memory = Texture::from_bytes(&raw).expect("load fixture from memory");
    let from_file = Texture::load(&input_path).expect("load fixture from disk");
    assert_eq!(from_memory, from_file);

    let output_path = std::env::temp_dir().join(format!(
        "bethutil-tex-rust-memory-io-{}.dds",
        std::process::id()
    ));
    from_memory
        .save(&output_path)
        .expect("save fixture to disk");
    let saved_to_file = fs::read(&output_path).expect("read saved fixture");
    let saved_to_memory = from_memory.to_bytes().expect("serialize fixture to memory");
    let _ = fs::remove_file(output_path);
    assert_eq!(saved_to_file, saved_to_memory);
}
