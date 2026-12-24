use super::*;

pub(crate) fn file_rules_for_gui(profile_name: &str) -> Result<Vec<FileRule>, String> {
    let settings = settings_from_file_checked(&settings_path())?;
    let (_, profile) = settings
        .profiles_
        .into_iter()
        .find(|(existing, _)| existing == profile_name)
        .ok_or_else(|| format!("Profile not found: {profile_name}"))?;
    Ok(profile
        .per_file_settings
        .into_iter()
        .map(|rule| file_rule_from_pattern(rule.pattern))
        .collect())
}

fn file_rule_from_pattern(pattern: Pattern) -> FileRule {
    FileRule {
        pattern: pattern.pattern,
        kind: match pattern.pattern_type {
            2 => FilePatternKind::FolderAndExtension,
            1 => FilePatternKind::RegularExpression,
            _ => FilePatternKind::Glob,
        },
        name: pattern.name,
        folder: pattern.folder.unwrap_or_default(),
        extension: pattern.extension.unwrap_or_default(),
    }
}

fn pattern_from_file_rule(rule: &FileRule) -> Result<Pattern, String> {
    let name = rule.name.trim();
    match rule.kind {
        FilePatternKind::FolderAndExtension => {
            Pattern::simple_rule(&rule.folder, &rule.extension, name)
        }
        FilePatternKind::Glob => {
            let pattern = rule.pattern.trim();
            if pattern.is_empty() {
                return Err("A glob file rule cannot be empty.".to_owned());
            }
            let mut pattern = Pattern::wildcard(pattern);
            pattern.name = name.to_owned();
            Ok(pattern)
        }
        FilePatternKind::RegularExpression => {
            let pattern = rule.pattern.trim();
            if pattern.is_empty() {
                return Err("A regular-expression file rule cannot be empty.".to_owned());
            }
            let mut pattern = Pattern::regex(pattern);
            pattern.name = name.to_owned();
            Ok(pattern)
        }
    }
}

pub(crate) fn make_file_rule(
    kind: FilePatternKind,
    pattern: &str,
    name: &str,
    folder: &str,
    extension: &str,
) -> Result<FileRule, String> {
    let rule = FileRule {
        pattern: pattern.trim().to_owned(),
        kind,
        name: name.trim().to_owned(),
        folder: folder.trim().to_owned(),
        extension: extension.trim().to_owned(),
    };
    let pattern = pattern_from_file_rule(&rule)?;
    Ok(file_rule_from_pattern(pattern))
}

fn file_rule_options(settings: &PerFileSettings) -> Result<FileRuleOptions, String> {
    Ok(FileRuleOptions {
        pack: settings.pack,
        optimize_meshes: settings.nif_optimize > 0,
        optimize_textures: settings.tex_optimize > 0,
        convert_animations: settings.hkx_optimize > 0,
        compress_textures: settings.tex.compress,
        generate_mipmaps: settings.tex.mipmaps,
        rename_texture_references: settings.nif.rename_referenced_textures,
        optimize_mesh_data: settings.nif.optimize,
        texture_resize: resize_options(&settings.tex.resize)?,
    })
}

pub(crate) fn file_rule_options_for_gui(
    profile_name: &str,
    rule: &FileRule,
) -> Result<FileRuleDetails, String> {
    let settings = settings_from_file_checked(&settings_path())?;
    let (_, profile) = settings
        .profiles_
        .into_iter()
        .find(|(existing, _)| existing == profile_name)
        .ok_or_else(|| format!("Profile not found: {profile_name}"))?;
    let selected_type = pattern_type(rule.kind);
    let rule = profile
        .per_file_settings
        .iter()
        .find(|existing| {
            existing.pattern.pattern == rule.pattern
                && existing.pattern.pattern_type == selected_type
        })
        .ok_or_else(|| format!("Rule not found: {}", rule.pattern))?;
    Ok(FileRuleDetails {
        options: file_rule_options(rule)?,
        texture_resize_summary: resize_summary(&rule.tex.resize),
    })
}

