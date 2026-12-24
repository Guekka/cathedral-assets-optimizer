use std::{fmt, path::PathBuf};

use crate::{RuntimeProfile, manager, profile};

#[derive(Debug)]
enum ProfileSource {
    Name(String),
    JsonFile(PathBuf),
}

#[derive(Debug)]
pub(super) struct CliCommand {
    profile: ProfileSource,
    mod_paths: Vec<PathBuf>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum CliError {
    CliRequired,
    UnknownOption(String),
    MissingProfileName,
    MissingJsonPath,
    Profile(String),
    EmptyModPath,
}

impl fmt::Display for CliError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CliRequired => {
                formatter.write_str("Pass --cli to run CAO from the command line.")
            }
            Self::UnknownOption(option) => write!(formatter, "Unknown option '{option}'."),
            Self::MissingProfileName => {
                formatter.write_str("Profile name is required when using --cli")
            }
            Self::MissingJsonPath => {
                formatter.write_str("Profile JSON path is required when using --json")
            }
            Self::Profile(error) => formatter.write_str(error),
            Self::EmptyModPath => formatter.write_str("Mod paths cannot be empty"),
        }
    }
}

pub(super) fn parse_arguments(arguments: &[String]) -> Result<CliCommand, CliError> {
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
        return Err(CliError::CliRequired);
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
    Ok(CliCommand { profile, mod_paths })
}

pub(super) fn run(command: &CliCommand) -> Result<(), CliError> {
    let (input_path, profile) = match &command.profile {
        ProfileSource::Name(name) => profile::runtime_profile_for_name(name),
        ProfileSource::JsonFile(path) => profile::runtime_profile_from_file(path),
    }
    .map_err(CliError::Profile)?;

    if command.mod_paths.is_empty() {
        if input_path.as_os_str().is_empty() {
            return Err(CliError::Profile(
                "Profile has no saved input folder; pass one or more mod-directory paths."
                    .to_owned(),
            ));
        }
        run_one(input_path, profile);
        return Ok(());
    }

    run_for_mod_paths(&command.mod_paths, profile)
}

fn run_one(input_path: PathBuf, profile: RuntimeProfile) {
    if let Err(error) = manager::run(input_path, profile) {
        manager::report_error(&error);
    }
}

fn run_for_mod_paths(mod_paths: &[PathBuf], profile: RuntimeProfile) -> Result<(), CliError> {
    for mod_path in mod_paths {
        if mod_path.as_os_str().is_empty() {
            return Err(CliError::EmptyModPath);
        }
        let mut single_mod_profile = profile.clone();
        single_mod_profile.optimization_mode = profile::OptimizationMode::SingleMod;
        run_one(mod_path.clone(), single_mod_profile);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{CliError, ProfileSource, parse_arguments};

    #[test]
    fn parser_reads_configured_profile_and_multiple_mod_paths() {
        let parsed = parse_arguments(&[
            "cao".to_owned(),
            "--cli".to_owned(),
            "SSE".to_owned(),
            "mods".to_owned(),
            "second mod".to_owned(),
        ])
        .expect("parse CLI arguments");
        assert!(matches!(parsed.profile, ProfileSource::Name(ref name) if name == "SSE"));
        assert_eq!(
            parsed.mod_paths,
            [PathBuf::from("mods"), PathBuf::from("second mod")]
        );
    }

    #[test]
    fn parser_reads_json_profile_and_honors_option_terminator() {
        let parsed = parse_arguments(&[
            "cao".to_owned(),
            "--cli".to_owned(),
            "--json".to_owned(),
            "profile.json".to_owned(),
            "--".to_owned(),
            "-mod-directory".to_owned(),
        ])
        .expect("parse JSON CLI arguments");
        assert!(
            matches!(parsed.profile, ProfileSource::JsonFile(ref path) if path == "profile.json")
        );
        assert_eq!(parsed.mod_paths, [PathBuf::from("-mod-directory")]);
    }

    #[test]
    fn parser_requires_cli_mode_and_reports_invalid_arguments() {
        assert_eq!(
            parse_arguments(&["cao".to_owned()]).unwrap_err(),
            CliError::CliRequired
        );
        assert_eq!(
            parse_arguments(&["cao".to_owned(), "--cli".to_owned()]).unwrap_err(),
            CliError::MissingProfileName
        );
        assert_eq!(
            parse_arguments(&["cao".to_owned(), "--cli".to_owned(), "--json".to_owned()])
                .unwrap_err(),
            CliError::MissingJsonPath
        );
        assert!(matches!(
            parse_arguments(&["cao".to_owned(), "--unknown".to_owned()]),
            Err(CliError::UnknownOption(option)) if option == "--unknown"
        ));
    }
}
