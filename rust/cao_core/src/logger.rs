use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

const LOG_FILE_NAME: &str = "cao.log";
const MAX_FILE_SIZE: u64 = 1_000_000;
const MAX_FILES: usize = 20;

#[cfg(windows)]
#[repr(C)]
struct WinSystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLocalTime(local_time: *mut WinSystemTime);
    fn GetCurrentThreadId() -> u32;
}

static LOGGER: OnceLock<Mutex<Option<FileLogger>>> = OnceLock::new();

struct FileLogger {
    path: PathBuf,
    file: Option<File>,
    file_size: u64,
}

impl FileLogger {
    fn open(path: PathBuf) -> io::Result<Self> {
        roll_log_files(&path, MAX_FILES)?;
        let file = open_log_file(&path)?;
        let file_size = file.metadata()?.len();
        Ok(Self {
            path,
            file: Some(file),
            file_size,
        })
    }

    fn write_line(&mut self, line: &[u8]) -> io::Result<()> {
        if self.file_size > MAX_FILE_SIZE {
            if let Some(mut file) = self.file.take() {
                file.flush()?;
            }
            roll_log_files(&self.path, MAX_FILES)?;
            let file = open_log_file(&self.path)?;
            self.file_size = file.metadata()?.len();
            self.file = Some(file);
        }

        let file = self
            .file
            .as_mut()
            .ok_or_else(|| io::Error::other("CAO log file is closed"))?;
        file.write_all(line)?;
        file.flush()?;
        self.file_size += line.len() as u64;
        Ok(())
    }
}

pub(super) fn init() -> Result<(), String> {
    let logger = LOGGER.get_or_init(|| Mutex::new(None));
    let mut logger = logger
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if logger.is_some() {
        return Ok(());
    }

    let directory = crate::profile::state_directory();
    fs::create_dir_all(&directory).map_err(|error| {
        format!(
            "failed to create log directory {}: {error}",
            directory.display()
        )
    })?;
    *logger = Some(
        FileLogger::open(directory.join(LOG_FILE_NAME))
            .map_err(|error| format!("failed to open CAO log file: {error}"))?,
    );
    drop(logger);
    log(6, "Logging initialized", module_path!(), line!());
    Ok(())
}

pub(super) fn log(level: u8, message: &str, function: &str, line_number: u32) -> bool {
    let Some(logger) = LOGGER.get() else {
        return false;
    };
    let line = format_log_line(
        level,
        message,
        function,
        line_number,
        local_timestamp(),
        thread_id(),
    );
    let mut logger = logger
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(logger) = logger.as_mut() else {
        return false;
    };
    if let Err(error) = logger.write_line(line.as_bytes()) {
        let _ = writeln!(io::stderr(), "failed to write CAO log: {error}");
        return false;
    }

    let mut console = io::stdout().lock();
    let _ = console.write_all(line.as_bytes());
    let _ = console.flush();
    true
}

fn format_log_line(
    level: u8,
    message: &str,
    function: &str,
    line_number: u32,
    timestamp: String,
    thread_id: u32,
) -> String {
    let severity = match level {
        1 => "FATAL",
        2 => "ERROR",
        3 => "WARN",
        4 => "INFO",
        5 => "DEBUG",
        6 => "VERB",
        _ => "NONE",
    };
    format!("{timestamp} {severity:<5} [{thread_id}] [{function}@{line_number}] {message}|\n")
}

fn open_log_file(path: &Path) -> io::Result<File> {
    OpenOptions::new().create(true).append(true).open(path)
}

fn backup_path(path: &Path, file_number: usize) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let extension = path.extension().map(|value| value.to_string_lossy());
    let name = match extension {
        Some(extension) => format!("{stem}.{file_number}.{extension}"),
        None => format!("{stem}.{file_number}"),
    };
    path.with_file_name(name)
}

