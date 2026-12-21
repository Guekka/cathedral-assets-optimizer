use std::{env, path::PathBuf};

use tinyfiledialogs::{MessageBoxIcon, YesNo, message_box_ok, message_box_yes_no};

use crate::{logger, manager, profile};

pub(super) fn run_current_folder() {
    let folder = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let prompt = format!(
        "Run the current folder with the default FNV profile?\n\n{}",
        folder.display()
    );
    if message_box_yes_no(
        "Cathedral Assets Optimizer",
        &prompt,
        MessageBoxIcon::Question,
        YesNo::No,
    ) != YesNo::Yes
    {
        return;
    }

    let result = (|| {
        logger::init()?;
        manager::run(folder, profile::default_runtime_profile()?)
    })();
    let (message, icon) = result.map_or_else(
        |error| (error, MessageBoxIcon::Error),
        |_| {
            (
                "Finished processing the current folder.".to_owned(),
                MessageBoxIcon::Info,
            )
        },
    );
    message_box_ok("Cathedral Assets Optimizer", &message, icon);
}
