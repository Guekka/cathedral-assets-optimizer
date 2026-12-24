use slint::{ModelRc, SharedString, VecModel};

use crate::{
    manager,
    profile::{self, AssetOperation, FilePatternKind, FileRule, RuleMove},
};

use super::{
    DEFAULT_RULE_CONTEXT, MainWindow, RuleListEntry, resize_options_from_values,
    set_rule_resize_controls,
};

pub(super) fn rule_impact_summary(
    preview: &manager::JobPreview,
    selected: Option<usize>,
) -> String {
    let impacts = &preview.files.rule_impacts;
    let Some(default_index) = impacts.len().checked_sub(1) else {
        return "The file-rule impact preview is unavailable.".to_owned();
    };
    let index = selected.unwrap_or(default_index);
    let Some(impact) = impacts.get(index) else {
        return "The selected file rule is no longer available.".to_owned();
    };
    let shadowed = impact.matching_files.saturating_sub(impact.applied_files);
    let mut summary = if index == default_index {
        format!(
            "Default settings apply to {} file(s).",
            impact.applied_files
        )
    } else if impact.matching_files == 0 {
        "No files in the selected input match this rule.".to_owned()
    } else if impact.applied_files == 0 {
        format!(
            "This rule matches {} file(s), but earlier rules handle all of them.",
            impact.matching_files
        )
    } else {
        let mut summary = format!("This rule is used by {} file(s).", impact.applied_files);
        if shadowed > 0 {
            summary.push_str(&format!(
                " It also matches {shadowed} file(s) handled by earlier rules."
            ));
        }
        summary
    };
    if index != default_index
        && let Some(default) = impacts.get(default_index)
    {
        summary.push_str(&format!(
            "\nDefault settings apply to {} other file(s).",
            default.applied_files
        ));
    }
    if !impact.example_paths.is_empty() {
        summary.push_str(&format!("\nExamples: {}", impact.example_paths.join(", ")));
    }
    if !impact.overridden_example_paths.is_empty() {
        summary.push_str(&format!(
            "\nAlso matched but overridden: {}",
            impact.overridden_example_paths.join(", ")
        ));
    }
    summary
}

pub(super) fn selected_rule_index(window: &MainWindow) -> Option<usize> {
    let label = window.get_selected_rule().to_string();
    if label.is_empty() {
        None
    } else {
        rule_from_label(window.get_profile_name().as_str(), &label)
            .ok()
            .map(|(index, _)| index)
    }
}

pub(super) fn update_sample_rule_preview(window: &MainWindow, sample: &str) {
    if sample.trim().is_empty() {
        window.set_sample_result("Enter a relative path to preview rule matching.".into());
        return;
    }
    let profile = match profile::runtime_profile_for_name(window.get_profile_name().as_str()) {
        Ok((_, profile)) => profile,
        Err(error) => {
            window.set_sample_result(error.into());
            return;
        }
    };
    match manager::explain_rule_for_path(&profile, sample, selected_rule_index(window)) {
        Ok(explanation) => window.set_sample_result(explanation.into()),
        Err(error) => window.set_sample_result(error.into()),
    }
}

fn rule_label(index: usize, rule: &FileRule) -> String {
    let description = match rule.kind {
        FilePatternKind::FolderAndExtension => {
            let folder = if rule.folder.is_empty() {
                "Any folder".to_owned()
            } else {
                rule.folder.clone()
            };
            let extension = if rule.extension.is_empty() {
                "any extension".to_owned()
            } else {
                format!("*{}", rule.extension)
            };
            format!("{folder} · {extension}")
        }
        FilePatternKind::Glob => format!("glob · {}", rule.pattern),
        FilePatternKind::RegularExpression => format!("regex · {}", rule.pattern),
    };
    let label = if rule.name.is_empty() {
        description
    } else {
        format!("{} · {description}", rule.name)
    };
    format!("{:02}. {label}", index + 1)
}

fn set_rule_list(window: &MainWindow, rules: &[FileRule]) {
    let labels = rules
        .iter()
        .enumerate()
        .map(|(index, rule)| rule_label(index, rule))
        .collect::<Vec<_>>();
    let entries = labels
        .iter()
        .map(|label| RuleListEntry {
            key: label.as_str().into(),
            label: label.as_str().into(),
            count: "".into(),
        })
        .collect::<Vec<_>>();
    let mut contexts = vec![SharedString::from(DEFAULT_RULE_CONTEXT)];
    contexts.extend(labels.into_iter().map(SharedString::from));
    window.set_profile_rules(ModelRc::new(VecModel::from(entries)));
    window.set_rule_contexts(ModelRc::new(VecModel::from(contexts)));
    window.set_default_rule_count("".into());
}