fn remove_if_exists(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn roll_log_files(path: &Path, max_files: usize) -> io::Result<()> {
    if max_files < 2 {
        return Ok(());
    }
    remove_if_exists(&backup_path(path, max_files - 1))?;
    for file_number in (1..max_files - 1).rev() {
        let current = backup_path(path, file_number);
        if current.exists() {
            fs::rename(&current, backup_path(path, file_number + 1))?;
        }
    }
    if path.exists() {
        fs::rename(path, backup_path(path, 1))?;
    }
    Ok(())
}

fn local_timestamp() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    #[cfg(unix)]
    let (year, month, day, hour, minute, second, milliseconds) = {
        let seconds = now.as_secs() as libc::time_t;
        let mut local = std::mem::MaybeUninit::<libc::tm>::zeroed();
        let converted = unsafe { libc::localtime_r(&seconds, local.as_mut_ptr()) };
        if converted.is_null() {
            return format!("1970-01-01 00:00:00.{:03}", now.subsec_millis());
        }
        let local = unsafe { local.assume_init() };
        (
            local.tm_year + 1900,
            local.tm_mon + 1,
            local.tm_mday,
            local.tm_hour,
            local.tm_min,
            local.tm_sec,
            now.subsec_millis(),
        )
    };
    #[cfg(windows)]
    let (year, month, day, hour, minute, second, milliseconds) = {
        let mut local = WinSystemTime {
            year: 0,
            month: 0,
            day_of_week: 0,
            day: 0,
            hour: 0,
            minute: 0,
            second: 0,
            milliseconds: 0,
        };
        unsafe { GetLocalTime(&mut local) };
        (
            i32::from(local.year),
            i32::from(local.month),
            i32::from(local.day),
            i32::from(local.hour),
            i32::from(local.minute),
            i32::from(local.second),
            u32::from(local.milliseconds),
        )
    };
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}.{milliseconds:03}")
}

#[cfg(target_os = "linux")]
fn thread_id() -> u32 {
    unsafe { libc::syscall(libc::SYS_gettid) as u32 }
}

#[cfg(target_os = "macos")]
fn thread_id() -> u32 {
    let mut thread_id = 0_u64;
    unsafe { libc::pthread_threadid_np(libc::pthread_self(), &mut thread_id) };
    thread_id as u32
}

#[cfg(target_os = "windows")]
fn thread_id() -> u32 {
    unsafe extern "system" {
        fn GetCurrentThreadId() -> u32;
    }
    unsafe { GetCurrentThreadId() }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn thread_id() -> u32 {
    0
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicUsize, Ordering},
    };

    use super::{backup_path, format_log_line, roll_log_files};

    #[test]
    fn log_format_keeps_the_progress_window_record_shape() {
        let formatted = format_log_line(
            4,
            "hello",
            "example",
            17,
            "2026-01-02 03:04:05.006".into(),
            42,
        );
        assert_eq!(
            formatted,
            "2026-01-02 03:04:05.006 INFO  [42] [example@17] hello|\n"
        );
        assert_eq!(&formatted[..24], "2026-01-02 03:04:05.006 ");
    }

    #[test]
    fn log_rotation_keeps_twenty_files_and_moves_newest_to_one() {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let directory = std::env::temp_dir().join(format!(
            "cao-rust-log-rotation-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&directory).unwrap();
        let current = directory.join("cao.log");
        fs::write(&current, b"current").unwrap();
        fs::write(backup_path(&current, 1), b"backup-1").unwrap();
        fs::write(backup_path(&current, 18), b"backup-18").unwrap();
        fs::write(backup_path(&current, 19), b"oldest").unwrap();

        roll_log_files(&current, 20).unwrap();
        assert_eq!(fs::read(backup_path(&current, 1)).unwrap(), b"current");
        assert_eq!(fs::read(backup_path(&current, 2)).unwrap(), b"backup-1");
        assert_eq!(fs::read(backup_path(&current, 19)).unwrap(), b"backup-18");
        assert!(!backup_path(&current, 20).exists());
        fs::remove_dir_all(PathBuf::from(directory)).unwrap();
    }
}
