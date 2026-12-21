use std::{fmt, path::PathBuf};

use crate::{RuntimeProfile, UiCallbacks, manager, profile};

enum ProfileSource {
    Name(String),
    JsonFile(PathBuf),
}

pub(super) struct CliCommand {
    profile: ProfileSource,
    mod_paths: Vec<PathBuf>,
}

pub(super) enum CliLaunch {
    Gui,
    Run(CliCommand),
}

pub(super) enum CliLaunchMode {
    Gui,
    Cli,
    Error,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum CliError {
    UnknownOption(String),
    MissingProfileName,
    MissingJsonPath,
    InvalidArguments(String),
    Profile(String),
    EmptyModPath,
    NotCliLaunch,
    Internal(String),
}

impl fmt::Display for CliError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownOption(option) => write!(formatter, "Unknown option '{option}'."),
            Self::MissingProfileName => {
                write!(formatter, "Profile name is required when using --cli")
            }
            Self::MissingJsonPath => {
                write!(formatter, "Profile JSON path is required when using --json")
            }
            Self::InvalidArguments(error) | Self::Profile(error) | Self::Internal(error) => {
                formatter.write_str(error)
            }
            Self::EmptyModPath => write!(formatter, "Mod paths cannot be empty"),
            Self::NotCliLaunch => write!(formatter, "CLI run requested for a GUI launch"),
        }
    }
}

pub(super) type CliPlan = Result<CliLaunch, CliError>;

pub(super) fn launch_mode(plan: &CliPlan) -> CliLaunchMode {
    match plan {
        Ok(CliLaunch::Gui) => CliLaunchMode::Gui,
        Ok(CliLaunch::Run(_)) => CliLaunchMode::Cli,
        Err(_) => CliLaunchMode::Error,
    }
}

pub(super) fn parse_arguments(arguments: &[String]) -> CliPlan {
    let mut cli = false;
    let mut json = false;
    let mut options = true;
    let mut positional = Vec::new();

    for argument in arguments.iter().skip(1) {
        if options && argument == "--" {
            options = false;
        } else if options && argument == "--cli" {
            cli = true;
        } else if options && argument == "--json" {
            json = true;
        } else if options && argument.starts_with('-') && argument != "-" {
            return Err(CliError::UnknownOption(argument.clone()));
        } else {
            positional.push(argument.clone());
        }
    }

    if !cli {
        return Ok(CliLaunch::Gui);
    }

    let profile_argument = positional.first().ok_or(if json {
        CliError::MissingJsonPath
    } else {
        CliError::MissingProfileName
    })?;
    if profile_argument.is_empty() {
        return Err(if json {
            CliError::MissingJsonPath
        } else {
            CliError::MissingProfileName
        });
    }

    let profile = if json {
        ProfileSource::JsonFile(PathBuf::from(profile_argument))
    } else {
        ProfileSource::Name(profile_argument.clone())
    };
    let mod_paths = positional.into_iter().skip(1).map(PathBuf::from).collect();
    Ok(CliLaunch::Run(CliCommand { profile, mod_paths }))
}

pub(super) fn run(plan: &CliPlan, callbacks: &UiCallbacks) -> Result<(), CliError> {
    let command = match plan {
        Ok(CliLaunch::Run(command)) => command,
        Ok(CliLaunch::Gui) => return Err(CliError::NotCliLaunch),
        Err(error) => return Err(error.clone()),
    };

    let (input_path, profile) = match &command.profile {
        ProfileSource::Name(name) => {
            profile::runtime_profile_for_name(name).map_err(CliError::Profile)?
        }
        ProfileSource::JsonFile(path) => {
            profile::runtime_profile_from_file(path).map_err(CliError::Profile)?
        }
    };

    if command.mod_paths.is_empty() {
        run_one(input_path, profile, callbacks);
        return Ok(());
    }

    run_for_mod_paths(&command.mod_paths, profile, callbacks)
}

fn run_one(input_path: PathBuf, profile: RuntimeProfile, callbacks: &UiCallbacks) {
    if let Err(error) = manager::run(input_path, profile, callbacks) {
        manager::report_error(callbacks, &error);
    }
}

