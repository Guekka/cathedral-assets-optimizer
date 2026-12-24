use super::*;

use super::settings::edit_settings;
use crate::{
    OptimizationLevel, RuntimeMeshSettings, RuntimePerFileSettings, RuntimeProfile,
    RuntimeTextureSettings,
};

impl TextureSettings {
    pub(super) fn for_game(game: Game) -> Self {
        Self {
            game,
            compress: game.compress_by_default(),
            resize: ResizeVariant::None,
            mipmaps: true,
            landscape_textures: Vec::new(),
        }
    }

    pub(super) fn into_runtime(self) -> Result<RuntimeTextureSettings, String> {
        let resize = match self.resize {
            ResizeVariant::None => bethutil::texture::optimize::ResizeSpec::None,
            ResizeVariant::Ratio {
                ratio,
                min_width,
                min_height,
            } => bethutil::texture::optimize::ResizeSpec::Ratio(
                bethutil::texture::dimension::ResizeRatio {
                    ratio,
                    min: bethutil::texture::dimension::Dimension {
                        w: min_width as usize,
                        h: min_height as usize,
                    },
                },
            ),
            ResizeVariant::Target { width, height } => {
                bethutil::texture::optimize::ResizeSpec::Target(
                    bethutil::texture::dimension::Dimension {
                        w: width as usize,
                        h: height as usize,
                    },
                )
            }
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

pub(super) fn resize_options(resize: &ResizeVariant) -> Result<TextureResizeOptions, String> {
    Ok(match resize {
        ResizeVariant::None => TextureResizeOptions::default(),
        ResizeVariant::Ratio {
            ratio,
            min_width,
            min_height,
        } => TextureResizeOptions {
            mode: 1,
            ratio: *ratio,
            min_width: *min_width,
            min_height: *min_height,
            ..TextureResizeOptions::default()
        },
        ResizeVariant::Target { width, height } => TextureResizeOptions {
            mode: 2,
            width: *width,
            height: *height,
            ..TextureResizeOptions::default()
        },
    })
}

pub(super) fn resize_variant(options: TextureResizeOptions) -> Result<ResizeVariant, String> {
    match options.mode {
        0 => Ok(ResizeVariant::None),
        1 if options.ratio > 0 => Ok(ResizeVariant::Ratio {
            ratio: options.ratio,
            min_width: options.min_width,
            min_height: options.min_height,
        }),
        1 => Err("resize ratio must be greater than zero".to_owned()),
        2 if options.width > 0 && options.height > 0 => Ok(ResizeVariant::Target {
            width: options.width,
            height: options.height,
        }),
        2 => Err("fixed resize width and height must be greater than zero".to_owned()),
        mode => Err(format!("unknown texture resize mode: {mode}")),
    }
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
            tex_optimize: OptimizationLevel::Optimize,
            tex: TextureSettings::for_game(game),
            nif_optimize: OptimizationLevel::Optimize,
            nif: NifSettings {
                target_game: game,
                rename_referenced_textures: true,
                optimize: false,
                headpart_meshes: Vec::new(),
            },
            hkx_optimize: OptimizationLevel::Optimize,
            hkx_target: game,
            pattern: Pattern::wildcard("*"),
        }
    }

    pub(super) fn into_runtime(self) -> Result<RuntimePerFileSettings, String> {
        let pattern_type = self.pattern.pattern_type;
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
            tex_optimize: self.tex_optimize,
            tex: self.tex.into_runtime()?,
            nif_optimize: self.nif_optimize,
            nif: self.nif.into_runtime(),
            hkx_optimize: self.hkx_optimize,
            hkx_target: self.hkx_target.into(),
        })
    }
}

