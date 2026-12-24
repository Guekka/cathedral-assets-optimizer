use std::path::Path;

use super::*;
use crate::texture::{TextureInfo, dimension::Dimension};

fn make_texture(
    width: u32,
    height: u32,
    format: Format,
    array_size: u32,
    mip_levels: u32,
) -> Texture {
    Texture::create(TextureInfo {
        array_size,
        mip_levels,
        ..TextureInfo::new(width, height, format)
    })
    .unwrap()
}

fn bare_settings() -> Settings {
    let mut settings = Settings::for_game(Game::Sse);
    settings.compress = false;
    settings.resize = ResizeSpec::None;
    settings.mipmaps = false;
    settings.use_format_whitelist = false;
    settings.output_format = BestFormatFor {
        uncompressed: Format::R8G8B8A8_UNORM,
        uncompressed_opaque: Format::R8G8B8A8_UNORM,
        compressed: Format::BC7_UNORM,
        compressed_opaque: Format::BC5_UNORM,
    };
    settings
}

#[test]
fn game_defaults_match_existing_presets() {
    let sse = Settings::for_game(Game::Sse);
    assert!(sse.compress);
    assert_eq!(sse.output_format.compressed, Format::BC7_UNORM);
    assert_eq!(sse.output_format.compressed_opaque, Format::BC7_UNORM);
    assert_eq!(
        sse.allowed_formats,
        [
            Format::BC7_UNORM,
            Format::BC5_UNORM,
            Format::BC3_UNORM,
            Format::BC1_UNORM,
            Format::R8G8B8A8_UNORM,
            Format::B8G8R8A8_UNORM,
        ]
    );

    let tes3 = Settings::for_game(Game::Tes3);
    assert!(!tes3.compress);
    assert_eq!(tes3.output_format.compressed, Format::BC3_UNORM);
    assert_eq!(Settings::for_game(Game::Custom).game, Game::Custom);
}

#[test]
fn texture_name_suffixes_match_legacy_rules() {
    assert_eq!(
        guess_texture_type(Path::new("some_name_n.dds")),
        Some(TextureType::Normal)
    );
    assert_eq!(
        guess_texture_type(Path::new("some_name_MSN.dds")),
        Some(TextureType::ModelSpaceNormal)
    );
    assert_eq!(
        guess_texture_type(Path::new("some_name_em.dds")),
        Some(TextureType::EnvironmentMask)
    );
    assert_eq!(guess_texture_type(Path::new("some_name.dds")), None);
    assert_eq!(
        guess_texture_type(Path::new("somename.dds")),
        Some(TextureType::Diffuse)
    );
    assert_eq!(
        guess_texture_type(Path::new("somename.DDS")),
        Some(TextureType::Diffuse)
    );
}

#[test]
fn canonical_paths_and_tga_detection_follow_existing_rules() {
    let texture_path = Path::new(r" A\B\Textures\Land\File.DDS ");
    assert_eq!(
        NormalizedPath::new(texture_path, TEXTURES_PREFIX),
        NormalizedPath::new("land/file.dds", TEXTURES_PREFIX)
    );
    assert!(is_tga(Path::new("folder/IMAGE.TGA")));
    assert!(!is_tga(Path::new("folder/image.tga.dds")));
}

#[test]
fn optimization_steps_preserve_resize_mipmap_and_format_policy() {
    let mut texture = make_texture(512, 512, Format::R8G8B8A8_UNORM, 1, 1);
    texture.data.fill(255);
    let mut settings = bare_settings();
    settings.compress = true;
    settings.mipmaps = true;
    settings.resize = ResizeSpec::Ratio(ResizeRatio {
        ratio: 7,
        min: Dimension { w: 128, h: 128 },
    });

    let steps = compute_texture_steps(&texture, Path::new("some/path.dds"), &settings).unwrap();
    assert_eq!(steps.resize, Some(Dimension { w: 128, h: 128 }));
    assert!(!steps.add_transparent_alpha);
    assert!(steps.mipmaps);
    assert_eq!(steps.best_format, Format::BC5_UNORM);
    assert!(steps.convert);
}

#[test]
fn discarded_mips_do_not_affect_alpha_format_selection() {
    let mut texture = make_texture(8, 8, Format::R8G8B8A8_UNORM, 1, 2);
    texture.data.fill(255);
    for pixel in texture.data[8 * 8 * 4..].as_chunks_mut::<4>().0.iter_mut() {
        pixel[3] = 0;
    }
    let mut settings = bare_settings();
    settings.compress = true;

    let retained_steps =
        compute_texture_steps(&texture, Path::new("textures/test/rock_d.dds"), &settings).unwrap();
    assert_eq!(retained_steps.best_format, Format::BC7_UNORM);

    settings.resize = ResizeSpec::Target(Dimension { w: 4, h: 4 });
    let resized_steps =
        compute_texture_steps(&texture, Path::new("textures/test/rock_d.dds"), &settings).unwrap();
    assert_eq!(resized_steps.resize, Some(Dimension { w: 4, h: 4 }));
    assert!(resized_steps.mipmaps);
    assert_eq!(resized_steps.best_format, Format::BC5_UNORM);
}

