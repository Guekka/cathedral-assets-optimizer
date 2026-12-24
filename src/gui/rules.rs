use slint::{ModelRc, SharedString, VecModel};

use crate::profile::{self, AssetOperation, FilePatternKind, FileRule};

use super::{DEFAULT_RULE_CONTEXT, MainWindow, RuleListEntry, set_rule_resize_controls};

fn rule_label(index: usize, rule: &FileRule) -> String {
    let pattern = match rule.kind {
        FilePatternKind::FolderAndExtension => format!("{} · *{}", rule.folder, rule.extension),
        FilePatternKind::Glob => format!("glob · {}", rule.pattern),
        FilePatternKind::RegularExpression => format!("regex · {}", rule.pattern),
    };
    format!(
        "{:02}. {}",
        index + 1,
        if rule.name.is_empty() {
            pattern
        } else {
            format!("{} · {pattern}", rule.name)
        }
    )
}

pub(super) fn refresh_rules(window: &MainWindow) -> Result<Vec<FileRule>, String> {
    let rules = profile::file_rules_for_gui(window.get_profile_name().as_str())?;
    let entries = rules
        .iter()
        .enumerate()
        .map(|(index, rule)| {
            let label: SharedString = rule_label(index, rule).into();
            RuleListEntry {
                key: label.clone(),
                label,
                count: "".into(),
            }
        })
        .collect::<Vec<_>>();
    let mut contexts = vec![SharedString::from(DEFAULT_RULE_CONTEXT)];
    contexts.extend(entries.iter().map(|entry| entry.label.clone()));
    window.set_profile_rules(ModelRc::new(VecModel::from(entries)));
    window.set_rule_contexts(ModelRc::new(VecModel::from(contexts)));
    window.set_default_rule_count("".into());
    Ok(rules)
}

pub(super) fn show_selected_rule(window: &MainWindow, _: &str) -> Result<(), String> {
    window.set_selected_rule("".into());
    window.set_rule_copy_source(DEFAULT_RULE_CONTEXT.into());
    window.set_settings_context(DEFAULT_RULE_CONTEXT.into());
    let defaults = profile::profile_defaults_for_gui(window.get_profile_name().as_str())?;
    window.set_rule_pack(defaults.operations.pack);
    window.set_rule_optimize_meshes(defaults.operations.assets.contains(&AssetOperation::Meshes));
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
    Ok(())
}
