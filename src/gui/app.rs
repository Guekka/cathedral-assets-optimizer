use super::*;

pub(crate) fn run() -> Result<(), String> {
    logger::init()?;
    let preferences = profile::gui_preferences_for_gui()?;
    let run_context = profile::run_context_for_gui()?;
    let profile_names = profile::profile_names_for_gui()?;
    let Some(initial_profile) = profile_names.first().cloned() else {
        return Err("CAO settings contain no profiles.".to_owned());
    };
    let current_profile = profile::current_profile_name_for_gui()?;
    let initial_profile = if profile_names.contains(&current_profile) {
        current_profile.clone()
    } else {
        initial_profile
    };

    let window = MainWindow::new().map_err(|error| error.to_string())?;
    let profile_manager = ProfileManagerWindow::new().map_err(|error| error.to_string())?;
    let workflow_window = WorkflowWindow::new().map_err(|error| error.to_string())?;
    let profile_manager_weak = profile_manager.as_weak();
    let workflow_weak = workflow_window.as_weak();
    set_profile_names(&window, profile_names);
    window.set_profile_name(initial_profile.as_str().into());
    window.set_workspace(workspace_label(preferences.workspace).into());
    window.set_quick_target_game(game_label(preferences.quick_target_game).into());
    window.set_dark_theme(gui_theme_is_dark(preferences.theme));
    window
        .global::<CAOTheme>()
        .set_dark(gui_theme_is_dark(preferences.theme));
    window.global::<CAOTheme>().invoke_apply();
    profile_manager.set_current_profile(initial_profile.as_str().into());
    profile_manager.set_profile_save_name(initial_profile.as_str().into());
    profile_manager.set_dark_theme(gui_theme_is_dark(preferences.theme));
    profile_manager
        .global::<CAOTheme>()
        .set_dark(gui_theme_is_dark(preferences.theme));
    profile_manager.global::<CAOTheme>().invoke_apply();
    workflow_window.set_dark_theme(gui_theme_is_dark(preferences.theme));
    workflow_window
        .global::<CAOTheme>()
        .set_dark(gui_theme_is_dark(preferences.theme));
    workflow_window.global::<CAOTheme>().invoke_apply();
    window.set_active_tab("overview".into());
    apply_profile_defaults(&window, &initial_profile)?;
    refresh_rules(&window)?;
    profile_manager.set_target_game(window.get_target_game());
    window.set_input_folder(run_context.input_path.clone().into());
    let several_mods = run_context.optimization_mode == OptimizationMode::SeveralMods;
    window.set_several_mods(several_mods);
    window.set_scope_mode(if several_mods {
        "Several mods".into()
    } else {
        "One mod".into()
    });
    if preferences.workspace == Workspace::Customize {
        restore_rule_context(&window, &preferences.selected_pattern)?;
    } else {
        show_selected_rule(&window, DEFAULT_RULE_CONTEXT)?;
    }
    update_scope_summary(&window);

    let (sender, receiver) = mpsc::channel::<UiEvent>();
    let weak_window = window.as_weak();
    let current_preview = Rc::new(RefCell::new(None));
    let live_report = Rc::new(RefCell::new(manager::RunReport::default()));
    let run_cancellation = Rc::new(RefCell::new(None::<Arc<AtomicBool>>));
    let timer_state = UiEventState {
        current_preview: current_preview.clone(),
        live_report: live_report.clone(),
        run_cancellation: run_cancellation.clone(),
    };
    let timer_sender = sender.clone();
    let timer_workflow = workflow_weak.clone();
    let timer_profile_manager = profile_manager_weak.clone();
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_millis(100), move || {
        if let (Some(profile_manager), Some(workflow_window)) =
            (timer_profile_manager.upgrade(), timer_workflow.upgrade())
        {
            handle_events(
                &weak_window,
                &profile_manager,
                &workflow_window,
                &receiver,
                &timer_sender,
                &timer_state,
            );
        }
    });

    let preview_debounce = Rc::new(Timer::default());
    let callback_context = super::UiContext {
        window: &window,
        profile_manager: &profile_manager,
        workflow_window: &workflow_window,
        sender: &sender,
        preview_debounce: &preview_debounce,
        current_preview: &current_preview,
        live_report: &live_report,
        run_cancellation: &run_cancellation,
    };
    super::lifecycle_callbacks::connect(&callback_context);
    super::main_callbacks::connect(&callback_context);
    super::rule_callbacks::connect(&callback_context);

    window.run().map_err(|error| error.to_string())?;
    drop(timer);
    Ok(())
}
