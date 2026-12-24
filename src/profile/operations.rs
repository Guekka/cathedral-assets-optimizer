use super::*;

use super::settings::write_settings_file;
use crate::{
    OptimizationLevel, RuntimeMeshSettings, RuntimePerFileSettings, RuntimeProfile,
    RuntimeTextureSettings,
};
use serde_json::json;

impl TextureSettings {
    pub(super) fn for_game(game: Game) -> Self {
        Self {
            game,
            compress: game.compress_by_default(),
            resize: ResizeVariant {
                index: 0,
                value: Value::Null,
            },
            mipmaps: true,
            landscape_textures: Vec::new(),
        }
    }

    pub(super) fn into_runtime(self) -> Result<RuntimeTextureSettings, String> {
        let resize = match self.resize.index {
            0 => bethutil::texture::optimize::ResizeSpec::None,
            1 => {
                let ratio: ResizeRatio = serde_json::from_value(self.resize.value)
                    .map_err(|error| format!("invalid texture resize ratio: {error}"))?;
                bethutil::texture::optimize::ResizeSpec::Ratio(
                    bethutil::texture::dimension::ResizeRatio {
                        ratio: ratio.ratio,
                        min: bethutil::texture::dimension::Dimension {
                            w: ratio.min.w,
                            h: ratio.min.h,
                        },
                    },
                )
            }
            2 => {
                let size: Dimension = serde_json::from_value(self.resize.value)
                    .map_err(|error| format!("invalid texture resize dimensions: {error}"))?;
                bethutil::texture::optimize::ResizeSpec::Target(
                    bethutil::texture::dimension::Dimension {
                        w: size.w,
                        h: size.h,
                    },
                )
            }
            kind => return Err(format!("unknown texture resize kind: {kind}")),
        };
        Ok(RuntimeTextureSettings {
            game: self.game.into(),
            compress: self.compress,
            mipmaps: self.mipmaps,
            resize,
            landscape_textures: self.landscape_textures,
        })
    }
}

#[derive(Deserialize)]
struct Dimension {
    w: usize,
    h: usize,
}

#[derive(Deserialize)]
struct ResizeRatio {
    ratio: u8,
    min: Dimension,
}

pub(super) fn resize_options(resize: &ResizeVariant) -> Result<TextureResizeOptions, String> {
    match resize.index {
        0 => Ok(TextureResizeOptions::default()),
        1 => {
            let ratio: ResizeRatio = serde_json::from_value(resize.value.clone())
                .map_err(|error| format!("invalid texture resize ratio: {error}"))?;
            Ok(TextureResizeOptions {
                mode: 1,
                ratio: ratio.ratio,
                min_width: u32::try_from(ratio.min.w)
                    .map_err(|error| format!("invalid minimum resize width: {error}"))?,
                min_height: u32::try_from(ratio.min.h)
                    .map_err(|error| format!("invalid minimum resize height: {error}"))?,
                ..TextureResizeOptions::default()
            })
        }
        2 => {
            let dimension: Dimension = serde_json::from_value(resize.value.clone())
                .map_err(|error| format!("invalid texture resize dimensions: {error}"))?;
            Ok(TextureResizeOptions {
                mode: 2,
                width: u32::try_from(dimension.w)
                    .map_err(|error| format!("invalid resize width: {error}"))?,
                height: u32::try_from(dimension.h)
                    .map_err(|error| format!("invalid resize height: {error}"))?,
                ..TextureResizeOptions::default()
            })
        }
        kind => Err(format!("unknown texture resize mode: {kind}")),
    }
}

pub(super) fn resize_variant(options: TextureResizeOptions) -> Result<ResizeVariant, String> {
    let value = match options.mode {
        0 => Value::Null,
        1 if options.ratio > 0 => json!({
            "ratio": options.ratio,
            "min": { "w": options.min_width, "h": options.min_height },
        }),
        1 => return Err("resize ratio must be greater than zero".to_owned()),
        2 if options.width > 0 && options.height > 0 => {
            json!({ "w": options.width, "h": options.height })
        }
        2 => return Err("fixed resize width and height must be greater than zero".to_owned()),
        mode => return Err(format!("unknown texture resize mode: {mode}")),
    };
    Ok(ResizeVariant {
        index: options.mode,
        value,
    })
}

