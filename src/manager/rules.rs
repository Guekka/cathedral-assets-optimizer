use super::*;

fn wildcard_regex(pattern: &str) -> String {
    let mut result = String::from("^(?:");
    let mut chars = pattern.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '*' => result.push_str(".*"),
            '?' => result.push('.'),
            '[' => {
                result.push('[');
                if matches!(chars.peek(), Some('!')) {
                    result.push('^');
                    chars.next();
                } else if matches!(chars.peek(), Some('^')) {
                    result.push('\\');
                }
                let mut closed = false;
                for member in chars.by_ref() {
                    result.push(member);
                    if member == ']' {
                        closed = true;
                        break;
                    }
                }
                if !closed {
                    result.push(']');
                }
            }
            _ => result.push_str(&regex::escape(&character.to_string())),
        }
    }
    result.push_str(")$");
    result
}

pub(super) fn compile_rules(
    settings: Vec<RuntimePerFileSettings>,
) -> Result<Vec<CompiledRule>, String> {
    settings
        .into_iter()
        .map(|settings| {
            let pattern = match settings.pattern_type {
                FilePatternKind::Glob => wildcard_regex(&settings.pattern),
                FilePatternKind::RegularExpression => format!("^(?:{})$", settings.pattern),
                FilePatternKind::FolderAndExtension => {
                    let folder = if settings.simple_folder.is_empty() {
                        "(?:.*/)?".to_owned()
                    } else {
                        format!(
                            "(?:.*/)?{}/(?:.*?/)?",
                            regex::escape(&settings.simple_folder)
                        )
                    };
                    let extension = if settings.simple_extension.is_empty() {
                        "[^/]+$".to_owned()
                    } else {
                        format!("[^/]*{}$", regex::escape(&settings.simple_extension))
                    };
                    format!("^{folder}{extension}")
                }
            };
            let regex = RegexBuilder::new(&pattern)
                .case_insensitive(true)
                .build()
                .map_err(|error| format!("invalid file pattern {}: {error}", settings.pattern))?;
            Ok(CompiledRule {
                settings,
                pattern: regex,
            })
        })
        .collect()
}

pub(super) fn validate_profile_rules(settings: Vec<RuntimePerFileSettings>) -> Result<(), String> {
    compile_rules(settings).map(|_| ())
}

fn canonical_path(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "/")
        .trim_matches(|character: char| character.is_whitespace() || character == '\0')
        .to_lowercase()
}

fn rule_index_for(rules: &[CompiledRule], path: &Path) -> Option<usize> {
    let path = canonical_path(path);
    rules.iter().position(|rule| rule.pattern.is_match(&path))
}

pub(super) fn settings_for<'a>(
    rules: &'a [CompiledRule],
    path: &Path,
) -> Option<&'a RuntimePerFileSettings> {
    rule_index_for(rules, path)
        .and_then(|index| rules.get(index))
        .or_else(|| rules.last())
        .map(|rule| &rule.settings)
}

pub(super) fn resolved_rule_index(rules: &[CompiledRule], path: &Path) -> Option<usize> {
    rule_index_for(rules, path).or_else(|| rules.len().checked_sub(1))
}

pub(super) fn record_rule_impact(rules: &[CompiledRule], path: &Path, impacts: &mut [RuleImpact]) {
    let path_text = path.to_string_lossy().replace('\\', "/");
    let normalized = canonical_path(path);
    let mut first_match = None;

    for (index, rule) in rules.iter().enumerate() {
        if !rule.pattern.is_match(&normalized) {
            continue;
        }

        let Some(impact) = impacts.get_mut(index) else {
            continue;
        };
        impact.matching_files += 1;
        if first_match.is_none() {
            first_match = Some(index);
        } else if impact.overridden_example_paths.len() < 3 {
            impact.overridden_example_paths.push(path_text.clone());
        }
    }

    if let Some(index) = first_match.or_else(|| rules.len().checked_sub(1))
        && let Some(impact) = impacts.get_mut(index)
    {
        impact.applied_files += 1;
        if impact.example_paths.len() < 3 {
            impact.example_paths.push(path_text);
        }
    }
}

