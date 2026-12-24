use super::*;

pub(super) fn quick_task_from_label(label: &str) -> Option<QuickTask> {
    match label {
        "Prepare Skyrim assets" => Some(QuickTask::PrepareSkyrimAssets),
        "Extract BSAs" => Some(QuickTask::ExtractBsa),
        "Create BSAs" => Some(QuickTask::CreateBsa),
        _ => None,
    }
}

pub(super) fn task_label(task: TaskKind) -> &'static str {
    match task {
        TaskKind::PrepareAssets => "Prepare assets",
        TaskKind::ExtractArchive => "Extract archive",
        TaskKind::CreateArchive => "Create archive",
        TaskKind::Custom => "Custom",
    }
}

pub(super) fn game_from_label(label: &str) -> Option<Game> {
    match label {
        "Morrowind" => Some(Game::Tes3),
        "Oblivion" => Some(Game::Tes4),
        "Fallout: New Vegas" => Some(Game::Fnv),
        "Skyrim LE" => Some(Game::Sle),
        "Skyrim SE" => Some(Game::Sse),
        "Fallout 4" => Some(Game::Fo4),
        "Starfield" => Some(Game::Starfield),
        "Custom" => Some(Game::Custom),
        _ => None,
    }
}

pub(super) fn game_label(game: Game) -> &'static str {
    match game {
        Game::Tes3 => "Morrowind",
        Game::Tes4 => "Oblivion",
        Game::Fnv => "Fallout: New Vegas",
        Game::Sle => "Skyrim LE",
        Game::Sse => "Skyrim SE",
        Game::Fo4 => "Fallout 4",
        Game::Starfield => "Starfield",
        Game::Custom => "Custom",
    }
}

pub(super) fn workspace_from_label(label: &str) -> Option<Workspace> {
    match label {
        "Quick tasks" => Some(Workspace::QuickTasks),
        "Customize" => Some(Workspace::Customize),
        _ => None,
    }
}

pub(super) fn workspace_label(workspace: Workspace) -> &'static str {
    match workspace {
        Workspace::QuickTasks => "Quick tasks",
        Workspace::Customize => "Customize",
    }
}

pub(super) fn quick_task_label(task: QuickTask) -> &'static str {
    match task {
        QuickTask::PrepareSkyrimAssets => "Prepare Skyrim assets",
        QuickTask::ExtractBsa => "Extract BSAs",
        QuickTask::CreateBsa => "Create BSAs",
    }
}

pub(super) fn job_task_label(job: &JobDraft) -> &'static str {
    job.quick_task
        .map_or_else(|| task_label(job.task), quick_task_label)
}

pub(super) fn gui_theme_from_toggle(dark: bool) -> GuiTheme {
    if dark {
        GuiTheme::Dark
    } else {
        GuiTheme::Light
    }
}

pub(super) fn gui_theme_is_dark(theme: GuiTheme) -> bool {
    theme == GuiTheme::Dark
}

pub(super) fn resize_mode_label(mode: u8) -> &'static str {
    match mode {
        0 => "No resize",
        1 => "By ratio",
        2 => "By fixed size",
        _ => "No resize",
    }
}

pub(super) fn resize_options_from_values(
    mode: &str,
    ratio: i32,
    width: i32,
    height: i32,
    minimum_enabled: bool,
    min_width: i32,
    min_height: i32,
) -> Result<TextureResizeOptions, String> {
    match mode {
        "No resize" => Ok(TextureResizeOptions::default()),
        "By ratio" => Ok(TextureResizeOptions {
            mode: 1,
            ratio: u8::try_from(ratio).map_err(|error| format!("invalid resize ratio: {error}"))?,
            min_width: if minimum_enabled {
                u32::try_from(min_width)
                    .map_err(|error| format!("invalid minimum resize width: {error}"))?
            } else {
                0
            },
            min_height: if minimum_enabled {
                u32::try_from(min_height)
                    .map_err(|error| format!("invalid minimum resize height: {error}"))?
            } else {
                0
            },
            ..TextureResizeOptions::default()
        }),
        "By fixed size" => Ok(TextureResizeOptions {
            mode: 2,
            width: u32::try_from(width)
                .map_err(|error| format!("invalid resize width: {error}"))?,
            height: u32::try_from(height)
                .map_err(|error| format!("invalid resize height: {error}"))?,
            ..TextureResizeOptions::default()
        }),
        other => Err(format!("Unsupported texture resize mode: {other}")),
    }
}