fn update_rule_options(
    settings: &mut PerFileSettings,
    options: &FileRuleOptions,
) -> Result<(), String> {
    settings.pack = options.pack;
    settings.nif_optimize = if options.optimize_meshes { 2 } else { 0 };
    settings.tex_optimize = if options.optimize_textures { 2 } else { 0 };
    settings.hkx_optimize = if options.convert_animations { 2 } else { 0 };
    settings.tex.compress = options.compress_textures;
    settings.tex.mipmaps = options.generate_mipmaps;
    settings.nif.rename_referenced_textures = options.rename_texture_references;
    settings.nif.optimize = options.optimize_mesh_data;
    settings.tex.resize = resize_variant(options.texture_resize)?;
    Ok(())
}

pub(crate) fn update_file_rule_options_for_gui(
    profile_name: &str,
    rule: &FileRule,
    options: FileRuleOptions,
) -> Result<(), String> {
    let mut settings = settings_from_file_checked(&settings_path())?;
    let (_, profile) = settings
        .profiles_
        .iter_mut()
        .find(|(existing, _)| existing == profile_name)
        .ok_or_else(|| format!("Profile not found: {profile_name}"))?;
    let selected_type = pattern_type(rule.kind);
    let target = profile
        .per_file_settings
        .iter_mut()
        .find(|existing| {
            existing.pattern.pattern == rule.pattern
                && existing.pattern.pattern_type == selected_type
        })
        .ok_or_else(|| format!("Rule not found: {}", rule.pattern))?;
    update_rule_options(target, &options)?;
    save_rule_change(&settings)
}

fn pattern_type(kind: FilePatternKind) -> u8 {
    match kind {
        FilePatternKind::Glob => 0,
        FilePatternKind::RegularExpression => 1,
        FilePatternKind::FolderAndExtension => 2,
    }
}

pub(super) fn add_rule_to_profile_with_source(
    profile: &mut Profile,
    rule: FileRule,
    copy_from: Option<&FileRule>,
) -> Result<(), String> {
    let pattern = pattern_from_file_rule(&rule)?;
    if profile.per_file_settings.iter().any(|existing| {
        existing.pattern.pattern == pattern.pattern
            || (!pattern.name.is_empty() && existing.pattern.name == pattern.name)
    }) {
        return Err("This profile already contains that file rule or rule name.".to_owned());
    }

    let mut updated = profile.clone();
    let mut new_rule = if let Some(copy_from) = copy_from {
        updated
            .per_file_settings
            .iter()
            .find(|existing| existing.pattern.pattern == copy_from.pattern)
            .cloned()
            .ok_or_else(|| format!("Settings source no longer exists: {}", copy_from.pattern))?
    } else {
        updated.base_per_file_settings.clone()
    };
    new_rule.pattern = pattern;
    updated.per_file_settings.insert(0, new_rule);
    updated.validate()?;
    *profile = updated;
    Ok(())
}

#[cfg(test)]
pub(super) fn add_rule_to_profile(profile: &mut Profile, rule: FileRule) -> Result<(), String> {
    add_rule_to_profile_with_source(profile, rule, None)
}

pub(super) fn update_rule_in_profile(
    profile: &mut Profile,
    old_rule: &FileRule,
    new_rule: FileRule,
) -> Result<(), String> {
    let new_pattern = pattern_from_file_rule(&new_rule)?;
    let old_type = pattern_type(old_rule.kind);
    let mut updated = profile.clone();
    let index = updated
        .per_file_settings
        .iter()
        .position(|existing| {
            existing.pattern.pattern == old_rule.pattern
                && existing.pattern.pattern_type == old_type
        })
        .ok_or_else(|| format!("Rule not found: {}", old_rule.pattern))?;
    if updated
        .per_file_settings
        .iter()
        .enumerate()
        .any(|(other, existing)| {
            other != index
                && (existing.pattern.pattern == new_pattern.pattern
                    || (!new_pattern.name.is_empty() && existing.pattern.name == new_pattern.name))
        })
    {
        return Err("This profile already contains that file rule or rule name.".to_owned());
    }
    updated.per_file_settings[index].pattern = new_pattern;
    updated.validate()?;
    *profile = updated;
    Ok(())
}

