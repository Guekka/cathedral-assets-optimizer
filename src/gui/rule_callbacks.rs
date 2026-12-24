use super::*;

pub(super) fn connect(context: &UiContext<'_>) {
    let window = context.window;
    let workflow_weak = context.workflow_window.as_weak();
    let sender = context.sender.clone();
    let preview_debounce = context.preview_debounce.clone();
    let current_preview = context.current_preview.clone();
    let add_rule_window = window.as_weak();
    let add_rule_timer = preview_debounce.clone();
    let add_rule_sender = sender.clone();
    let add_rule_workflow = workflow_weak.clone();
    window.on_add_rule(move || {
        if let Some(window) = add_rule_window.upgrade() {
            match add_rule(&window) {
                Ok(()) => {
                    if let Err(error) = save_gui_preferences(&window) {
                        window.set_status_message(error.into());
                        return;
                    }
                    window.set_status_message(
                        "Rule added at the top; earlier rules take precedence.".into(),
                    );
                    schedule_preview(
                        &add_rule_timer,
                        window.as_weak(),
                        add_rule_workflow.clone(),
                        add_rule_sender.clone(),
                    );
                }
                Err(error) => window.set_status_message(error.into()),
            }
        }
    });

    let selected_rule_window = window.as_weak();
    let selected_rule_preview = current_preview.clone();
    window.on_rule_selected(move |label| {
        if let Some(window) = selected_rule_window.upgrade() {
            match show_selected_rule(&window, label.as_str()) {
                Ok(()) => {
                    if let Some(preview) = selected_rule_preview.borrow().as_ref() {
                        window.set_rule_impact_summary(
                            rule_impact_summary(preview, selected_rule_index(&window)).into(),
                        );
                    }
                    update_sample_rule_preview(&window, window.get_sample_path().as_str());
                    if let Err(error) = save_gui_preferences(&window) {
                        window.set_status_message(error.into());
                    }
                }
                Err(error) => window.set_status_message(error.into()),
            }
        }
    });

    let rule_context_window = window.as_weak();
    let rule_context_preview = current_preview.clone();
    let rule_context_timer = preview_debounce.clone();
    let rule_context_sender = sender.clone();
    let rule_context_workflow = workflow_weak.clone();
    window.on_rule_context_changed(move |label| {
        if let Some(window) = rule_context_window.upgrade() {
            match show_selected_rule(&window, label.as_str()) {
                Ok(()) => {
                    if let Some(preview) = rule_context_preview.borrow().as_ref() {
                        window.set_rule_impact_summary(
                            rule_impact_summary(preview, selected_rule_index(&window)).into(),
                        );
                    }
                    update_sample_rule_preview(&window, window.get_sample_path().as_str());
                    if let Err(error) = save_gui_preferences(&window) {
                        window.set_status_message(error.into());
                    }
                    schedule_preview(
                        &rule_context_timer,
                        window.as_weak(),
                        rule_context_workflow.clone(),
                        rule_context_sender.clone(),
                    );
                }
                Err(error) => window.set_status_message(error.into()),
            }
        }
    });

    let sample_window = window.as_weak();
    window.on_sample_path_changed(move |sample| {
        if let Some(window) = sample_window.upgrade() {
            update_sample_rule_preview(&window, sample.as_str());
        }
    });

    let edit_rule_window = window.as_weak();
    let edit_rule_timer = preview_debounce.clone();
    let edit_rule_sender = sender.clone();
    let edit_rule_workflow = workflow_weak.clone();
    window.on_edit_rule(move || {
        if let Some(window) = edit_rule_window.upgrade() {
            match edit_selected_rule(&window) {
                Ok(()) => {
                    if let Err(error) = save_gui_preferences(&window) {
                        window.set_status_message(error.into());
                        return;
                    }
                    schedule_preview(
                        &edit_rule_timer,
                        window.as_weak(),
                        edit_rule_workflow.clone(),
                        edit_rule_sender.clone(),
                    );
                    window.set_status_message("File rule updated.".into());
                }
                Err(error) => window.set_status_message(error.into()),
            }
        }
    });

    let move_up_window = window.as_weak();
    let move_up_timer = preview_debounce.clone();
    let move_up_sender = sender.clone();
    let move_up_workflow = workflow_weak.clone();
    window.on_move_rule_up(move || {
        if let Some(window) = move_up_window.upgrade() {
            match move_selected_rule(&window, RuleMove::Up) {
                Ok(()) => {
                    if let Err(error) = save_gui_preferences(&window) {
                        window.set_status_message(error.into());
                        return;
                    }
                    schedule_preview(
                        &move_up_timer,
                        window.as_weak(),
                        move_up_workflow.clone(),
                        move_up_sender.clone(),
                    )
                }
                Err(error) => window.set_status_message(error.into()),
            }
        }
    });

    let move_down_window = window.as_weak();
    let move_down_timer = preview_debounce.clone();
    let move_down_sender = sender.clone();
    let move_down_workflow = workflow_weak.clone();
    window.on_move_rule_down(move || {
        if let Some(window) = move_down_window.upgrade() {
            match move_selected_rule(&window, RuleMove::Down) {
                Ok(()) => {
                    if let Err(error) = save_gui_preferences(&window) {
                        window.set_status_message(error.into());
                        return;
                    }
                    schedule_preview(
                        &move_down_timer,
                        window.as_weak(),
                        move_down_workflow.clone(),
                        move_down_sender.clone(),
                    )
                }
                Err(error) => window.set_status_message(error.into()),
            }
        }
    });

    let delete_rule_window = window.as_weak();
    let delete_rule_timer = preview_debounce.clone();
    let delete_rule_sender = sender.clone();
    let delete_rule_workflow = workflow_weak.clone();
    window.on_delete_rule(move || {
        if let Some(window) = delete_rule_window.upgrade() {
            let selected = window.get_selected_rule().to_string();
            if selected.is_empty()
                || message_box_yes_no(
                    "Remove file rule",
                    &format!("Remove selected rule '{selected}'?"),
                    MessageBoxIcon::Warning,
                    YesNo::No,
                ) != YesNo::Yes
            {
                return;
            }
            match delete_selected_rule(&window) {
                Ok(()) => {
                    if let Err(error) = save_gui_preferences(&window) {
                        window.set_status_message(error.into());
                        return;
                    }
                    schedule_preview(
                        &delete_rule_timer,
                        window.as_weak(),
                        delete_rule_workflow.clone(),
                        delete_rule_sender.clone(),
                    )
                }
                Err(error) => window.set_status_message(error.into()),
            }
        }
    });

    let save_rule_window = window.as_weak();
    let save_rule_timer = preview_debounce.clone();
    let save_rule_sender = sender.clone();
    let save_rule_workflow = workflow_weak.clone();
    window.on_save_rule_options(move || {
        if let Some(window) = save_rule_window.upgrade() {
            match save_selected_rule_options(&window) {
                Ok(()) => {
                    window.set_status_message(
                        "Selected rule settings saved to the active profile.".into(),
                    );
                    schedule_preview(
                        &save_rule_timer,
                        window.as_weak(),
                        save_rule_workflow.clone(),
                        save_rule_sender.clone(),
                    );
                }
                Err(error) => window.set_status_message(error.into()),
            }
        }
    });
}