impl NifSettings {
    pub(super) fn into_runtime(self) -> RuntimeMeshSettings {
        RuntimeMeshSettings {
            target_game: self.target_game.into(),
            rename_referenced_textures: self.rename_referenced_textures,
            optimize: self.optimize,
            headpart_meshes: self.headpart_meshes,
        }
    }
}

impl PerFileSettings {
    pub(super) fn for_game(game: Game) -> Self {
        Self {
            pack: true,
            tex_optimize: 2,
            tex: TextureSettings::for_game(game),
            nif_optimize: 2,
            nif: NifSettings {
                target_game: game,
                rename_referenced_textures: true,
                optimize: false,
                headpart_meshes: Vec::new(),
            },
            hkx_optimize: 2,
            hkx_target: game,
            pattern: Pattern::wildcard("*"),
        }
    }

    pub(super) fn into_runtime(self) -> Result<RuntimePerFileSettings, String> {
        let pattern_type = match self.pattern.pattern_type {
            0 => FilePatternKind::Glob,
            1 => FilePatternKind::RegularExpression,
            2 => FilePatternKind::FolderAndExtension,
            kind => return Err(format!("unknown file pattern type: {kind}")),
        };
        let (simple_folder, simple_extension) =
            if pattern_type == FilePatternKind::FolderAndExtension {
                let folder =
                    self.pattern.folder.as_deref().ok_or_else(|| {
                        "simple file rules must include a folder field".to_owned()
                    })?;
                let extension = self.pattern.extension.as_deref().ok_or_else(|| {
                    "simple file rules must include an extension field".to_owned()
                })?;
                let normalized = Pattern::simple_rule(folder, extension, &self.pattern.name)?;
                if normalized.pattern != self.pattern.pattern {
                    return Err(
                        "simple file rule key does not match its folder and extension".to_owned(),
                    );
                }
                (
                    normalized.folder.unwrap_or_default(),
                    normalized.extension.unwrap_or_default(),
                )
            } else {
                (String::new(), String::new())
            };

        Ok(RuntimePerFileSettings {
            pack: self.pack,
            pattern: self.pattern.pattern,
            pattern_type,
            rule_name: self.pattern.name,
            simple_folder,
            simple_extension,
            tex_optimize: OptimizationLevel::try_from(self.tex_optimize)?,
            tex: self.tex.into_runtime()?,
            nif_optimize: OptimizationLevel::try_from(self.nif_optimize)?,
            nif: self.nif.into_runtime(),
            hkx_optimize: OptimizationLevel::try_from(self.hkx_optimize)?,
            hkx_target: self.hkx_target.into(),
        })
    }
}