pub(super) fn rule_explanation(rules: &[CompiledRule], index: usize) -> RuleExplanation {
    let rule = &rules[index].settings;
    let (syntax, expression) = match rule.pattern_type {
        FilePatternKind::Glob => (PatternSyntax::Glob, rule.pattern.clone()),
        FilePatternKind::RegularExpression => {
            (PatternSyntax::RegularExpression, rule.pattern.clone())
        }
        FilePatternKind::FolderAndExtension => {
            let folder = if rule.simple_folder.is_empty() {
                "any folder".to_owned()
            } else {
                format!("folder {}", rule.simple_folder)
            };
            let extension = if rule.simple_extension.is_empty() {
                "any extension".to_owned()
            } else {
                format!("*{}", rule.simple_extension)
            };
            (
                PatternSyntax::FolderAndExtension,
                format!("{folder}, {extension}"),
            )
        }
    };
    let expression = if rule.rule_name.is_empty() {
        expression
    } else {
        format!("{} ({expression})", rule.rule_name)
    };
    RuleExplanation {
        number: (index + 1 != rules.len()).then_some(index + 1),
        syntax,
        pattern: expression,
    }
}

pub(super) fn asset_kind_label(kind: crate::AssetKind) -> &'static str {
    match kind {
        crate::AssetKind::Mesh => "mesh",
        crate::AssetKind::Texture => "texture",
        crate::AssetKind::Animation => "animation",
    }
}

pub(super) fn rule_text(rule: &RuleExplanation) -> String {
    let syntax = match rule.syntax {
        PatternSyntax::Glob => "glob",
        PatternSyntax::RegularExpression => "regular expression",
        PatternSyntax::FolderAndExtension => "folder and extension",
    };
    match rule.number {
        Some(number) => format!("rule {number} ({syntax}: {})", rule.pattern),
        None => format!("default settings ({syntax}: {})", rule.pattern),
    }
}

pub(super) fn explain_rule_for_path(
    profile: &RuntimeProfile,
    relative_path: &str,
    selected_rule_index: Option<usize>,
) -> Result<String, String> {
    let normalized = relative_path.trim().replace('\\', "/");
    if normalized.is_empty() {
        return Err("Enter a relative file path to preview rule matching.".to_owned());
    }
    if Path::new(&normalized).is_absolute()
        || (normalized.len() > 1 && normalized.as_bytes()[1] == b':')
        || Path::new(&normalized)
            .components()
            .any(|component| component == std::path::Component::ParentDir)
    {
        return Err("Use a relative path that stays within the input folder.".to_owned());
    }

    let rules = compile_rules(profile.per_file_settings.clone())?;
    let relative_path = Path::new(&normalized);
    let matching = rules
        .iter()
        .enumerate()
        .filter_map(|(index, rule)| {
            rule.pattern
                .is_match(&canonical_path(relative_path))
                .then_some(index)
        })
        .collect::<Vec<_>>();
    let default_index = rules
        .len()
        .checked_sub(1)
        .ok_or_else(|| "No file rules or default settings are available.".to_owned())?;
    let winner = matching.first().copied().unwrap_or(default_index);
    let selected = selected_rule_index.unwrap_or(default_index);
    let selected_rule = rules
        .get(selected)
        .ok_or_else(|| "The selected rule is no longer available.".to_owned())?;
    if rules.get(winner).is_none() {
        return Err("No matching rule or default settings are available.".to_owned());
    }

    if selected == winner {
        Ok(format!(
            "{} is the first matching rule and its settings apply.",
            rule_text(&rule_explanation(&rules, selected))
        ))
    } else if selected_rule
        .pattern
        .is_match(&canonical_path(relative_path))
    {
        Ok(format!(
            "This rule matches, but {} comes first and applies instead.",
            rule_text(&rule_explanation(&rules, winner))
        ))
    } else {
        Ok(format!(
            "This rule does not match. {} applies instead.",
            rule_text(&rule_explanation(&rules, winner))
        ))
    }
}
