use super::*;

pub(super) fn connect(context: &UiContext<'_>) {
    let window = context.window;
    let profile_manager = context.profile_manager;
    let workflow_window = context.workflow_window;
    let sender = context.sender.clone();
    let preview_debounce = context.preview_debounce.clone();
    let current_preview = context.current_preview.clone();
    let live_report = context.live_report.clone();
    let run_cancellation = context.run_cancellation.clone();
    let profile_manager_weak = profile_manager.as_weak();
    let workflow_weak = workflow_window.as_weak();
    let configuration_window = window.as_weak();
    let configuration_timer = preview_debounce.clone();
    let configuration_sender = sender.clone();
    let configuration_workflow = workflow_weak.clone();
    window.on_configuration_changed(move || {
        if let Some(window) = configuration_window.upgrade() {
            if let Err(error) = save_run_context(&window) {
                window.set_status_message(error.into());
                return;
            }
            schedule_preview(
                &configuration_timer,
                window.as_weak(),
                configuration_workflow.clone(),
                configuration_sender.clone(),
            );
        }
    });

    let browse_window = window.as_weak();
    let browse_timer = preview_debounce.clone();
    let browse_sender = sender.clone();
    let browse_workflow = workflow_weak.clone();
    window.on_choose_folder(move || {
        if let Some(window) = browse_window.upgrade() {
            choose_folder(&window);
            if let Err(error) = save_run_context(&window) {
                window.set_status_message(error.into());
                return;
            }
            schedule_preview(
                &browse_timer,
                window.as_weak(),
                browse_workflow.clone(),
                browse_sender.clone(),
            );
        }
    });

    let preview_window = window.as_weak();
    let preview_sender = sender.clone();
    let preview_workflow = workflow_weak.clone();
    window.on_preview_job(move || {
        if let (Some(window), Some(workflow_window)) =
            (preview_window.upgrade(), preview_workflow.upgrade())
        {
            launch_preview(&window, &workflow_window, &preview_sender, true);
        }
    });

    let run_window = window.as_weak();
    let run_sender = sender.clone();
    let run_report = live_report.clone();
    let run_workflow = workflow_weak.clone();
    window.on_run_job(move || {
        if let (Some(window), Some(workflow_window)) =
            (run_window.upgrade(), run_workflow.upgrade())
        {
            *run_report.borrow_mut() = manager::RunReport::default();
            launch_run(&window, &workflow_window, &run_sender);
        }
    });

    let show_workflow = workflow_weak.clone();
    window.on_show_workflow(move || {
        if let Some(workflow_window) = show_workflow.upgrade() {
            let _ = workflow_window.show();
        }
    });

    let manage_window = window.as_weak();
    let manage_profile_manager = profile_manager_weak.clone();
    profile_manager.set_current_profile(window.get_profile_name());
    profile_manager.set_profile_save_name(window.get_profile_name());
    profile_manager.set_target_game(window.get_target_game());
    window.on_manage_profiles(move || {
        if let (Some(window), Some(profile_manager)) =
            (manage_window.upgrade(), manage_profile_manager.upgrade())
        {
            profile_manager.set_current_profile(window.get_profile_name());
            profile_manager.set_profile_save_name(window.get_profile_name());
            profile_manager.set_target_game(window.get_target_game());
            let _ = profile_manager.show();
        }
    });

    let close_profile_manager = profile_manager_weak.clone();
    profile_manager.on_close_window(move || {
        if let Some(profile_manager) = close_profile_manager.upgrade() {
            let _ = profile_manager.hide();
        }
    });

    let profile_save_main = window.as_weak();
    let profile_save_manager = profile_manager_weak.clone();
    let profile_save_timer = preview_debounce.clone();
    let profile_save_sender = sender.clone();
    let profile_save_workflow = workflow_weak.clone();
    profile_manager.on_save_profile(move || {
        if let (Some(window), Some(profile_manager)) =
            (profile_save_main.upgrade(), profile_save_manager.upgrade())
        {
            save_profile(&window, &profile_manager);
            schedule_preview(
                &profile_save_timer,
                window.as_weak(),
                profile_save_workflow.clone(),
                profile_save_sender.clone(),
            );
        }
    });

    let profile_delete_main = window.as_weak();
    let profile_delete_manager = profile_manager_weak.clone();
    let profile_delete_timer = preview_debounce.clone();
    let profile_delete_sender = sender.clone();
    let profile_delete_workflow = workflow_weak.clone();
    profile_manager.on_delete_profile(move || {
        if let (Some(window), Some(profile_manager)) = (
            profile_delete_main.upgrade(),
            profile_delete_manager.upgrade(),
        ) {
            delete_profile(&window, &profile_manager);
            schedule_preview(
                &profile_delete_timer,
                window.as_weak(),
                profile_delete_workflow.clone(),
                profile_delete_sender.clone(),
            );
        }
    });

    let profile_import_main = window.as_weak();
    let profile_import_manager = profile_manager_weak.clone();
    let profile_import_timer = preview_debounce.clone();
    let profile_import_sender = sender.clone();
    let profile_import_workflow = workflow_weak.clone();
    profile_manager.on_import_profile(move || {
        if let (Some(window), Some(profile_manager)) = (
            profile_import_main.upgrade(),
            profile_import_manager.upgrade(),
        ) {
            match import_profile(&window, &profile_manager) {
                Ok(()) => schedule_preview(
                    &profile_import_timer,
                    window.as_weak(),
                    profile_import_workflow.clone(),
                    profile_import_sender.clone(),
                ),
                Err(error) => window.set_status_message(error.into()),
            }
        }
    });

    let profile_export_main = window.as_weak();
    let profile_export_manager = profile_manager_weak.clone();
    profile_manager.on_export_profile(move || {
        if let (Some(window), Some(_profile_manager)) = (
            profile_export_main.upgrade(),
            profile_export_manager.upgrade(),
        ) && let Err(error) = save_run_context(&window).and_then(|()| export_profile(&window))
        {
            window.set_status_message(error.into());
        }
    });

    let game_change_main = window.as_weak();
    let game_change_manager = profile_manager_weak.clone();
    let game_change_timer = preview_debounce.clone();
    let game_change_sender = sender.clone();
    let game_change_workflow = workflow_weak.clone();
    profile_manager.on_target_changed(move |label| {
        if let Some(window) = game_change_main.upgrade() {
            let label = label.to_string();
            match game_from_label(&label) {
                Some(game) => {
                    match profile::update_profile_game_for_gui(
                        window.get_profile_name().as_str(),
                        game,
                    ) {
                        Ok(()) => {
                            window.set_target_game(label.clone().into());
                            let _ = save_gui_preferences(&window);
                            window.set_status_message(
                                format!(
                                    "Updated the game for profile '{}'.",
                                    window.get_profile_name()
                                )
                                .into(),
                            );
                            schedule_preview(
                                &game_change_timer,
                                window.as_weak(),
                                game_change_workflow.clone(),
                                game_change_sender.clone(),
                            );
                        }
                        Err(error) => {
                            if let Some(profile_manager) = game_change_manager.upgrade() {
                                profile_manager.set_target_game(window.get_target_game());
                            }
                            window.set_status_message(error.into());
                        }
                    }
                }
                None => {
                    if let Some(profile_manager) = game_change_manager.upgrade() {
                        profile_manager.set_target_game(window.get_target_game());
                    }
                    window.set_status_message(format!("Unsupported target game: {label}").into());
                }
            }
        }
    });

    let workflow_close = workflow_weak.clone();
    workflow_window.on_close_window(move || {
        if let Some(workflow) = workflow_close.upgrade() {
            let _ = workflow.hide();
        }
    });

    let cancel_from_button = run_cancellation.clone();
    let cancel_button_workflow = workflow_weak.clone();
    workflow_window.on_cancel_run(move || {
        if let Some(cancellation) = cancel_from_button.borrow().as_ref() {
            cancellation.store(true, Ordering::Release);
            if let Some(workflow) = cancel_button_workflow.upgrade() {
                workflow.set_status_message("Stopping after the current file or archive…".into());
            }
        }
    });

    let cancel_from_close = run_cancellation.clone();
    let close_request_workflow = workflow_weak.clone();
    workflow_window.window().on_close_requested(move || {
        if let Some(workflow) = close_request_workflow.upgrade()
            && workflow.get_in_run()
            && let Some(cancellation) = cancel_from_close.borrow().as_ref()
        {
            cancellation.store(true, Ordering::Release);
        }
        slint::CloseRequestResponse::HideWindow
    });

    let workflow_example_main = window.as_weak();
    let workflow_example_preview = current_preview.clone();
    let workflow_example = workflow_weak.clone();
    workflow_window.on_example_selected(move |path| {
        if let Some(window) = workflow_example_main.upgrade() {
            let explanation = workflow_example_preview
                .borrow()
                .as_ref()
                .and_then(|preview| preview.explanation_for_path(path.as_str()));
            if let (Some(explanation), Some(workflow)) = (explanation, workflow_example.upgrade()) {
                workflow.set_selected_rule_summary(explanation.clone().into());
                window.set_status_message(explanation.into());
            }
        }
    });
}
