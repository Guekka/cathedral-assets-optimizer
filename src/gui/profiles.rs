use super::*;

pub(super) fn save_profile(window: &MainWindow, profile_manager: &ProfileManagerWindow) {
    if let Err(error) = save_run_context(window) {
        window.set_status_message(error.into());
        return;
    }
    if let Err(error) = save_selected_rule_options(window) {
        window.set_status_message(error.into());
        return;
    }
    let target_label = profile_manager.get_target_game().to_string();
    let target_game = match game_from_label(&target_label) {
        Some(game) => game,
        None => {
            window.set_status_message(format!("Unsupported target game: {target_label}").into());
            return;
        }
    };
    let operations = match operations_from_window(window) {
        Ok(operations) => operations,
        Err(error) => {
            window.set_status_message(error.into());
            return;
        }
    };
    let new_name = profile_manager.get_profile_save_name().to_string();
    match profile::save_profile_for_job(
        &new_name,
        window.get_profile_name().as_str(),
        target_game,
        operations,
    ) {
        Ok(names) => {
            set_profile_names(window, names);
            window.set_profile_name(new_name.clone().into());
            window.set_target_game(game_label(target_game).into());
            profile_manager.set_current_profile(new_name.clone().into());
            profile_manager.set_profile_save_name(new_name.into());
            profile_manager.set_target_game(game_label(target_game).into());
            window.set_selected_rule("".into());
            if let Err(error) = refresh_rules(window) {
                window.set_status_message(error.into());
                return;
            }
            if let Err(error) = show_selected_rule(window, DEFAULT_RULE_CONTEXT) {
                window.set_status_message(error.into());
                return;
            }
            if let Err(error) = reset_selected_rule_preference(window) {
                window.set_status_message(error.into());
                return;
            }
            window.set_status_message(
                "Profile processing settings saved. Input path, scope, and dry run are shared across profiles.".into(),
            );
        }
        Err(error) => window.set_status_message(error.into()),
    }
}

pub(super) fn delete_profile(window: &MainWindow, profile_manager: &ProfileManagerWindow) {
    let name = window.get_profile_name().to_string();
    if message_box_yes_no(
        "Delete CAO profile",
        &format!("Delete the saved profile '{name}'?"),
        MessageBoxIcon::Warning,
        YesNo::No,
    ) != YesNo::Yes
    {
        return;
    }
    match profile::delete_profile_for_gui(&name) {
        Ok(names) => {
            set_profile_names(window, names.clone());
            if let Some(first) = names.first() {
                if let Err(error) = profile::select_profile_for_gui(first) {
                    window.set_status_message(error.into());
                    return;
                }
                window.set_profile_name(first.as_str().into());
                if let Err(error) = apply_profile_defaults(window, first) {
                    window.set_status_message(error.into());
                    return;
                }
                if let Err(error) = refresh_rules(window) {
                    window.set_status_message(error.into());
                    return;
                }
                if let Err(error) = show_selected_rule(window, DEFAULT_RULE_CONTEXT) {
                    window.set_status_message(error.into());
                    return;
                }
                if let Err(error) = reset_selected_rule_preference(window) {
                    window.set_status_message(error.into());
                    return;
                }
                profile_manager.set_current_profile(first.as_str().into());
                profile_manager.set_profile_save_name(first.as_str().into());
                profile_manager.set_target_game(window.get_target_game());
            }
            window.set_status_message(format!("Profile '{name}' deleted.").into());
        }
        Err(error) => window.set_status_message(error.into()),
    }
}

pub(super) fn choose_folder(window: &MainWindow) {
    let initial = window.get_input_folder().to_string();
    if let Some(path) = tinyfiledialogs::select_folder_dialog("Choose a mod folder", &initial) {
        window.set_input_folder(path.into());
        update_scope_summary(window);
    }
}

pub(super) fn open_external_url(url: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = Command::new("rundll32");
        command.arg("url.dll,FileProtocolHandler");
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = Command::new("open");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = Command::new("xdg-open");

    command
        .arg(url)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("Failed to open {url}: {error}"))
}

pub(super) fn open_local_path(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let mut command = Command::new("explorer");
    #[cfg(target_os = "macos")]
    let mut command = Command::new("open");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = Command::new("xdg-open");

    command
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("Failed to open {}: {error}", path.display()))
}

pub(super) fn import_profile(
    window: &MainWindow,
    profile_manager: &ProfileManagerWindow,
) -> Result<(), String> {
    let Some(path) = tinyfiledialogs::open_file_dialog(
        "Import CAO profile",
        "",
        Some((&["*.json"], "CAO profiles (*.json)")),
    ) else {
        return Ok(());
    };
    let (name, _) = profile::import_profile_for_gui(Path::new(&path))?;
    set_profile_names(window, profile::profile_names_for_gui()?);
    window.set_profile_name(name.as_str().into());
    apply_profile_defaults(window, &name)?;
    refresh_rules(window)?;
    show_selected_rule(window, DEFAULT_RULE_CONTEXT)?;
    reset_selected_rule_preference(window)?;
    profile_manager.set_current_profile(name.as_str().into());
    profile_manager.set_profile_save_name(name.as_str().into());
    profile_manager.set_target_game(window.get_target_game());
    window.set_status_message(format!("Imported profile '{name}'.").into());
    Ok(())
}

pub(super) fn export_profile(window: &MainWindow) -> Result<(), String> {
    let name = window.get_profile_name().to_string();
    let default_path = format!("{name}.json");
    let Some(path) = tinyfiledialogs::save_file_dialog_with_filter(
        "Export CAO profile",
        &default_path,
        &["*.json"],
        "CAO profiles (*.json)",
    ) else {
        return Ok(());
    };
    profile::export_profile_for_gui(&name, Path::new(&path))?;
    window.set_status_message(format!("Exported profile '{name}'.").into());
    Ok(())
}
