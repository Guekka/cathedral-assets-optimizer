use super::*;

struct PreviewAccumulator<'a> {
    rules: &'a [CompiledRule],
    files: &'a mut FilePreview,
    processing: &'a mut ProcessingPreview,
}

fn record_asset_preview(
    display_path: String,
    relative_path: &Path,
    source: FileSource,
    content: Option<&[u8]>,
    pack_selection: Option<PackSelection>,
    accumulator: &mut PreviewAccumulator<'_>,
) {
    record_rule_impact(
        accumulator.rules,
        relative_path,
        &mut accumulator.files.rule_impacts,
    );
    let Some(rule_index) = resolved_rule_index(accumulator.rules, relative_path) else {
        accumulator.processing.issues.push(PreviewIssue {
            path: Some(display_path.clone()),
            message: "no file rule or default settings are available".to_owned(),
        });
        return;
    };
    let rule = rule_explanation(accumulator.rules, rule_index);
    let settings = &accumulator.rules[rule_index].settings;
    let kind = crate::guess_file_type(&path_bytes(relative_path));
    let handling = if let Some(kind) = kind {
        match kind {
            crate::AssetKind::Mesh => accumulator.files.mesh_files += 1,
            crate::AssetKind::Texture => accumulator.files.texture_files += 1,
            crate::AssetKind::Animation => accumulator.files.animation_files += 1,
        }
        match content
            .ok_or_else(|| "asset content was not loaded for preview".to_owned())
            .and_then(|content| process_asset(relative_path, content, settings, true))
        {
            Ok(AssetResult::Skipped) => {
                accumulator.processing.skipped_assets += 1;
                AssetHandling::Disabled
            }
            Ok(AssetResult::NoWork) => {
                accumulator.processing.skipped_assets += 1;
                AssetHandling::NoWork
            }
            Ok(AssetResult::Planned { kind, description }) => {
                accumulator.files.enabled_assets += 1;
                accumulator.processing.planned_actions += 1;
                if accumulator.processing.actions.len() < 128 {
                    let action_kind = match kind {
                        crate::AssetKind::Mesh => PlannedActionKind::OptimizeMesh,
                        crate::AssetKind::Texture => PlannedActionKind::OptimizeTexture,
                        crate::AssetKind::Animation => PlannedActionKind::ConvertAnimation,
                    };
                    accumulator.processing.actions.push(PlannedAction {
                        kind: action_kind,
                        path: display_path.clone(),
                        details: description.clone(),
                        rule: Some(rule.clone()),
                    });
                }
                AssetHandling::Planned(description)
            }
            Ok(AssetResult::Processed { .. }) => {
                accumulator.processing.issues.push(PreviewIssue {
                    path: Some(display_path.clone()),
                    message: "the backend returned output during a read-only preview".to_owned(),
                });
                AssetHandling::Error("unexpected write result during preview".to_owned())
            }
            Err(error) => {
                accumulator.processing.issues.push(PreviewIssue {
                    path: Some(display_path.clone()),
                    message: error.clone(),
                });
                AssetHandling::Error(error)
            }
        }
    } else {
        AssetHandling::Unsupported
    };

    if accumulator.files.examples.len() < 12 {
        accumulator.files.examples.push(FilePreviewEntry {
            path: display_path,
            kind,
            source,
            rule,
            handling,
            pack_selection,
        });
    }
}

#[cfg(test)]
pub(super) fn preview_job(
    inputs: &[PathBuf],
    profile: &RuntimeProfile,
    quick_task: Option<QuickTask>,
) -> Result<JobPreview, String> {
    preview_job_with_progress(inputs, profile, quick_task, |_| {})
}

