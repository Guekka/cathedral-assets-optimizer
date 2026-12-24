use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    sync::{Mutex, OnceLock},
};

static LOGGER: OnceLock<Mutex<Option<std::fs::File>>> = OnceLock::new();

pub(super) fn init() -> Result<(), String> {
    let logger = LOGGER.get_or_init(|| Mutex::new(None));
    let mut logger = logger
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if logger.is_none() {
        let path = crate::profile::state_directory().join("cao.log");
        fs::create_dir_all(path.parent().expect("log path has a parent"))
            .map_err(|error| format!("failed to create log directory: {error}"))?;
        *logger = Some(
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .map_err(|error| format!("failed to open CAO log file: {error}"))?,
        );
    }
    Ok(())
}

pub(super) fn log(level: u8, message: &str, function: &str, line: u32) -> bool {
    let severity = ["NONE", "FATAL", "ERROR", "WARN", "INFO", "DEBUG", "VERB"]
        .get(level as usize)
        .copied()
        .unwrap_or("NONE");
    let record = format!("{severity} [{function}@{line}] {message}\n");
    let _ = io::stdout().write_all(record.as_bytes());
    if let Some(logger) = LOGGER.get() {
        let mut logger = logger
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(file) = logger.as_mut() {
            return file
                .write_all(record.as_bytes())
                .and_then(|()| file.flush())
                .is_ok();
        }
    }
    false
}