impl Profile {
    pub(super) fn for_game(game: Game) -> Self {
        let mut profile = Self {
            bsa_operation: ArchiveJobOperation::None,
            bsa_make_dummy_plugins: true,
            bsa_remove_files: true,
            bsa_allow_compression: true,
            bsa_make_overrides: false,
            bsa_max_size_mb: 0,
            target_game: game,
            base_per_file_settings: PerFileSettings::for_game(game),
            per_file_settings: Vec::new(),
        };

        if game == Game::Fnv {
            profile.bsa_allow_compression = false;
            profile.bsa_make_overrides = true;
            profile.base_per_file_settings.pack = false;

            let mut lod_atlases = PerFileSettings::for_game(game);
            lod_atlases.pattern = Pattern::wildcard("textures/landscape/lod/*.dds");
            lod_atlases.tex_optimize = OptimizationLevel::Disabled;

            let mut lod_textures = PerFileSettings::for_game(game);
            lod_textures.pattern = Pattern::regex(r".*lod(_[nsdgpe])?\.dds");
            lod_textures.tex_optimize = OptimizationLevel::Disabled;

            let mut ui_textures = PerFileSettings::for_game(game);
            ui_textures.pattern = Pattern::regex(r"textures/interface/.*\.dds");
            ui_textures.tex_optimize = OptimizationLevel::Disabled;

            let mut dds = PerFileSettings::for_game(game);
            dds.pattern = Pattern::wildcard("*.dds");
            dds.tex.compress = true;
            dds.tex.resize = ResizeVariant::Target {
                width: 2048,
                height: 2048,
            };

            let mut tga = PerFileSettings::for_game(game);
            tga.pattern = Pattern::wildcard("*.tga");
            tga.tex_optimize = OptimizationLevel::Disabled;

            let mut meshes = PerFileSettings::for_game(game);
            meshes.pattern = Pattern::wildcard("*.nif");
            meshes.nif_optimize = OptimizationLevel::Disabled;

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

    pub(super) fn into_runtime(
        self,
        optimization_mode: OptimizationMode,
        dry_run: bool,
    ) -> Result<RuntimeProfile, String> {
        let mut per_file_settings = self
            .per_file_settings
            .into_iter()
            .map(PerFileSettings::into_runtime)
            .collect::<Result<Vec<_>, _>>()?;
        per_file_settings.push(self.base_per_file_settings.into_runtime()?);

        Ok(RuntimeProfile {
            optimization_mode,
            bsa_operation: self.bsa_operation,
            bsa_make_dummy_plugins: self.bsa_make_dummy_plugins,
            bsa_remove_files: self.bsa_remove_files,
            bsa_allow_compression: self.bsa_allow_compression,
            bsa_make_overrides: self.bsa_make_overrides,
            bsa_max_size_mb: self.bsa_max_size_mb,
            dry_run,
            target_game: self.target_game.into(),
            per_file_settings,
        })
    }

    pub(super) fn validate(&self) -> Result<(), String> {
        self.base_per_file_settings.tex.resize.validate()?;
        for settings in &self.per_file_settings {
            settings.tex.resize.validate()?;
        }
        let runtime = self
            .clone()
            .into_runtime(OptimizationMode::SingleMod, false)?;
        crate::manager::validate_profile_rules(runtime.per_file_settings)
    }
}

pub(super) fn set_operation(enabled: bool, value: &mut OptimizationLevel) {
    if enabled {
        if *value == OptimizationLevel::Disabled {
            *value = OptimizationLevel::Optimize;
        }
    } else {
        *value = OptimizationLevel::Disabled;
    }
}

pub(super) fn update_profile_game(profile: &mut Profile, game: Game) {
    profile.target_game = game;
    for settings in std::iter::once(&mut profile.base_per_file_settings)
        .chain(profile.per_file_settings.iter_mut())
    {
        settings.tex.game = game;
        settings.nif.target_game = game;
        settings.hkx_target = game;
    }
}

pub(super) fn apply_profile_operations(
    profile: &mut Profile,
    game: Game,
    operations: &JobOperations,
) -> Result<(), String> {
    update_profile_game(profile, game);
    profile.bsa_operation = operations.archive;
    profile.bsa_remove_files = operations.remove_packed_files;
    profile.bsa_allow_compression = operations.compress_archives;
    profile.bsa_make_dummy_plugins = operations.make_dummy_plugins;
    profile.bsa_make_overrides = operations.make_overrides;
    profile.bsa_max_size_mb = operations.bsa_max_size_mb;

    let defaults = &mut profile.base_per_file_settings;
    set_operation(
        operations.assets.contains(&AssetOperation::Meshes),
        &mut defaults.nif_optimize,
    );
    set_operation(
        operations.assets.contains(&AssetOperation::Textures),
        &mut defaults.tex_optimize,
    );
    set_operation(
        operations.assets.contains(&AssetOperation::Animations),
        &mut defaults.hkx_optimize,
    );
    defaults.pack = operations.pack;
    defaults.tex.compress = operations.compress_textures;
    defaults.tex.mipmaps = operations.generate_mipmaps;
    defaults.nif.rename_referenced_textures = operations.rename_texture_references;
    defaults.nif.optimize = operations.optimize_mesh_data;
    defaults.tex.resize = resize_variant(operations.texture_resize)?;

    Ok(())
}

pub(super) fn operations_from_profile(profile: &Profile) -> Result<JobOperations, String> {
    let defaults = &profile.base_per_file_settings;
    let mut assets = BTreeSet::new();
    if defaults.nif_optimize.enabled() {
        assets.insert(AssetOperation::Meshes);
    }
    if defaults.tex_optimize.enabled() {
        assets.insert(AssetOperation::Textures);
    }
    if defaults.hkx_optimize.enabled() {
        assets.insert(AssetOperation::Animations);
    }
    Ok(JobOperations {
        assets,
        archive: profile.bsa_operation,
        bsa_max_size_mb: profile.bsa_max_size_mb,
        dry_run: false,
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
    match resize {
        ResizeVariant::None => "No resize".to_owned(),
        ResizeVariant::Ratio {
            ratio,
            min_width,
            min_height,
        } => format!("Resize by ratio {ratio}, minimum {min_width}×{min_height}"),
        ResizeVariant::Target { width, height } => format!("Resize to {width}×{height}"),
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
    profile.into_runtime(OptimizationMode::SingleMod, operations.dry_run)
}

pub(crate) fn runtime_profile_for_quick_task(
    target_game: Game,
    operations: JobOperations,
) -> Result<RuntimeProfile, String> {
    let mut profile = Profile::for_game(target_game);
    apply_profile_operations(&mut profile, target_game, &operations)?;
    profile.into_runtime(OptimizationMode::SingleMod, operations.dry_run)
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
    edit_settings(|settings| {
        let index = if let Some(index) = settings
            .profiles_
            .iter()
            .position(|(existing, _)| existing == name)
        {
            index
        } else {
            let source = settings
                .profiles_
                .iter()
                .find(|(existing, _)| existing == source_name)
                .map(|(_, profile)| profile.clone())
                .unwrap_or_else(|| Profile::for_game(target_game));
            settings.profiles_.push((name.to_owned(), source));
            settings.profiles_.len() - 1
        };
        apply_profile_operations(&mut settings.profiles_[index].1, target_game, &operations)?;
        settings.current_profile_index_ = index;
        Ok(settings
            .profiles_
            .iter()
            .map(|(profile_name, _)| profile_name.clone())
            .collect())
    })
}

pub(crate) fn delete_profile_for_gui(name: &str) -> Result<Vec<String>, String> {
    edit_settings(|settings| {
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
        Ok(settings
            .profiles_
            .iter()
            .map(|(profile_name, _)| profile_name.clone())
            .collect())
    })
}
