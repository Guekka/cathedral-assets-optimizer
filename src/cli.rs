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
    Run(String),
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
            Self::Profile(error) | Self::Run(error) => formatter.write_str(error),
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
        return run_one(input_path, profile).map_err(CliError::Run);
    }

    run_for_mod_paths(&command.mod_paths, profile)
}

fn run_one(input_path: PathBuf, profile: RuntimeProfile) -> Result<(), String> {
    manager::run(input_path, profile).inspect_err(|error| manager::report_error(error))
}

fn run_for_mod_paths(mod_paths: &[PathBuf], profile: RuntimeProfile) -> Result<(), CliError> {
    let mut failures = Vec::new();
    for mod_path in mod_paths {
        if mod_path.as_os_str().is_empty() {
            return Err(CliError::EmptyModPath);
        }
        let mut single_mod_profile = profile.clone();
        single_mod_profile.optimization_mode = profile::OptimizationMode::SingleMod;
        if let Err(error) = run_one(mod_path.clone(), single_mod_profile) {
            failures.push(error);
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(CliError::Run(format!(
            "{} mod run(s) failed:\n{}",
            failures.len(),
            failures.join("\n")
        )))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn processing_failures_are_returned_to_the_cli() {
        let profile = crate::profile::default_runtime_profile().unwrap();
        let missing =
            std::env::temp_dir().join(format!("cao-missing-input-{}", std::process::id()));
        assert!(super::run_one(missing, profile).is_err());
    }
}