#[test]
fn best_format_does_not_force_conversion_when_policy_keeps_source_format() {
    let mut texture = make_texture(8, 8, Format::R8G8B8A8_UNORM, 1, 1);
    texture.data.fill(255);
    let mut settings = bare_settings();
    settings.output_format.uncompressed = Format::B8G8R8A8_UNORM;
    settings.output_format.uncompressed_opaque = Format::B8G8R8A8_UNORM;

    let steps = compute_texture_steps(&texture, Path::new("texture.dds"), &settings).unwrap();
    assert_eq!(steps.best_format, Format::B8G8R8A8_UNORM);
    assert!(!steps.convert);

    optimize_texture(&mut texture, steps).unwrap();
    assert_eq!(texture.format, Format::R8G8B8A8_UNORM);
}

#[test]
fn role_aware_format_selection_uses_channel_efficient_game_formats() {
    let settings = Settings::for_game(Game::Sse);

    let mut normal = make_texture(8, 8, Format::R8G8B8A8_UNORM, 1, 1);
    for pixel in normal.data.as_chunks_mut::<4>().0.iter_mut() {
        pixel[3] = 255;
    }
    let normal_steps =
        compute_texture_steps(&normal, Path::new("textures/test/rock_n.dds"), &settings).unwrap();
    assert_eq!(normal_steps.best_format, Format::BC5_UNORM);

    let scalar = make_texture(8, 8, Format::R8_UNORM, 1, 1);
    let scalar_steps =
        compute_texture_steps(&scalar, Path::new("textures/test/rock_p.dds"), &settings).unwrap();
    assert_eq!(scalar_steps.best_format, Format::BC4_UNORM);

    let diffuse = make_texture(8, 8, Format::R8G8B8A8_UNORM, 1, 1);
    let diffuse_steps =
        compute_texture_steps(&diffuse, Path::new("textures/test/rock_d.dds"), &settings).unwrap();
    assert_eq!(diffuse_steps.best_format, Format::BC7_UNORM);

    let cubemap = Texture::create(TextureInfo {
        is_cubemap: 1,
        ..TextureInfo::new(8, 8, Format::R8G8B8A8_UNORM)
    })
    .unwrap();
    let cube_steps =
        compute_texture_steps(&cubemap, Path::new("textures/test/sky_e.dds"), &settings).unwrap();
    assert_eq!(cube_steps.best_format, Format::BC7_UNORM);
}

#[test]
fn no_op_optimization_preserves_compressed_blocks() {
    let mut texture = make_texture(32, 32, Format::R8G8B8A8_UNORM, 1, 1);
    for (index, pixel) in texture.data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        pixel.copy_from_slice(
            [
                u8::try_from(index % 251).expect("value is below 251"),
                u8::try_from((index / 3) % 251).expect("value is below 251"),
                u8::try_from((index / 7) % 251).expect("value is below 251"),
                255,
            ]
            .as_slice(),
        );
    }
    texture.convert(Format::BC7_UNORM).unwrap();
    let original_blocks = texture.data.clone();
    let steps = OptimizationSteps {
        resize: None,
        add_transparent_alpha: false,
        mipmaps: false,
        best_format: Format::BC7_UNORM,
        convert: false,
    };

    optimize_texture(&mut texture, steps).unwrap();

    assert_eq!(texture.data, original_blocks);
    assert_eq!(texture.format, Format::BC7_UNORM);
}

#[test]
fn full_optimize_pipeline_resizes_mipmaps_and_compresses() {
    let mut texture = make_texture(512, 512, Format::R8G8B8A8_UNORM, 1, 1);
    for (index, pixel) in texture.data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        pixel.copy_from_slice(&[
            u8::try_from(index % 251).expect("value is below 251"),
            u8::try_from((index / 3) % 251).expect("value is below 251"),
            u8::try_from((index / 7) % 251).expect("value is below 251"),
            255,
        ]);
    }
    let mut settings = bare_settings();
    settings.compress = true;
    settings.mipmaps = true;
    settings.resize = ResizeSpec::Ratio(ResizeRatio {
        ratio: 7,
        min: Dimension { w: 128, h: 128 },
    });

    let steps = compute_texture_steps(&texture, Path::new("texture.dds"), &settings).unwrap();
    optimize_texture(&mut texture, steps).unwrap();
    assert_eq!(texture.width, 128);
    assert_eq!(texture.height, 128);
    assert_eq!(texture.mip_levels, 8);
    assert_eq!(texture.format, Format::BC5_UNORM);
}

