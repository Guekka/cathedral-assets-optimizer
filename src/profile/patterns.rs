use super::*;
use std::path::Path;

impl Pattern {
    pub(super) fn wildcard(pattern: &str) -> Self {
        Self {
            pattern: pattern.to_owned(),
            pattern_type: FilePatternKind::Glob,
            name: String::new(),
            folder: None,
            extension: None,
        }
    }

    pub(super) fn regex(pattern: &str) -> Self {
        Self {
            pattern: pattern.to_owned(),
            pattern_type: FilePatternKind::RegularExpression,
            name: String::new(),
            folder: None,
            extension: None,
        }
    }

    pub(super) fn simple_rule(folder: &str, extension: &str, name: &str) -> Result<Self, String> {
        let folder = normalize_rule_folder(folder)?;
        let extension = normalize_rule_extension(extension)?;
        if folder.is_empty() && extension.is_empty() {
            return Err("A folder-and-extension rule needs a folder or an extension.".to_owned());
        }
        Ok(Self {
            pattern: simple_rule_key(&folder, &extension),
            pattern_type: FilePatternKind::FolderAndExtension,
            name: name.trim().to_owned(),
            folder: Some(folder),
            extension: Some(extension),
        })
    }
}

fn normalize_rule_folder(folder: &str) -> Result<String, String> {
    let folder = folder.trim().replace('\\', "/");
    if folder
        .chars()
        .any(|character| matches!(character, '*' | '?' | '[' | ']'))
    {
        return Err("Folder paths cannot contain wildcard characters.".to_owned());
    }
    if folder.starts_with('/') || (folder.len() > 1 && folder.as_bytes()[1] == b':') {
        return Err("The folder must be relative to the input files.".to_owned());
    }
    let path = Path::new(&folder);
    let mut components = Vec::new();
    for component in path.components() {
        match component {
            std::path::Component::Normal(component) => {
                components.push(component.to_string_lossy().into_owned());
            }
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir | std::path::Component::RootDir => {
                return Err("The folder cannot go above the input files.".to_owned());
            }
            std::path::Component::Prefix(_) => {
                return Err("The folder must be relative to the input files.".to_owned());
            }
        }
    }
    Ok(components.join("/"))
}

fn normalize_rule_extension(extension: &str) -> Result<String, String> {
    let mut extension = extension.trim().to_owned();
    if extension.is_empty() {
        return Ok(extension);
    }
    if !extension.starts_with('.') {
        extension.insert(0, '.');
    }
    if extension.len() == 1
        || extension.chars().any(|character| {
            matches!(
                character,
                '/' | '\\' | '*' | '?' | '[' | ']' | ' ' | '\t' | '\r' | '\n'
            )
        })
    {
        return Err(
            "The extension must be a suffix without path or wildcard characters.".to_owned(),
        );
    }
    Ok(extension)
}

fn simple_rule_key(folder: &str, extension: &str) -> String {
    format!(
        "@simple-rule:{}:{folder}:{}:{extension}",
        folder.len(),
        extension.len()
    )
}
