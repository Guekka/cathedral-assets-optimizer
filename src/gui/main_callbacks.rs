use super::*;

pub(super) fn connect(context: &UiContext<'_>) {
    let window = context.window;
    let profile_manager_weak = context.profile_manager.as_weak();
    let workflow_weak = context.workflow_window.as_weak();
    let sender = context.sender.clone();
    let preview_debounce = context.preview_debounce.clone();
    let config_window = window.as_weak();
    window.on_open_config_dir(move || {
        if let Some(window) = config_window.upgrade()
            && let Err(error) = open_local_path(&profile::config_directory_for_gui())
        {
            window.set_status_message(error.into());
        }
    });

    let docs_window = window.as_weak();
    window.on_open_docs(move || {
        if let Some(window) = docs_window.upgrade()
            && let Err(error) = open_external_url(DOCUMENTATION_URL)
        {
            window.set_status_message(error.into());
        }
    });

    let discord_window = window.as_weak();
    window.on_open_discord(move || {
        if let Some(window) = discord_window.upgrade()
            && let Err(error) = open_external_url(DISCORD_URL)
        {
            window.set_status_message(error.into());
        }
    });

    let donate_window = window.as_weak();
    window.on_open_donate(move || {
        if let Some(window) = donate_window.upgrade()
            && let Err(error) = open_external_url(DONATION_URL)
        {
            window.set_status_message(error.into());
        }
    });

    let about_window = window.as_weak();
    window.on_show_about(move || {
        if about_window.upgrade().is_some() {
            message_box_ok(
                "About Cathedral Assets Optimizer",
                "Cathedral Assets Optimizer\nLicensed under GNU GPL version 3 only.",
                MessageBoxIcon::Info,
            );
        }
    });

    let profile_window = window.as_weak();
    let profile_manager_on_change = profile_manager_weak.clone();
    window.on_profile_changed(move |name| {
        if let Some(window) = profile_window.upgrade() {
            let name = name.to_string();
            if let Err(error) = profile::select_profile_for_gui(&name) {
                window.set_status_message(error.into());
                return;
            }
            match apply_profile_defaults(&window, &name) {
                Ok(()) => {
                    if let Err(error) = refresh_rules(&window) {
                        window.set_status_message(error.into());
                        return;
                    }
                    if let Err(error) = show_selected_rule(&window, DEFAULT_RULE_CONTEXT) {
                        window.set_status_message(error.into());
                        return;
                    }
                    if let Err(error) = reset_selected_rule_preference(&window) {
                        window.set_status_message(error.into());
                        return;
                    }
                    if let Some(profile_manager) = profile_manager_on_change.upgrade() {
                        profile_manager.set_current_profile(name.as_str().into());
                        profile_manager.set_profile_save_name(name.as_str().into());
                        profile_manager.set_target_game(window.get_target_game());
                    }
                    window.set_status_message(format!("Loaded profile '{name}'.").into());
                }
                Err(error) => window.set_status_message(error.into()),
            }
        }
    });

    let workspace_window = window.as_weak();
    let workspace_timer = preview_debounce.clone();
    let workspace_sender = sender.clone();
    let workspace_workflow = workflow_weak.clone();
    window.on_workspace_changed(move |label| {
        if let Some(window) = workspace_window.upgrade() {
            match activate_workspace(&window, label.as_str()) {
                Ok(()) => schedule_preview(
                    &workspace_timer,
                    window.as_weak(),
                    workspace_workflow.clone(),
                    workspace_sender.clone(),
                ),
                Err(error) => window.set_status_message(error.into()),
            }
        }
    });

    let quick_task_window = window.as_weak();
    window.on_quick_task_changed(move |label| {
        if let Some(window) = quick_task_window.upgrade() {
            if quick_task_from_label(label.as_str()).is_some() {
                window.set_status_message(format!("Selected quick task: {}.", label).into());
            } else {
                window.set_status_message(format!("Unsupported quick task: {label}").into());
            }
        }
    });

    let quick_target_window = window.as_weak();
    let quick_target_timer = preview_debounce.clone();
    let quick_target_sender = sender.clone();
    let quick_target_workflow = workflow_weak.clone();
    window.on_quick_target_game_changed(move |label| {
        if let Some(window) = quick_target_window.upgrade() {
            if matches!(game_from_label(label.as_str()), Some(Game::Sle | Game::Sse)) {
                match save_gui_preferences(&window) {
                    Ok(()) => schedule_preview(
                        &quick_target_timer,
                        window.as_weak(),
                        quick_target_workflow.clone(),
                        quick_target_sender.clone(),
                    ),
                    Err(error) => window.set_status_message(error.into()),
                }
            } else {
                window
                    .set_status_message("Quick tasks support Skyrim LE and Skyrim SE only.".into());
            }
        }
    });

    let theme_window = window.as_weak();
    let theme_profile_manager = profile_manager_weak.clone();
    let theme_workflow = workflow_weak.clone();
    window.on_dark_theme_changed(move |dark| {
        if let Some(window) = theme_window.upgrade() {
            window.global::<CAOTheme>().set_dark(dark);
            window.global::<CAOTheme>().invoke_apply();
            if let Some(profile_manager) = theme_profile_manager.upgrade() {
                profile_manager.set_dark_theme(dark);
                profile_manager.global::<CAOTheme>().set_dark(dark);
                profile_manager.global::<CAOTheme>().invoke_apply();
            }
            if let Some(workflow) = theme_workflow.upgrade() {
                workflow.set_dark_theme(dark);
                workflow.global::<CAOTheme>().set_dark(dark);
                workflow.global::<CAOTheme>().invoke_apply();
            }
            if let Err(error) = save_gui_preferences(&window) {
                window.set_status_message(error.into());
            }
        }
    });

    let scope_mode_window = window.as_weak();
    window.on_scope_mode_changed(move |label| {
        if let Some(window) = scope_mode_window.upgrade() {
            let several = label == "Several mods";
            window.set_several_mods(several);
            update_scope_summary(&window);
        }
    });

    let scope_window = window.as_weak();
    window.on_scope_changed(move |_| {
        if let Some(window) = scope_window.upgrade() {
            update_scope_summary(&window);
        }
    });

    let mod_folder_window = window.as_weak();
    window.on_mod_folder_toggled(move |path| {
        if let Some(window) = mod_folder_window.upgrade() {
            toggle_mod_folder(&window, path.as_str());
        }
    });

    let remove_window = window.as_weak();
    window.on_remove_packed_files_changed(move |_| {
        if let Some(window) = remove_window.upgrade() {
            if window.get_remove_packed_files() {
                window.set_status_message(
                    "Loose files successfully packed into a BSA will be removed.".into(),
                );
            } else {
                window.set_status_message("Packed loose files will be kept.".into());
            }
        }
    });

    let quick_remove_window = window.as_weak();
    window.on_quick_remove_packed_files_changed(move |remove| {
        if let Some(window) = quick_remove_window.upgrade() {
            window.set_status_message(if remove {
                "A real Create BSAs run will remove loose files after their archives are verified."
                    .into()
            } else {
                "Quick Create BSAs will preserve loose source files.".into()
            });
        }
    });
}