#[test]
fn tiny_odd_and_one_pixel_inputs_keep_valid_mip_chains() {
    let mut tiny = make_texture(3, 2, Format::R8G8B8A8_UNORM, 1, 1);
    let mut tiny_settings = bare_settings();
    tiny_settings.compress = true;
    tiny_settings.mipmaps = true;
    let tiny_steps = compute_texture_steps(&tiny, Path::new("tiny.dds"), &tiny_settings).unwrap();
    assert_eq!(tiny_steps.best_format, Format::R8G8B8A8_UNORM);
    assert!(tiny_steps.convert);
    assert!(tiny_steps.mipmaps);
    optimize_texture(&mut tiny, tiny_steps).unwrap();
    assert_eq!(tiny.mip_levels, 2);
    assert_eq!(tiny.format, Format::R8G8B8A8_UNORM);
    assert_eq!(tiny.mip_rgba8(0, 1).unwrap().len(), 4);

    let mut one_pixel = make_texture(1, 1, Format::R8G8B8A8_UNORM, 1, 1);
    let mut mip_settings = bare_settings();
    mip_settings.mipmaps = true;
    let steps = compute_texture_steps(&one_pixel, Path::new("one.dds"), &mip_settings).unwrap();
    assert!(!steps.mipmaps);
    optimize_texture(&mut one_pixel, steps).unwrap();
    assert_eq!(one_pixel.mip_levels, 1);
}

#[test]
fn complete_volume_mip_chain_is_kept_and_incomplete_chain_still_errors() {
    let mut settings = bare_settings();
    settings.mipmaps = true;

    let mut complete = Texture::create(TextureInfo {
        depth: 8,
        mip_levels: 4,
        ..TextureInfo::new(4, 4, Format::R8G8B8A8_UNORM)
    })
    .unwrap();
    let original_data = complete.data.clone();
    let steps = compute_texture_steps(&complete, Path::new("volume.dds"), &settings).unwrap();
    assert!(!steps.mipmaps);
    assert_eq!(steps.best_format, complete.format);

    optimize_texture(&mut complete, steps).unwrap();

    assert_eq!(complete.mip_levels, 4);
    assert_eq!(complete.data, original_data);

    let mut incomplete = Texture::create(TextureInfo {
        depth: 8,
        mip_levels: 3,
        ..TextureInfo::new(4, 4, Format::R8G8B8A8_UNORM)
    })
    .unwrap();
    let steps = compute_texture_steps(&incomplete, Path::new("volume.dds"), &settings).unwrap();
    assert!(steps.mipmaps);
    assert_eq!(
        optimize_texture(&mut incomplete, steps),
        Err(TextureError::BadInput)
    );
}

#[test]
fn resizing_partial_mip_chain_rebuilds_every_level() {
    let mut texture = make_texture(15, 9, Format::R8G8B8A8_UNORM, 1, 2);
    let mut settings = bare_settings();
    settings.resize = ResizeSpec::Target(Dimension { w: 8, h: 4 });
    let steps = compute_texture_steps(&texture, Path::new("partial.dds"), &settings).unwrap();
    assert_eq!(steps.resize, Some(Dimension { w: 8, h: 4 }));
    assert!(steps.mipmaps);

    optimize_texture(&mut texture, steps).unwrap();
    assert_eq!((texture.width, texture.height), (8, 4));
    assert_eq!(texture.mip_levels, 4);
    assert_eq!(texture.mip_rgba8(0, 3).unwrap().len(), 4);
}

#[test]
fn alpha_removal_rejects_nonopaque_pixels() {
    let mut texture = make_texture(4, 4, Format::R8G8B8A8_UNORM, 1, 1);
    texture.data.fill(255);
    texture.data[3] = 128;
    let steps = OptimizationSteps {
        resize: None,
        add_transparent_alpha: false,
        mipmaps: false,
        best_format: Format::BC5_UNORM,
        convert: true,
    };
    assert_eq!(
        optimize_texture(&mut texture, steps),
        Err(TextureError::BadInput)
    );
}

#[test]
fn landscape_rule_adds_transparent_alpha_only_for_matching_path() {
    let mut texture = make_texture(4, 4, Format::R8G8B8A8_UNORM, 1, 1);
    texture.data.fill(255);
    let mut settings = bare_settings();
    settings.landscape_textures = vec![NormalizedPath::new("landscape/file.dds", TEXTURES_PREFIX)];
    let unmatched_steps = compute_texture_steps(
        &texture,
        Path::new("textures/landscape/other.dds"),
        &settings,
    )
    .unwrap();
    assert!(!unmatched_steps.add_transparent_alpha);

    let steps = compute_texture_steps(
        &texture,
        Path::new("textures/landscape/file.dds"),
        &settings,
    )
    .unwrap();
    assert!(steps.add_transparent_alpha);
    optimize_texture(&mut texture, steps).unwrap();
    assert!(
        texture
            .mip_rgba8(0, 0)
            .unwrap()
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel[3] == 0)
    );
}

#[test]
fn landscape_rule_does_not_match_a_prefix_inside_another_component() {
    let texture = make_texture(4, 4, Format::R8G8B8A8_UNORM, 1, 1);
    let mut settings = bare_settings();
    settings.landscape_textures = vec![NormalizedPath::new("landscape/file.dds", TEXTURES_PREFIX)];

    let steps = compute_texture_steps(
        &texture,
        Path::new("mods/nottextures/landscape/file.dds"),
        &settings,
    )
    .unwrap();
    assert!(!steps.add_transparent_alpha);
}
