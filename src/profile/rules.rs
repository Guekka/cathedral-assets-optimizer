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
        .map(|settings| FileRule {
            pattern: settings.pattern.pattern,
            kind: match settings.pattern.pattern_type {
                1 => FilePatternKind::RegularExpression,
                2 => FilePatternKind::FolderAndExtension,
                _ => FilePatternKind::Glob,
            },
            name: settings.pattern.name,
            folder: settings.pattern.folder.unwrap_or_default(),
            extension: settings.pattern.extension.unwrap_or_default(),
        })
        .collect())
}