impl Profile {
    pub(super) fn for_game(game: Game) -> Self {
        let mut profile = Self {
            bsa_operation: None,
            bsa_make_dummy_plugins: true,
            bsa_remove_files: true,
            bsa_allow_compression: true,
            bsa_make_overrides: false,
            bsa_max_size_mb: 0,
            dry_run: false,
            gpu_index: 0,
            optimization_mode: OptimizationMode::SingleMod,
            target_game: game,
            input_path: String::new(),
            mods_blacklist: Vec::new(),
            base_per_file_settings: PerFileSettings::for_game(game),
            per_file_settings: Vec::new(),
        };

        if game == Game::Fnv {
            profile.bsa_allow_compression = false;
            profile.bsa_make_overrides = true;
            profile.base_per_file_settings.pack = false;

            let mut lod_atlases = PerFileSettings::for_game(game);
            lod_atlases.pattern = Pattern::wildcard("textures/landscape/lod/*.dds");
            lod_atlases.tex_optimize = 0;

            let mut lod_textures = PerFileSettings::for_game(game);
            lod_textures.pattern = Pattern::regex(r".*lod(_[nsdgpe])?\.dds");
            lod_textures.tex_optimize = 0;

            let mut ui_textures = PerFileSettings::for_game(game);
            ui_textures.pattern = Pattern::regex(r"textures/interface/.*\.dds");
            ui_textures.tex_optimize = 0;

            let mut dds = PerFileSettings::for_game(game);
            dds.pattern = Pattern::wildcard("*.dds");
            dds.tex.compress = true;
            dds.tex.resize = ResizeVariant {
                index: 2,
                value: json!({"w": 2048, "h": 2048}),
            };

            let mut tga = PerFileSettings::for_game(game);
            tga.pattern = Pattern::wildcard("*.tga");
            tga.tex_optimize = 0;

            let mut meshes = PerFileSettings::for_game(game);
            meshes.pattern = Pattern::wildcard("*.nif");
            meshes.nif_optimize = 0;

            let mut sounds = PerFileSettings::for_game(game);
            sounds.pattern = Pattern::wildcard("*.[ow][ga][gv]");

            profile.per_file_settings = vec![
                lod_atlases,
                lod_textures,
                ui_textures,
                dds,
                tga,
                meshes,
                sounds,
            ];
        }

        profile
    }

    pub(super) fn into_runtime(self) -> Result<RuntimeProfile, String> {
        let mut per_file_settings = self
            .per_file_settings
            .into_iter()
            .map(PerFileSettings::into_runtime)
            .collect::<Result<Vec<_>, _>>()?;
        per_file_settings.push(self.base_per_file_settings.into_runtime()?);

        Ok(RuntimeProfile {
            optimization_mode: self.optimization_mode,
            bsa_operation: match self.bsa_operation {
                Some(BsaOperation::Create) => ArchiveJobOperation::Create,
                Some(BsaOperation::Extract) => ArchiveJobOperation::Extract,
                None => ArchiveJobOperation::None,
            },
            bsa_make_dummy_plugins: self.bsa_make_dummy_plugins,
            bsa_remove_files: self.bsa_remove_files,
            bsa_allow_compression: self.bsa_allow_compression,
            bsa_make_overrides: self.bsa_make_overrides,
            bsa_max_size_mb: self.bsa_max_size_mb,
            dry_run: self.dry_run,
            target_game: self.target_game.into(),
            per_file_settings,
        })
    }

    pub(super) fn validate(&self) -> Result<(), String> {
        let runtime = self.clone().into_runtime()?;
        crate::manager::validate_profile_rules(runtime.per_file_settings)
    }
}

fn set_operation(enabled: bool, is_default: bool, value: &mut u8) {
    if enabled {
        if is_default && *value == 0 {
            *value = 2;
        }
    } else {
        *value = 0;
    }
}

pub(super) fn apply_profile_operations(
    profile: &mut Profile,
    game: Game,
    operations: &JobOperations,
) -> Result<(), String> {
    profile.target_game = game;
    profile.bsa_operation = match operations.archive {
        ArchiveJobOperation::None => None,
        ArchiveJobOperation::Create => Some(BsaOperation::Create),
        ArchiveJobOperation::Extract => Some(BsaOperation::Extract),
    };
    profile.bsa_remove_files = operations.remove_packed_files;
    profile.bsa_allow_compression = operations.compress_archives;
    profile.bsa_make_dummy_plugins = operations.make_dummy_plugins;
    profile.bsa_make_overrides = operations.make_overrides;
    profile.bsa_max_size_mb = operations.bsa_max_size_mb;

    let update_game = |settings: &mut PerFileSettings| {
        settings.tex.game = game;
        settings.nif.target_game = game;
        settings.hkx_target = game;
    };
    update_game(&mut profile.base_per_file_settings);
    let defaults = &mut profile.base_per_file_settings;
    set_operation(
        operations.assets.contains(&AssetOperation::Meshes),
        true,
        &mut defaults.nif_optimize,
    );
    set_operation(
        operations.assets.contains(&AssetOperation::Textures),
        true,
        &mut defaults.tex_optimize,
    );
    set_operation(
        operations.assets.contains(&AssetOperation::Animations),
        true,
        &mut defaults.hkx_optimize,
    );
    defaults.pack = operations.pack;
    defaults.tex.compress = operations.compress_textures;
    defaults.tex.mipmaps = operations.generate_mipmaps;
    defaults.nif.rename_referenced_textures = operations.rename_texture_references;
    defaults.nif.optimize = operations.optimize_mesh_data;
    defaults.tex.resize = resize_variant(operations.texture_resize)?;

    for settings in &mut profile.per_file_settings {
        update_game(settings);
    }
    Ok(())
}

