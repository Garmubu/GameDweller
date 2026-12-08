//! Box management with the Sandboxie command line tools (`SbieIni.exe`, `Start.exe`).

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use crate::config::{BoxConfig, is_gamedweller_box, is_valid_box_name};
use crate::error::{Result, SandboxError};

/// Maximum duration of a configuration command.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(30);

/// Maximum duration of the deletion of a box content.
const DELETE_TIMEOUT: Duration = Duration::from_secs(120);

/// Exit code of a program that Sandboxie terminated before it really started
/// (`DBG_TERMINATE_PROCESS`): it happens when a program is started while the previous
/// programs of the box are closing. Such a start should be retried.
pub const TERMINATED_AT_START: i32 = 0x4001_0004;

/// How a program is started in a box.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StartOptions {
    /// `Start.exe` waits for the program and returns its exit code.
    pub wait: bool,
    /// Ask the program not to show its main window.
    pub hide_window: bool,
}

/// Command line tools of a Sandboxie installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sandboxie {
    root: PathBuf,
}

/// Parses the output of `Start.exe /listpids` (count, then one id per line).
pub fn parse_pid_list(output: &str) -> Vec<u32> {
    let mut lines = output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    let count = lines
        .next()
        .and_then(|line| line.parse::<usize>().ok())
        .unwrap_or(0);
    lines
        .filter_map(|line| line.parse::<u32>().ok())
        .take(count)
        .collect()
}

#[cfg(windows)]
fn command(program: &Path) -> Command {
    use std::os::windows::process::CommandExt;
    /// `CREATE_NO_WINDOW`.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut command = Command::new(program);
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

#[cfg(not(windows))]
fn command(program: &Path) -> Command {
    Command::new(program)
}

/// Waits for a child process with a time limit, collecting its output.
fn wait_output(program: &Path, mut child: Child, timeout: Duration) -> Result<Output> {
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => {
                return child
                    .wait_with_output()
                    .map_err(|error| SandboxError::Command {
                        program: program.display().to_string(),
                        message: error.to_string(),
                    });
            }
            Ok(None) if started.elapsed() > timeout => {
                let _ = child.kill();
                return Err(SandboxError::Timeout);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(error) => {
                return Err(SandboxError::Command {
                    program: program.display().to_string(),
                    message: error.to_string(),
                });
            }
        }
    }
}

impl Sandboxie {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Sandboxie { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn start_exe(&self) -> PathBuf {
        self.root.join("Start.exe")
    }

    pub fn sbieini_exe(&self) -> PathBuf {
        self.root.join("SbieIni.exe")
    }

    fn run<I, S>(&self, program: &Path, arguments: I, timeout: Duration) -> Result<Output>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let child = command(program)
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| SandboxError::Command {
                program: program.display().to_string(),
                message: error.to_string(),
            })?;
        wait_output(program, child, timeout)
    }

    fn sbieini(&self, arguments: &[&str]) -> Result<String> {
        let program = self.sbieini_exe();
        let output = self.run(&program, arguments, COMMAND_TIMEOUT)?;
        if !output.status.success() {
            return Err(SandboxError::Command {
                program: format!("SbieIni.exe {}", arguments.first().copied().unwrap_or("")),
                message: format!(
                    "exit status {}: {}",
                    output.status.code().unwrap_or(-1),
                    String::from_utf8_lossy(&output.stderr).trim()
                ),
            });
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    }

    fn check_name(name: &str) -> Result<()> {
        if is_valid_box_name(name) {
            Ok(())
        } else {
            Err(SandboxError::InvalidBoxName(name.to_owned()))
        }
    }

    /// Value of a setting as Sandboxie currently sees it.
    pub fn query(&self, section: &str, setting: &str) -> Result<String> {
        self.sbieini(&["query", section, setting])
    }

    /// Creates (or recreates) a box with the given configuration.
    ///
    /// Folders are given to Sandboxie with their long names: the driver matches paths
    /// with their long form, so a short name (`RUNNER~1`) would break the box.
    pub fn create_box(&self, name: &str, config: &BoxConfig) -> Result<()> {
        Self::check_name(name)?;
        std::fs::create_dir_all(&config.root)
            .map_err(|error| SandboxError::io(&config.root, error))?;
        let config = BoxConfig {
            root: long_path(&config.root),
            read_only: config
                .read_only
                .iter()
                .map(|path| long_path(path))
                .collect(),
            block_internet: config.block_internet,
        };
        // Start from an empty section.
        let _ = self.sbieini(&["set", name, "*", ""]);
        let mut written: Vec<&str> = Vec::new();
        for setting in config.settings() {
            let operation = if written.contains(&setting.name) {
                "append"
            } else {
                "set"
            };
            self.sbieini(&[operation, name, setting.name, &setting.value])?;
            written.push(setting.name);
        }
        let enabled = self.query(name, "Enabled")?;
        if !enabled
            .lines()
            .any(|line| line.trim().eq_ignore_ascii_case("y"))
        {
            return Err(SandboxError::Command {
                program: "SbieIni.exe".to_owned(),
                message: format!("the box {name} was not created"),
            });
        }
        tracing::info!(box_name = name, "sandbox box created");
        Ok(())
    }

    /// Starts a program in a box. The returned process is `Start.exe`; with
    /// [`StartOptions::wait`], it exits with the exit code of the program.
    pub fn start_in_box(
        &self,
        name: &str,
        program: &Path,
        arguments: &[String],
        options: StartOptions,
    ) -> Result<Child> {
        Self::check_name(name)?;
        let start = self.start_exe();
        let mut command = command(&start);
        command.arg(format!("/box:{name}")).arg("/silent");
        if options.wait {
            command.arg("/wait");
        }
        if options.hide_window {
            command.arg("/hide_window");
        }
        command
            .arg(program)
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| SandboxError::Command {
                program: start.display().to_string(),
                message: error.to_string(),
            })
    }

    /// Asks Sandboxie to stop every program of a box.
    pub fn terminate(&self, name: &str) -> Result<()> {
        Self::check_name(name)?;
        self.run(
            &self.start_exe(),
            [format!("/box:{name}"), "/terminate".to_owned()],
            COMMAND_TIMEOUT,
        )?;
        Ok(())
    }

    /// Process ids of the programs running in a box.
    pub fn list_pids(&self, name: &str) -> Result<Vec<u32>> {
        Self::check_name(name)?;
        let output = self.run(
            &self.start_exe(),
            [format!("/box:{name}"), "/listpids".to_owned()],
            COMMAND_TIMEOUT,
        )?;
        Ok(parse_pid_list(&String::from_utf8_lossy(&output.stdout)))
    }

    /// Stops the programs of a box, deletes its content and its configuration.
    /// `content_root` is the folder given as [`BoxConfig::root`].
    pub fn remove_box(&self, name: &str, content_root: &Path) -> Result<()> {
        Self::check_name(name)?;
        if let Err(error) = self.terminate(name) {
            tracing::warn!(box_name = name, %error, "could not stop the box programs");
        }
        // Programs may take a moment to exit.
        for _ in 0..20 {
            match self.list_pids(name) {
                Ok(pids) if pids.is_empty() => break,
                Ok(_) => std::thread::sleep(Duration::from_millis(250)),
                Err(_) => break,
            }
        }
        let deletion = self.run(
            &self.start_exe(),
            [format!("/box:{name}"), "delete_sandbox_silent".to_owned()],
            DELETE_TIMEOUT,
        );
        if let Err(error) = &deletion {
            tracing::warn!(box_name = name, %error, "Sandboxie could not delete the box content");
        }
        let removed = self.sbieini(&["set", name, "*", ""]);
        cleanup_box_folders(content_root, Some(name));
        removed.map(|_| ())
    }

    /// Asks Sandboxie to reload its configuration.
    pub fn reload(&self) -> Result<()> {
        self.run(&self.start_exe(), ["/reload"], COMMAND_TIMEOUT)?;
        Ok(())
    }

    /// Boxes created by GameDweller that are still configured (left by an interrupted
    /// test).
    pub fn leftover_boxes(&self) -> Result<Vec<String>> {
        let sections = self.sbieini(&["query", "*"])?;
        Ok(sections
            .lines()
            .map(str::trim)
            .filter(|name| is_gamedweller_box(name))
            .map(str::to_owned)
            .collect())
    }
}