pub(super) fn move_rule_in_profile(
    profile: &mut Profile,
    rule: &FileRule,
    direction: RuleMove,
) -> Result<(), String> {
    let selected_type = pattern_type(rule.kind);
    let mut updated = profile.clone();
    let index = updated
        .per_file_settings
        .iter()
        .position(|existing| {
            existing.pattern.pattern == rule.pattern
                && existing.pattern.pattern_type == selected_type
        })
        .ok_or_else(|| format!("Rule not found: {}", rule.pattern))?;
    let destination = match direction {
        RuleMove::Up => index.checked_sub(1),
        RuleMove::Down => (index + 1 < updated.per_file_settings.len()).then_some(index + 1),
    }
    .ok_or_else(|| "The rule is already at that end of the list.".to_owned())?;
    updated.per_file_settings.swap(index, destination);
    updated.validate()?;
    *profile = updated;
    Ok(())
}

pub(super) fn delete_rule_from_profile(
    profile: &mut Profile,
    rule: &FileRule,
) -> Result<(), String> {
    let selected_type = pattern_type(rule.kind);
    let mut updated = profile.clone();
    let index = updated
        .per_file_settings
        .iter()
        .position(|existing| {
            existing.pattern.pattern == rule.pattern
                && existing.pattern.pattern_type == selected_type
        })
        .ok_or_else(|| format!("Rule not found: {}", rule.pattern))?;
    updated.per_file_settings.remove(index);
    updated.validate()?;
    *profile = updated;
    Ok(())
}

pub(crate) fn add_file_rule_for_gui(
    profile_name: &str,
    rule: FileRule,
    copy_from: Option<&FileRule>,
) -> Result<Vec<FileRule>, String> {
    let mut settings = settings_from_file_checked(&settings_path())?;
    let (_, profile) = settings
        .profiles_
        .iter_mut()
        .find(|(existing, _)| existing == profile_name)
        .ok_or_else(|| format!("Profile not found: {profile_name}"))?;
    add_rule_to_profile_with_source(profile, rule, copy_from)?;
    save_rule_change(&settings)?;
    file_rules_for_gui(profile_name)
}

pub(crate) fn update_file_rule_for_gui(
    profile_name: &str,
    old_rule: &FileRule,
    new_rule: FileRule,
) -> Result<Vec<FileRule>, String> {
    let mut settings = settings_from_file_checked(&settings_path())?;
    let (_, profile) = settings
        .profiles_
        .iter_mut()
        .find(|(existing, _)| existing == profile_name)
        .ok_or_else(|| format!("Profile not found: {profile_name}"))?;
    update_rule_in_profile(profile, old_rule, new_rule)?;
    save_rule_change(&settings)?;
    file_rules_for_gui(profile_name)
}

pub(crate) fn move_file_rule_for_gui(
    profile_name: &str,
    rule: &FileRule,
    direction: RuleMove,
) -> Result<Vec<FileRule>, String> {
    let mut settings = settings_from_file_checked(&settings_path())?;
    let (_, profile) = settings
        .profiles_
        .iter_mut()
        .find(|(existing, _)| existing == profile_name)
        .ok_or_else(|| format!("Profile not found: {profile_name}"))?;
    move_rule_in_profile(profile, rule, direction)?;
    save_rule_change(&settings)?;
    file_rules_for_gui(profile_name)
}

pub(crate) fn delete_file_rule_for_gui(
    profile_name: &str,
    rule: &FileRule,
) -> Result<Vec<FileRule>, String> {
    let mut settings = settings_from_file_checked(&settings_path())?;
    let (_, profile) = settings
        .profiles_
        .iter_mut()
        .find(|(existing, _)| existing == profile_name)
        .ok_or_else(|| format!("Profile not found: {profile_name}"))?;
    delete_rule_from_profile(profile, rule)?;
    save_rule_change(&settings)?;
    file_rules_for_gui(profile_name)
}