pub(super) fn operations_from_profile(profile: &Profile) -> Result<JobOperations, String> {
    let defaults = &profile.base_per_file_settings;
    let mut assets = BTreeSet::new();
    if defaults.nif_optimize > 0 {
        assets.insert(AssetOperation::Meshes);
    }
    if defaults.tex_optimize > 0 {
        assets.insert(AssetOperation::Textures);
    }
    if defaults.hkx_optimize > 0 {
        assets.insert(AssetOperation::Animations);
    }
    Ok(JobOperations {
        assets,
        archive: match profile.bsa_operation {
            Some(BsaOperation::Create) => ArchiveJobOperation::Create,
            Some(BsaOperation::Extract) => ArchiveJobOperation::Extract,
            None => ArchiveJobOperation::None,
        },
        bsa_max_size_mb: profile.bsa_max_size_mb,
        dry_run: profile.dry_run,
        pack: defaults.pack,
        remove_packed_files: profile.bsa_remove_files,
        compress_textures: defaults.tex.compress,
        generate_mipmaps: defaults.tex.mipmaps,
        rename_texture_references: defaults.nif.rename_referenced_textures,
        optimize_mesh_data: defaults.nif.optimize,
        compress_archives: profile.bsa_allow_compression,
        make_dummy_plugins: profile.bsa_make_dummy_plugins,
        make_overrides: profile.bsa_make_overrides,
        texture_resize: resize_options(&defaults.tex.resize)?,
    })
}

pub(crate) fn quick_task_operations(
    game: Game,
    task: QuickTask,
    remove_packed_files: bool,
    dry_run: bool,
) -> Result<JobOperations, String> {
    let profile = Profile::for_game(game);
    let mut operations = operations_from_profile(&profile)?;
    operations.dry_run = dry_run;
    match task {
        QuickTask::PrepareSkyrimAssets => {
            operations.archive = ArchiveJobOperation::None;
        }
        QuickTask::ExtractBsa => {
            operations.archive = ArchiveJobOperation::Extract;
            operations.assets.clear();
            operations.pack = false;
            operations.remove_packed_files = false;
            operations.make_dummy_plugins = false;
            operations.make_overrides = false;
        }
        QuickTask::CreateBsa => {
            operations.archive = ArchiveJobOperation::Create;
            operations.assets.clear();
            operations.pack = true;
            operations.remove_packed_files = remove_packed_files;
            operations.make_dummy_plugins = true;
            operations.make_overrides = false;
        }
    }
    Ok(operations)
}

pub(super) fn resize_summary(resize: &ResizeVariant) -> String {
    match resize.index {
        0 => "No resize".to_owned(),
        1 => {
            let ratio = resize.value.get("ratio").and_then(Value::as_u64);
            let min = resize.value.get("min");
            let width = min.and_then(|value| value.get("w")).and_then(Value::as_u64);
            let height = min.and_then(|value| value.get("h")).and_then(Value::as_u64);
            match (ratio, width, height) {
                (Some(ratio), Some(width), Some(height)) => {
                    format!("Resize by ratio {ratio}, minimum {width}×{height}")
                }
                _ => "Resize ratio settings are invalid".to_owned(),
            }
        }
        2 => {
            let width = resize.value.get("w").and_then(Value::as_u64);
            let height = resize.value.get("h").and_then(Value::as_u64);
            match (width, height) {
                (Some(width), Some(height)) => format!("Resize to {width}×{height}"),
                _ => "Resize dimensions are invalid".to_owned(),
            }
        }
        _ => format!("Unknown resize mode {}", resize.index),
    }
}