/// Full path with long folder names, without the `\\?\` prefix added by
/// `canonicalize` (the path is returned unchanged when it does not exist).
pub fn long_path(path: &Path) -> PathBuf {
    let Ok(canonical) = std::fs::canonicalize(path) else {
        return path.to_path_buf();
    };
    let text = canonical.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        canonical
    }
}

/// Removes the folders of GameDweller boxes left under `content_root` (all of them, or
/// only those of `name`), including folders renamed by Sandboxie for deletion.
pub fn cleanup_box_folders(content_root: &Path, name: Option<&str>) {
    let Ok(entries) = std::fs::read_dir(content_root) else {
        return;
    };
    for entry in entries.flatten() {
        let folder = entry.file_name().to_string_lossy().into_owned();
        let box_part = folder.strip_prefix("__Delete_").unwrap_or(&folder);
        let matches = match name {
            Some(name) => {
                box_part == name
                    || box_part
                        .strip_prefix(name)
                        .is_some_and(|rest| rest.starts_with('_'))
            }
            None => box_part.starts_with(crate::config::BOX_PREFIX),
        };
        if matches
            && entry.file_type().is_ok_and(|kind| kind.is_dir())
            && let Err(error) = std::fs::remove_dir_all(entry.path())
        {
            tracing::warn!(folder, %error, "could not remove a box folder");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pid_lists() {
        assert_eq!(
            parse_pid_list("3\r\n3036\r\n2136\r\n384\r\n"),
            vec![3036, 2136, 384]
        );
        assert_eq!(parse_pid_list("0\r\n"), Vec::<u32>::new());
        assert_eq!(parse_pid_list(""), Vec::<u32>::new());
        assert_eq!(parse_pid_list("1\n42\n99\n"), vec![42]);
    }

    #[test]
    fn cleanup_only_touches_matching_folders() {
        let root = std::env::temp_dir().join(format!("gd-sbie-clean-{}", std::process::id()));
        for folder in [
            "GD_Test_1",
            "__Delete_GD_Test_1_01C4012345678912",
            "GD_Test_12",
            "DefaultBox",
        ] {
            std::fs::create_dir_all(root.join(folder).join("drive")).unwrap();
        }
        cleanup_box_folders(&root, Some("GD_Test_1"));
        assert!(!root.join("GD_Test_1").exists());
        assert!(!root.join("__Delete_GD_Test_1_01C4012345678912").exists());
        assert!(root.join("GD_Test_12").exists());
        cleanup_box_folders(&root, None);
        assert!(!root.join("GD_Test_12").exists());
        assert!(root.join("DefaultBox").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
