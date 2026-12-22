use std::{
    error::Error,
    fmt, fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};

use crate::Game;

const LE_TO_SE: u8 = 1;
const SE_TO_LE: u8 = 2;

#[derive(Debug)]
/// Errors raised while locating or running a Havok animation converter.
pub enum AnimError {
    NoAppropriateExe,
    ExeFailed,
    NoExeFound,
    OsNotSupported,
    NoOutputFile,
    Io(io::Error),
}

impl fmt::Display for AnimError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoAppropriateExe => {
                formatter.write_str("no appropriate animation converter found")
            }
            Self::ExeFailed => formatter.write_str("animation converter failed"),
            Self::NoExeFound => formatter.write_str("no animation converter found"),
            Self::OsNotSupported => {
                formatter.write_str("animation converter is not supported on this operating system")
            }
            Self::NoOutputFile => {
                formatter.write_str("animation converter did not produce an output file")
            }
            Self::Io(error) => fmt::Display::fmt(error, formatter),
        }
    }
}

impl Error for AnimError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::NoAppropriateExe
            | Self::ExeFailed
            | Self::NoExeFound
            | Self::OsNotSupported
            | Self::NoOutputFile => None,
        }
    }
}

impl From<io::Error> for AnimError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// An available set of external tools for converting Havok animation files.
#[derive(Clone, Debug)]
pub struct AnimExe {
    exe_dir: PathBuf,
    available: u8,
}

#[derive(Clone, Copy)]
enum ToolKind {
    LeToSe,
    SeToLe,
}

impl ToolKind {
    const fn mask(self) -> u8 {
        match self {
            Self::LeToSe => LE_TO_SE,
            Self::SeToLe => SE_TO_LE,
        }
    }

    const fn executable_name(self) -> &'static str {
        match self {
            Self::LeToSe if cfg!(unix) => "hkx32to64",
            Self::LeToSe => "hkx32to64.exe",
            Self::SeToLe => "hkx64to32.exe",
        }
    }

    const fn input_file_name() -> &'static str {
        "input.hkx"
    }

    const fn output_file_name(self) -> &'static str {
        match self {
            Self::LeToSe => "OUTFILE64.hkx",
            Self::SeToLe => "OUTFILE32.hkx",
        }
    }

    const fn required_files(self) -> &'static [&'static str] {
        match self {
            Self::LeToSe if cfg!(unix) => &["hkx32to64.exe"],
            Self::LeToSe => &[],
            Self::SeToLe => &["filters", "hctFilterManager.dll", "32ref.hko"],
        }
    }

    const fn is_os_supported(self) -> bool {
        match self {
            Self::LeToSe => true,
            Self::SeToLe => !cfg!(unix),
        }
    }

    const fn for_game(game: Game) -> Option<Self> {
        match game {
            Game::Sle => Some(Self::SeToLe),
            Game::Sse => Some(Self::LeToSe),
            _ => None,
        }
    }
}

impl AnimExe {
    /// Detects supported animation converters under `exe_dir`.
    ///
    /// # Errors
    /// Returns an error if no converter is present or `exe_dir` cannot be resolved.
    pub fn detect(exe_dir: impl AsRef<Path>) -> Result<Self, AnimError> {
        let exe_dir = absolute(exe_dir.as_ref())?;
        let mut available = 0;
        for tool in [ToolKind::LeToSe, ToolKind::SeToLe] {
            if exe_dir.join(tool.executable_name()).exists() {
                available |= tool.mask();
            }
        }

        if available == 0 {
            return Err(AnimError::NoExeFound);
        }
        Ok(Self { exe_dir, available })
    }