pub(crate) fn profile_defaults_for_gui(name: &str) -> Result<ProfileDefaults, String> {
    let settings = settings_from_file_checked(&settings_path())?;
    let (_, profile) = settings
        .profiles_
        .into_iter()
        .find(|(existing, _)| existing == name)
        .ok_or_else(|| format!("Profile not found: {name}"))?;
    Ok(ProfileDefaults {
        target_game: profile.target_game,
        operations: operations_from_profile(&profile)?,
        texture_resize: resize_options(&profile.base_per_file_settings.tex.resize)?,
        texture_resize_summary: resize_summary(&profile.base_per_file_settings.tex.resize),
    })
}

pub(crate) fn runtime_profile_for_job(
    name: &str,
    target_game: Game,
    operations: JobOperations,
) -> Result<RuntimeProfile, String> {
    let settings = settings_from_file_checked(&settings_path())?;
    let (_, mut profile) = settings
        .profiles_
        .into_iter()
        .find(|(existing, _)| existing == name)
        .ok_or_else(|| format!("Profile not found: {name}"))?;
    apply_profile_operations(&mut profile, target_game, &operations)?;
    profile.dry_run = operations.dry_run;
    let mut runtime = profile.into_runtime()?;
    runtime.optimization_mode = OptimizationMode::SingleMod;
    Ok(runtime)
}

pub(crate) fn runtime_profile_for_quick_task(
    target_game: Game,
    operations: JobOperations,
) -> Result<RuntimeProfile, String> {
    let mut profile = Profile::for_game(target_game);
    apply_profile_operations(&mut profile, target_game, &operations)?;
    profile.dry_run = operations.dry_run;
    let mut runtime = profile.into_runtime()?;
    runtime.optimization_mode = OptimizationMode::SingleMod;
    Ok(runtime)
}

pub(crate) fn save_profile_for_job(
    name: &str,
    source_name: &str,
    target_game: Game,
    operations: JobOperations,
) -> Result<Vec<String>, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Profile name cannot be empty.".to_owned());
    }
    let path = settings_path();
    let mut settings = settings_from_file_checked(&path)?;

    let index = if let Some(index) = settings
        .profiles_
        .iter()
        .position(|(existing, _)| existing == name)
    {
        index
    } else {
        let mut source = settings
            .profiles_
            .iter()
            .find(|(existing, _)| existing == source_name)
            .map(|(_, profile)| profile.clone())
            .unwrap_or_else(|| Profile::for_game(target_game));
        source.input_path.clear();
        source.optimization_mode = OptimizationMode::SingleMod;
        source.mods_blacklist.clear();
        settings.profiles_.push((name.to_owned(), source));
        settings.profiles_.len() - 1
    };

    apply_profile_operations(&mut settings.profiles_[index].1, target_game, &operations)?;
    settings.current_profile_index_ = index;
    settings.validate()?;
    settings.validate_profiles()?;

    write_settings_file(&path, &settings)?;

    Ok(settings
        .profiles_
        .into_iter()
        .map(|(profile_name, _)| profile_name)
        .collect())
}

pub(crate) fn delete_profile_for_gui(name: &str) -> Result<Vec<String>, String> {
    let path = settings_path();
    let mut settings = settings_from_file_checked(&path)?;
    if settings.profiles_.len() <= 1 {
        return Err("CAO must keep at least one profile.".to_owned());
    }
    let index = settings
        .profiles_
        .iter()
        .position(|(existing, _)| existing == name)
        .ok_or_else(|| format!("Profile not found: {name}"))?;
    settings.profiles_.remove(index);
    settings.current_profile_index_ = settings
        .current_profile_index_
        .min(settings.profiles_.len() - 1);
    settings.validate()?;
    settings.validate_profiles()?;
    write_settings_file(&path, &settings)?;
    Ok(settings
        .profiles_
        .into_iter()
        .map(|(profile_name, _)| profile_name)
        .collect())
}
