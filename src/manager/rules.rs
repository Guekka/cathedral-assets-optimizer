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
