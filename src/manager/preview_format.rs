use super::*;

impl JobPreview {
    pub(crate) fn example_paths(&self) -> Vec<String> {
        self.files
            .examples
            .iter()
            .map(|entry| entry.path.clone())
            .collect()
    }

    pub(crate) fn explanation_for_path(&self, path: &str) -> Option<String> {
        self.files
            .examples
            .iter()
            .find(|entry| entry.path == path)
            .map(|entry| {
                let handling = match &entry.handling {
                    AssetHandling::Disabled => "the matching operation is disabled",
                    AssetHandling::NoWork => "CAO found no change to make",
                    AssetHandling::Planned(_) => "the backend planned an operation",
                    AssetHandling::Error(_) => "the backend could not preview this file",
                    AssetHandling::Unsupported => "no supported asset operation applies",
                };
                format!(
                    "{} is a {}. {} applies because CAO uses the first matching rule; rule settings do not merge. {}",
                    entry.path,
                    entry.kind.map_or("file", asset_kind_label),
                    rule_text(&entry.rule),
                    handling
                )
            })
    }

    pub(crate) fn file_summary(&self) -> String {
        format!(
            "{} folder(s) · {} loose files · {} archive(s) / {} archive members\n{} meshes · {} textures · {} animations matched",
            self.files.included_mods.len(),
            self.files.total_files,
            self.files.archive_count,
            self.files.archive_members,
            self.files.mesh_files,
            self.files.texture_files,
            self.files.animation_files,
        )
    }

    pub(crate) fn file_details(&self) -> String {
        let folders = self
            .files
            .included_mods
            .iter()
            .map(|path| format!("• {path}"))
            .collect::<Vec<_>>()
            .join("\n");
        let examples = self
            .files
            .examples
            .iter()
            .map(|entry| {
                let source = match entry.source {
                    FileSource::LooseFile => "loose",
                    FileSource::ArchiveMember => "archive member",
                };
                let handling = match &entry.handling {
                    AssetHandling::Disabled => "operation disabled".to_owned(),
                    AssetHandling::NoWork => "no changes needed".to_owned(),
                    AssetHandling::Planned(details) => details.clone(),
                    AssetHandling::Error(error) => format!("error: {error}"),
                    AssetHandling::Unsupported => "no selected asset operation applies".to_owned(),
                };
                let packing = match entry.pack_selection {
                    Some(PackSelection::Selected) => "; selected for the new archive",
                    Some(PackSelection::NotSelected) => "; not selected for the new archive",
                    None => "",
                };
                format!(
                    "• {} — {} {source}; {}; {handling}{packing}",
                    entry.path,
                    entry.kind.map_or("file", asset_kind_label),
                    rule_text(&entry.rule)
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        if examples.is_empty() {
            format!(
                "Included folders:\n{folders}\n\nNo supported mesh, texture, or animation files found."
            )
        } else {
            format!("Included folders:\n{folders}\n\nExamples and winning rules:\n{examples}")
        }
    }

    pub(crate) fn processing_summary(&self) -> String {
        let actions = self
            .processing
            .actions
            .iter()
            .take(8)
            .map(|action| format!("• {} — {}", action.path, action.details))
            .collect::<Vec<_>>()
            .join("\n");
        let issues = self
            .processing
            .issues
            .iter()
            .take(4)
            .map(|issue| match &issue.path {
                Some(path) => format!("• {path}: {}", issue.message),
                None => format!("• {}", issue.message),
            })
            .collect::<Vec<_>>()
            .join("\n");
        let mut summary = format!(
            "{} action(s) planned · {} asset(s) skipped or unchanged",
            self.processing.planned_actions, self.processing.skipped_assets
        );
        if !actions.is_empty() {
            summary.push_str("\n\nPlanned actions:\n");
            summary.push_str(&actions);
        }
        if !issues.is_empty() {
            summary.push_str("\n\nPreview issues:\n");
            summary.push_str(&issues);
        }
        summary
    }

    pub(crate) fn impact_summary(&self) -> String {
        if self.processing.side_effects.is_empty() {
            return "No archive creation, extraction, or loose-file removal selected.".to_owned();
        }
        self.processing
            .side_effects
            .iter()
            .map(|effect| {
                let detail = match effect.kind {
                    SideEffectKind::ModifyAssetsInPlace => "modify supported assets in place",
                    SideEffectKind::CreateArchives => "create BSA archive(s)",
                    SideEffectKind::RemovePackedLooseFiles => {
                        "remove loose files successfully packed into archives"
                    }
                    SideEffectKind::RemoveExtractedArchives => {
                        "delete source archives after successful extraction"
                    }
                    SideEffectKind::RemoveConvertedSourceArchives => {
                        "remove old-format archives after writing converted replacements"
                    }
                    SideEffectKind::RenameOversizeArchives => {
                        "rename archives that exceed the target game's size limit"
                    }
                    SideEffectKind::PreserveExistingFiles => {
                        "keep existing loose files; archive entries at those paths are skipped"
                    }
                    SideEffectKind::CreateDummyPlugin => {
                        "run dummy-plugin maintenance (size-matched plugin files may be removed)"
                    }
                    SideEffectKind::CreateOverrideMarkers => "create archive override markers",
                };
                match effect.count {
                    Some(count) => format!("• {detail} ({count})"),
                    None => format!("• {detail}"),
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}