pub(super) fn set_rule_list_with_impact(window: &MainWindow, preview: &manager::JobPreview) {
    let Ok(rules) = profile::file_rules_for_gui(window.get_profile_name().as_str()) else {
        return;
    };
    let entries = rules
        .iter()
        .enumerate()
        .map(|(index, rule)| {
            let label: SharedString = rule_label(index, rule).into();
            let count = preview
                .files
                .rule_impacts
                .get(index)
                .map_or_else(String::new, |impact| {
                    format!("{} file(s)", impact.applied_files)
                });
            RuleListEntry {
                key: label.clone(),
                label,
                count: count.into(),
            }
        })
        .collect::<Vec<_>>();
    let default_count = preview
        .files
        .rule_impacts
        .get(rules.len())
        .map_or_else(String::new, |impact| {
            format!("{} file(s)", impact.applied_files)
        });
    window.set_profile_rules(ModelRc::new(VecModel::from(entries)));
    window.set_default_rule_count(default_count.into());
}

pub(super) fn refresh_rules(window: &MainWindow) -> Result<Vec<FileRule>, String> {
    let profile_name = window.get_profile_name().to_string();
    let rules = profile::file_rules_for_gui(&profile_name)?;
    set_rule_list(window, &rules);
    Ok(rules)
}

fn rule_from_label(profile_name: &str, selected: &str) -> Result<(usize, FileRule), String> {
    let (ordinal, _) = selected
        .split_once(". ")
        .ok_or_else(|| "Select a file rule first.".to_owned())?;
    let index = ordinal
        .parse::<usize>()
        .map_err(|error| format!("Invalid selected rule number: {error}"))?;
    let zero_based = index
        .checked_sub(1)
        .ok_or_else(|| "Select a rule with a valid order number.".to_owned())?;
    let rules = profile::file_rules_for_gui(profile_name)?;
    let rule = rules
        .get(zero_based)
        .cloned()
        .ok_or_else(|| "Selected rule is no longer in this profile.".to_owned())?;
    if rule_label(zero_based, &rule) != selected {
        return Err("The selected rule changed. Select it again.".to_owned());
    }
    Ok((zero_based, rule))
}

pub(super) fn selected_rule(window: &MainWindow) -> Result<(usize, FileRule), String> {
    rule_from_label(
        window.get_profile_name().as_str(),
        window.get_selected_rule().as_str(),
    )
}

pub(super) fn select_rule(
    window: &MainWindow,
    index: usize,
    rule: &FileRule,
) -> Result<(), String> {
    let label = rule_label(index, rule);
    window.set_selected_rule(label.clone().into());
    window.set_rule_copy_source(label.clone().into());
    window.set_settings_context(label.into());
    window.set_rule_name(rule.name.as_str().into());
    window.set_rule_folder(rule.folder.as_str().into());
    window.set_rule_extension(rule.extension.as_str().into());
    window.set_rule_pattern(rule.pattern.as_str().into());
    window.set_rule_kind(
        match rule.kind {
            FilePatternKind::FolderAndExtension => "Folder + extension",
            FilePatternKind::Glob => "Glob",
            FilePatternKind::RegularExpression => "Regular expression",
        }
        .into(),
    );
    let details = profile::file_rule_options_for_gui(window.get_profile_name().as_str(), rule)?;
    let options = details.options;
    window.set_rule_pack(options.pack);
    window.set_rule_optimize_meshes(options.optimize_meshes);
    window.set_rule_optimize_textures(options.optimize_textures);
    window.set_rule_convert_animations(options.convert_animations);
    window.set_rule_compress_textures(options.compress_textures);
    window.set_rule_generate_mipmaps(options.generate_mipmaps);
    window.set_rule_rename_texture_references(options.rename_texture_references);
    window.set_rule_optimize_mesh_data(options.optimize_mesh_data);
    set_rule_resize_controls(window, options.texture_resize);
    window.set_rule_resize_summary(details.texture_resize_summary.into());
    Ok(())
}

fn rule_from_editor(window: &MainWindow) -> Result<FileRule, String> {
    let kind_label = window.get_rule_kind().to_string();
    let name = window.get_rule_name().to_string();
    match kind_label.as_str() {
        "Folder + extension" => profile::make_file_rule(
            FilePatternKind::FolderAndExtension,
            "",
            &name,
            window.get_rule_folder().as_str(),
            window.get_rule_extension().as_str(),
        ),
        "Glob" | "Regular expression" => {
            let pattern = window.get_rule_pattern().trim().to_owned();
            profile::make_file_rule(
                if kind_label == "Glob" {
                    FilePatternKind::Glob
                } else {
                    FilePatternKind::RegularExpression
                },
                &pattern,
                &name,
                "",
                "",
            )
        }
        _ => Err(format!("Unsupported file pattern editor: {kind_label}")),
    }
}