pub(super) fn preview_job_with_progress(
    inputs: &[PathBuf],
    profile: &RuntimeProfile,
    _quick_task: Option<QuickTask>,
    mut on_progress: impl FnMut(PreviewProgress),
) -> Result<JobPreview, String> {
    if inputs.is_empty() {
        return Err("Choose at least one mod folder before previewing.".to_owned());
    }
    let game = crate::game_from_code(profile.target_game)
        .ok_or_else(|| format!("unknown target game: {}", profile.target_game))?;
    let bsa_settings = bsa_settings_for_profile(game, profile);
    let rules = compile_rules(profile.per_file_settings.clone())?;
    if rules.is_empty() {
        return Err("CAO run config must include a base per-file rule".to_owned());
    }

    let mut preview = JobPreview::default();
    preview
        .files
        .rule_impacts
        .resize_with(rules.len(), RuleImpact::default);
    for (mod_index, root) in inputs.iter().enumerate() {
        if !root.is_dir() {
            return Err(format!("Input folder does not exist: {}", root.display()));
        }
        let mod_path = root.display().to_string();
        on_progress(PreviewProgress {
            mod_index: mod_index + 1,
            mod_count: inputs.len(),
            current: 0,
            total: 0,
            mod_path: mod_path.clone(),
            path: mod_path.clone(),
        });
        preview.files.included_mods.push(root.display().to_string());
        let pack_preview = if profile.bsa_operation == 1 {
            Some(
                bethutil::bsa::preview(&pack_settings(root, profile, &bsa_settings, &rules))
                    .map_err(|error| {
                        format!(
                            "failed to preview archive creation in {}: {error}",
                            root.display()
                        )
                    })?,
            )
        } else {
            None
        };
        let selected_pack_paths = pack_preview.as_ref().map(|pack_preview| {
            pack_preview
                .standard_files
                .iter()
                .chain(&pack_preview.texture_files)
                .cloned()
                .collect::<std::collections::HashSet<_>>()
        });
        let archives_to_extract = if profile.bsa_operation == 2 {
            list_archives(root, &bsa_settings)
                .into_iter()
                .collect::<std::collections::HashSet<_>>()
        } else {
            std::collections::HashSet::new()
        };
        let mut paths = Vec::new();
        collect_files(root, &mut paths)
            .map_err(|error| format!("failed to scan {}: {error}", root.display()))?;
        let total_paths = paths.len();
        on_progress(PreviewProgress {
            mod_index: mod_index + 1,
            mod_count: inputs.len(),
            current: 0,
            total: total_paths,
            mod_path: mod_path.clone(),
            path: mod_path.clone(),
        });
        let mut existing_extraction_skips = 0;

        for (path_index, path) in paths.into_iter().enumerate() {
            let current = path_index + 1;
            if current == 1 || current == total_paths || current % 64 == 0 {
                on_progress(PreviewProgress {
                    mod_index: mod_index + 1,
                    mod_count: inputs.len(),
                    current,
                    total: total_paths,
                    mod_path: mod_path.clone(),
                    path: path.display().to_string(),
                });
            }
            preview.files.total_files += 1;
            if is_archive(&path, &bsa_settings) {
                preview.files.archive_count += 1;
                let extracting = archives_to_extract.contains(&path);
                let metadata = fs::metadata(&path).map_err(|error| {
                    format!("failed to inspect archive {}: {error}", path.display())
                })?;
                if !extracting && metadata.len() > bsa_settings.max_size {
                    let mut bad_name = path.file_name().unwrap_or_default().to_os_string();
                    bad_name.push(".caobad");
                    let bad_path = path.with_file_name(bad_name);
                    preview.processing.planned_actions += 1;
                    if preview.processing.actions.len() < 128 {
                        preview.processing.actions.push(PlannedAction {
                            kind: PlannedActionKind::RenameOversizeArchive,
                            path: path.display().to_string(),
                            details: format!("rename to {}", bad_path.display()),
                            rule: None,
                        });
                    }
                    preview.processing.side_effects.push(SideEffect {
                        kind: SideEffectKind::RenameOversizeArchives,
                        count: Some(1),
                    });
                    continue;
                }
                let archive = match Archive::open(&path) {
                    Ok(archive) => archive,
                    Err(error) => {
                        preview.processing.issues.push(PreviewIssue {
                            path: Some(path.display().to_string()),
                            message: format!("failed to read archive: {error}"),
                        });
                        continue;
                    }
                };
                if extracting {
                    let unpack_plan = bethutil::bsa::preview_unpack(&UnpackSettings {
                        archive_path: path.clone(),
                        extract_to_dir: None,
                        remove_archive: true,
                        overwrite_existing: false,
                    });
                    let skipped_existing = match unpack_plan {
                        Ok(unpack_plan) => unpack_plan.skipped_existing.len(),
                        Err(error) => {
                            preview.processing.issues.push(PreviewIssue {
                                path: Some(path.display().to_string()),
                                message: format!("failed to preview extraction: {error}"),
                            });
                            0
                        }
                    };
                    existing_extraction_skips += skipped_existing;
                    preview.processing.planned_actions += 1;
                    if preview.processing.actions.len() < 128 {
                        preview.processing.actions.push(PlannedAction {
                            kind: PlannedActionKind::ExtractArchive,
                            path: path.display().to_string(),
                            details: format!(
                                "extract {} member(s); preserve {} existing file(s); remove source after success",
                                archive.entries().len(),
                                skipped_existing
                            ),
                            rule: None,
                        });
                    }
                } else if archive.version() != bsa_settings.version {
                    preview.processing.planned_actions += 1;
                    if preview.processing.actions.len() < 128 {
                        preview.processing.actions.push(PlannedAction {
                            kind: PlannedActionKind::ConvertArchiveVersion,
                            path: path.display().to_string(),
                            details: format!(
                                "convert archive format from {:?} to {:?}",
                                archive.version(),
                                bsa_settings.version
                            ),
                            rule: None,
                        });
                    }
                    let mut converted_path = path.clone();
                    converted_path.set_extension(bsa_settings.extension.trim_start_matches('.'));
                    if converted_path != path {
                        preview.processing.side_effects.push(SideEffect {
                            kind: SideEffectKind::RemoveConvertedSourceArchives,
                            count: Some(1),
                        });
                    }
                }
                for entry in archive.entries() {
                    preview.files.archive_members += 1;
                    let relative =
                        PathBuf::from(String::from_utf8_lossy(entry.path()).replace('\\', "/"));
                    let member_content = match entry.file().contents() {
                        Ok(contents) => contents,
                        Err(error) => {
                            preview.processing.issues.push(PreviewIssue {
                                path: Some(format!("{}::{}", path.display(), relative.display())),
                                message: format!("failed to read archive member: {error}"),
                            });
                            continue;
                        }
                    };
                    let display_path = if extracting {
                        format!("{} → {}", path.display(), relative.display())
                    } else {
                        format!("{}::{}", path.display(), relative.display())
                    };
                    record_asset_preview(
                        display_path,
                        &relative,
                        FileSource::ArchiveMember,
                        Some(&member_content),
                        None,
                        &mut PreviewAccumulator {
                            rules: &rules,
                            files: &mut preview.files,
                            processing: &mut preview.processing,
                        },
                    );
                }
                continue;
            }

            let relative = relative_path(root, &path);
            let content = if crate::guess_file_type(&path_bytes(&relative)).is_some() {
                match fs::read(&path) {
                    Ok(content) => Some(content),
                    Err(error) => {
                        preview.processing.issues.push(PreviewIssue {
                            path: Some(relative.display().to_string()),
                            message: format!("failed to read file: {error}"),
                        });
                        None
                    }
                }
            } else {
                None
            };
            let pack_selection = selected_pack_paths.as_ref().map(|paths| {
                if paths.contains(&relative) {
                    PackSelection::Selected
                } else {
                    PackSelection::NotSelected
                }
            });
            record_asset_preview(
                relative.display().to_string(),
                &relative,
                FileSource::LooseFile,
                content.as_deref(),
                pack_selection,
                &mut PreviewAccumulator {
                    rules: &rules,
                    files: &mut preview.files,
                    processing: &mut preview.processing,
                },
            );
        }

        if profile.bsa_operation == 1 {
            let pack_preview = pack_preview
                .as_ref()
                .expect("pack preview exists for archive creation jobs");
            let standard_count = pack_preview.standard_files.len();
            let texture_count = pack_preview.texture_files.len();
            let packed_count = standard_count + texture_count;
            let mut archive_count = 0;
            for (file_count, kind) in [
                (standard_count, bethutil::bsa::ArchiveType::Standard),
                (texture_count, bethutil::bsa::ArchiveType::Textures),
            ] {
                if file_count == 0 {
                    continue;
                }
                let output = find_archive_name(root, &bsa_settings, kind)
                    .ok_or_else(|| "no unique archive name is available".to_owned())?;
                archive_count += 1;
                preview.processing.planned_actions += 1;
                if preview.processing.actions.len() < 128 {
                    preview.processing.actions.push(PlannedAction {
                        kind: PlannedActionKind::CreateArchive,
                        path: output.display().to_string(),
                        details: format!("pack {file_count} selected loose file(s)"),
                        rule: None,
                    });
                }
            }
            if archive_count > 0 {
                preview.processing.side_effects.push(SideEffect {
                    kind: SideEffectKind::CreateArchives,
                    count: Some(archive_count),
                });
                if profile.bsa_remove_files {
                    preview.processing.side_effects.push(SideEffect {
                        kind: SideEffectKind::RemovePackedLooseFiles,
                        count: Some(packed_count),
                    });
                }
                if profile.bsa_make_overrides {
                    preview.processing.side_effects.push(SideEffect {
                        kind: SideEffectKind::CreateOverrideMarkers,
                        count: Some(archive_count),
                    });
                }
            }
            if profile.bsa_make_dummy_plugins {
                preview.processing.side_effects.push(SideEffect {
                    kind: SideEffectKind::CreateDummyPlugin,
                    count: None,
                });
            }
        }

        if profile.bsa_operation == 2 && !archives_to_extract.is_empty() {
            preview.processing.side_effects.push(SideEffect {
                kind: SideEffectKind::RemoveExtractedArchives,
                count: Some(archives_to_extract.len()),
            });
            if existing_extraction_skips > 0 {
                preview.processing.side_effects.push(SideEffect {
                    kind: SideEffectKind::PreserveExistingFiles,
                    count: Some(existing_extraction_skips),
                });
            }
        }
    }

    if preview.files.enabled_assets > 0 {
        preview.processing.side_effects.push(SideEffect {
            kind: SideEffectKind::ModifyAssetsInPlace,
            count: Some(preview.files.enabled_assets),
        });
    }
    Ok(preview)
}