    /// Converts an input file and writes the converted animation to `output`.
    ///
    /// # Errors
    /// Returns an error if the requested converter is unavailable or conversion fails.
    pub fn convert_file(
        &self,
        target_game: Game,
        input: impl AsRef<Path>,
        output: impl AsRef<Path>,
    ) -> Result<(), AnimError> {
        let input = input.as_ref();
        let (working_dir, output_path) = self.convert_impl(target_game, |input_path| {
            remove_if_exists(input_path)?;
            fs::copy(input, input_path)?;
            Ok(())
        })?;

        let output = output.as_ref();
        remove_if_exists(output)?;
        fs::copy(&output_path, output)?;
        drop(working_dir);
        Ok(())
    }

    /// Converts NIF animation bytes and returns the converted file.
    ///
    /// # Errors
    /// Returns an error if the requested converter is unavailable or conversion fails.
    pub fn convert_bytes(&self, target_game: Game, input: &[u8]) -> Result<Vec<u8>, AnimError> {
        let (working_dir, output_path) = self.convert_impl(target_game, |input_path| {
            remove_if_exists(input_path)?;
            fs::write(input_path, input)?;
            Ok(())
        })?;
        let output = fs::read(output_path)?;
        drop(working_dir);
        Ok(output)
    }

    fn convert_impl(
        &self,
        target_game: Game,
        write_input: impl FnOnce(&Path) -> Result<(), AnimError>,
    ) -> Result<(WorkingDirectory, PathBuf), AnimError> {
        let tool = ToolKind::for_game(target_game).ok_or(AnimError::NoAppropriateExe)?;
        if self.available & tool.mask() == 0 {
            return Err(AnimError::NoAppropriateExe);
        }
        if !tool.is_os_supported() {
            return Err(AnimError::OsNotSupported);
        }

        let working_dir = WorkingDirectory::create()?;
        prepare_input_folder(&working_dir.0, &self.exe_dir, tool)?;
        let input_path = working_dir.0.join(ToolKind::input_file_name());
        write_input(&input_path)?;
        run_tool(&self.exe_dir, &working_dir.0, tool)?;

        let output_path = working_dir.0.join(tool.output_file_name());
        if !output_path.exists() {
            return Err(AnimError::NoOutputFile);
        }
        Ok((working_dir, output_path))
    }
}

static WORKING_DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

struct WorkingDirectory(PathBuf);

impl WorkingDirectory {
    fn create() -> Result<Self, AnimError> {
        let temp_dir = std::env::temp_dir();
        loop {
            let id = WORKING_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = temp_dir.join(format!("TEMPDIR_btu__hkx{}_{}", std::process::id(), id));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.into()),
            }
        }
    }
}

impl Drop for WorkingDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn absolute(path: &Path) -> Result<PathBuf, AnimError> {
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    Ok(std::env::current_dir()?.join(path))
}

fn prepare_input_folder(
    working_dir: &Path,
    exe_dir: &Path,
    tool: ToolKind,
) -> Result<(), AnimError> {
    for required in tool.required_files() {
        link_or_copy(&exe_dir.join(required), &working_dir.join(required))?;
    }
    Ok(())
}

fn link_or_copy(source: &Path, destination: &Path) -> io::Result<()> {
    if destination.exists() {
        return Ok(());
    }
    if source.is_dir() {
        fs::create_dir_all(destination)?;
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            link_or_copy(&entry.path(), &destination.join(entry.file_name()))?;
        }
        return Ok(());
    }

    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }
    match fs::hard_link(source, destination) {
        Ok(()) => Ok(()),
        Err(_) => fs::copy(source, destination).map(|_| ()),
    }
}

fn remove_if_exists(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn run_tool(exe_dir: &Path, working_dir: &Path, tool: ToolKind) -> Result<(), AnimError> {
    let mut command = Command::new(exe_dir.join(tool.executable_name()));
    command
        .current_dir(working_dir)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .arg(ToolKind::input_file_name());
    if matches!(tool, ToolKind::SeToLe) {
        command.args(["-s", "32ref.hko"]);
    }

    let mut child = command.spawn()?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = child.try_wait()? {
            return status.success().then_some(()).ok_or(AnimError::ExeFailed);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(AnimError::ExeFailed);
        }
        thread::sleep(Duration::from_millis(10));
    }
}