pub(super) fn add_rule(window: &MainWindow) -> Result<(), String> {
    let rule = rule_from_editor(window)?;
    let copy_source = window.get_rule_copy_source().to_string();
    let copy_from = if copy_source == DEFAULT_RULE_CONTEXT {
        None
    } else {
        Some(rule_from_label(window.get_profile_name().as_str(), &copy_source)?.1)
    };
    let rules = profile::add_file_rule_for_gui(
        window.get_profile_name().as_str(),
        rule,
        copy_from.as_ref(),
    )?;
    set_rule_list(window, &rules);
    if let Some((index, first)) = rules.iter().enumerate().next() {
        select_rule(window, index, first)?;
    }
    Ok(())
}

pub(super) fn edit_selected_rule(window: &MainWindow) -> Result<(), String> {
    let (_, old_rule) = selected_rule(window)?;
    let new_rule = rule_from_editor(window)?;
    let rules = profile::update_file_rule_for_gui(
        window.get_profile_name().as_str(),
        &old_rule,
        new_rule.clone(),
    )?;
    set_rule_list(window, &rules);
    if let Some((index, updated)) = rules
        .iter()
        .enumerate()
        .find(|(_, rule)| **rule == new_rule)
    {
        select_rule(window, index, updated)?;
    }
    Ok(())
}

pub(super) fn move_selected_rule(window: &MainWindow, direction: RuleMove) -> Result<(), String> {
    let (_, rule) = selected_rule(window)?;
    let rules =
        profile::move_file_rule_for_gui(window.get_profile_name().as_str(), &rule, direction)?;
    set_rule_list(window, &rules);
    if let Some((index, selected)) = rules.iter().enumerate().find(|(_, item)| *item == &rule) {
        select_rule(window, index, selected)?;
    }
    Ok(())
}

pub(super) fn delete_selected_rule(window: &MainWindow) -> Result<(), String> {
    let (_, rule) = selected_rule(window)?;
    let rules = profile::delete_file_rule_for_gui(window.get_profile_name().as_str(), &rule)?;
    set_rule_list(window, &rules);
    window.set_selected_rule("".into());
    show_selected_rule(window, DEFAULT_RULE_CONTEXT)?;
    window
        .set_status_message("Rule removed. The profile default remains the final fallback.".into());
    Ok(())
}

pub(super) fn show_selected_rule(window: &MainWindow, label: &str) -> Result<(), String> {
    if label == DEFAULT_RULE_CONTEXT {
        window.set_selected_rule("".into());
        window.set_rule_copy_source(DEFAULT_RULE_CONTEXT.into());
        window.set_settings_context(DEFAULT_RULE_CONTEXT.into());
        let defaults = profile::profile_defaults_for_gui(window.get_profile_name().as_str())?;
        window.set_rule_pack(defaults.operations.pack);
        window
            .set_rule_optimize_meshes(defaults.operations.assets.contains(&AssetOperation::Meshes));
        window.set_rule_optimize_textures(
            defaults
                .operations
                .assets
                .contains(&AssetOperation::Textures),
        );
        window.set_rule_convert_animations(
            defaults
                .operations
                .assets
                .contains(&AssetOperation::Animations),
        );
        window.set_rule_compress_textures(defaults.operations.compress_textures);
        window.set_rule_generate_mipmaps(defaults.operations.generate_mipmaps);
        window.set_rule_rename_texture_references(defaults.operations.rename_texture_references);
        window.set_rule_optimize_mesh_data(defaults.operations.optimize_mesh_data);
        set_rule_resize_controls(window, defaults.texture_resize);
        window.set_rule_resize_summary(defaults.texture_resize_summary.into());
        return Ok(());
    }
    let (index, rule) = rule_from_label(window.get_profile_name().as_str(), label)?;
    select_rule(window, index, &rule)
}

pub(super) fn save_selected_rule_options(window: &MainWindow) -> Result<(), String> {
    if window.get_selected_rule().is_empty() {
        return Ok(());
    }
    let (_, rule) = selected_rule(window)?;
    profile::update_file_rule_options_for_gui(
        window.get_profile_name().as_str(),
        &rule,
        profile::FileRuleOptions {
            pack: window.get_rule_pack(),
            optimize_meshes: window.get_rule_optimize_meshes(),
            optimize_textures: window.get_rule_optimize_textures(),
            convert_animations: window.get_rule_convert_animations(),
            compress_textures: window.get_rule_compress_textures(),
            generate_mipmaps: window.get_rule_generate_mipmaps(),
            rename_texture_references: window.get_rule_rename_texture_references(),
            optimize_mesh_data: window.get_rule_optimize_mesh_data(),
            texture_resize: resize_options_from_values(
                window.get_rule_resize_mode().as_str(),
                window.get_rule_resize_ratio(),
                window.get_rule_resize_width(),
                window.get_rule_resize_height(),
                window.get_rule_resize_min_enabled(),
                window.get_rule_resize_min_width(),
                window.get_rule_resize_min_height(),
            )?,
        },
    )
}