fn run_for_mod_paths(
    mod_paths: &[PathBuf],
    profile: RuntimeProfile,
    callbacks: &UiCallbacks,
) -> Result<(), CliError> {
    for mod_path in mod_paths {
        if mod_path.as_os_str().is_empty() {
            return Err(CliError::EmptyModPath);
        }
        let mut single_mod_profile = profile.clone();
        single_mod_profile.optimization_mode = 0;
        run_one(mod_path.clone(), single_mod_profile, callbacks);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{
        ffi::c_void,
        fs,
        path::PathBuf,
        sync::atomic::{AtomicUsize, Ordering},
    };

    use super::{CliError, CliLaunch, ProfileSource, parse_arguments, run_for_mod_paths};
    use crate::{UiCallbacks, profile};

    #[test]
    fn cli_parser_preserves_gui_and_configured_profile_modes() {
        let gui = parse_arguments(&["cao".to_owned(), "SSE".to_owned(), "--json".to_owned()]);
        assert!(matches!(gui, Ok(CliLaunch::Gui)));

        let configured = parse_arguments(&[
            "cao".to_owned(),
            "--cli".to_owned(),
            "SSE".to_owned(),
            "mods".to_owned(),
            "second mod".to_owned(),
        ]);
        let Ok(CliLaunch::Run(command)) = configured else {
            panic!("expected a CLI plan");
        };
        assert!(matches!(command.profile, ProfileSource::Name(ref name) if name == "SSE"));
        assert_eq!(
            command.mod_paths,
            [PathBuf::from("mods"), PathBuf::from("second mod")]
        );
    }

    #[test]
    fn cli_parser_preserves_json_profile_mode_and_option_terminator() {
        let parsed = parse_arguments(&[
            "cao".to_owned(),
            "--cli".to_owned(),
            "--json".to_owned(),
            "profile.json".to_owned(),
            "--".to_owned(),
            "-mod-directory".to_owned(),
        ]);
        let Ok(CliLaunch::Run(command)) = parsed else {
            panic!("expected a CLI plan");
        };
        assert!(
            matches!(command.profile, ProfileSource::JsonFile(ref path) if path == "profile.json")
        );
        assert_eq!(command.mod_paths, [PathBuf::from("-mod-directory")]);
    }

    #[test]
    fn cli_parser_reports_missing_profile_and_unknown_option_errors() {
        assert!(matches!(
            parse_arguments(&["cao".to_owned(), "--cli".to_owned()]),
            Err(CliError::MissingProfileName)
        ));
        assert!(matches!(
            parse_arguments(&["cao".to_owned(), "--cli".to_owned(), "--json".to_owned()]),
            Err(CliError::MissingJsonPath)
        ));
        assert!(matches!(
            parse_arguments(&["cao".to_owned(), "--unknown".to_owned()]),
            Err(CliError::UnknownOption(option)) if option == "--unknown"
        ));
    }

    unsafe extern "C" fn count_files(context: *mut c_void, count: usize) {
        let total = unsafe { &*context.cast::<AtomicUsize>() };
        total.fetch_add(count, Ordering::Relaxed);
    }

    #[test]
    fn supplied_mod_paths_run_independently_as_single_mods() {
        let unique = format!(
            "cao-cli-multi-mod-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let root = std::env::temp_dir().join(unique);
        let first = root.join("first");
        let second = root.join("second");
        fs::create_dir_all(&first).unwrap();
        fs::create_dir_all(&second).unwrap();
        fs::write(first.join("one.txt"), b"one").unwrap();
        fs::write(second.join("two.txt"), b"two").unwrap();

        let profile_json = profile::profile_json(0, 4, &[]).unwrap();
        let profile = profile::runtime_profile_from_json(profile_json.as_bytes()).unwrap();
        let counted = AtomicUsize::new(0);
        let callbacks = UiCallbacks {
            context: (&counted as *const AtomicUsize).cast_mut().cast(),
            stop_requested: None,
            files_counted: Some(count_files),
            file_processed: None,
        };

        run_for_mod_paths(&[first, second], profile, &callbacks).unwrap();
        assert_eq!(counted.load(Ordering::Relaxed), 2);
        fs::remove_dir_all(root).unwrap();
    }
}