pub(super) fn set_default_resize_controls(window: &MainWindow, options: TextureResizeOptions) {
    window.set_resize_mode(resize_mode_label(options.mode).into());
    window.set_resize_ratio(i32::from(options.ratio.max(2)));
    window.set_resize_width(if options.width == 0 {
        2048
    } else {
        options.width.min(i32::MAX as u32) as i32
    });
    window.set_resize_height(if options.height == 0 {
        2048
    } else {
        options.height.min(i32::MAX as u32) as i32
    });
    window.set_resize_min_enabled(options.min_width > 0 || options.min_height > 0);
    window.set_resize_min_width(if options.min_width == 0 {
        4
    } else {
        options.min_width.min(i32::MAX as u32) as i32
    });
    window.set_resize_min_height(if options.min_height == 0 {
        4
    } else {
        options.min_height.min(i32::MAX as u32) as i32
    });
}

pub(super) fn set_rule_resize_controls(window: &MainWindow, options: TextureResizeOptions) {
    window.set_rule_resize_mode(resize_mode_label(options.mode).into());
    window.set_rule_resize_ratio(i32::from(options.ratio.max(2)));
    window.set_rule_resize_width(if options.width == 0 {
        2048
    } else {
        options.width.min(i32::MAX as u32) as i32
    });
    window.set_rule_resize_height(if options.height == 0 {
        2048
    } else {
        options.height.min(i32::MAX as u32) as i32
    });
    window.set_rule_resize_min_enabled(options.min_width > 0 || options.min_height > 0);
    window.set_rule_resize_min_width(if options.min_width == 0 {
        4
    } else {
        options.min_width.min(i32::MAX as u32) as i32
    });
    window.set_rule_resize_min_height(if options.min_height == 0 {
        4
    } else {
        options.min_height.min(i32::MAX as u32) as i32
    });
}

pub(super) fn archive_operation_from_label(label: &str) -> Option<ArchiveJobOperation> {
    match label {
        "None" => Some(ArchiveJobOperation::None),
        "Create archive" => Some(ArchiveJobOperation::Create),
        "Extract archives" => Some(ArchiveJobOperation::Extract),
        _ => None,
    }
}

pub(super) fn archive_operation_label(operation: ArchiveJobOperation) -> &'static str {
    match operation {
        ArchiveJobOperation::None => "None",
        ArchiveJobOperation::Create => "Create archive",
        ArchiveJobOperation::Extract => "Extract archives",
    }
}

pub(super) fn run_stage_label(stage: manager::RunStage) -> &'static str {
    match stage {
        manager::RunStage::Preparing => "Preparing",
        manager::RunStage::Extracting => "Extracting archives",
        manager::RunStage::Processing => "Processing files",
        manager::RunStage::Packing => "Creating archives",
        manager::RunStage::Finished => "Finished",
        manager::RunStage::Cancelled => "Stopped",
    }
}

pub(super) fn run_report_details(report: &manager::RunReport) -> String {
    let heading = if report.cancelled {
        "Run stopped; partial results"
    } else {
        "Run results"
    };
    let mut details = format!("{heading}: {}", report.summary());
    if !report.failures.is_empty() {
        details.push_str("\n\nFailures:");
        details.push_str(
            &report
                .failures
                .iter()
                .take(8)
                .map(|failure| {
                    format!(
                        "\n• {} — {}",
                        failure.path,
                        failure.message.as_deref().unwrap_or("processing failed")
                    )
                })
                .collect::<String>(),
        );
        if report.failed > 8 {
            details.push_str(&format!("\n• … and {} more", report.failed - 8));
        }
    }
    details
}
