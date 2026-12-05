//! Running installers: silent mode first, interactive mode as a fallback.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::detect::InstallerKind;
use crate::error::{InstallError, Result};
use crate::platform::{self, RunOptions};
use crate::progress::{Observer, Phase};

/// How installers are run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallMode {
    /// Silent installation, interactive installation if it fails (when allowed).
    #[default]
    Silent,
    /// The installer window is shown directly, with the target folder prefilled.
    Interactive,
}

/// Program and arguments that start an installer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallerCommand {
    pub program: PathBuf,
    /// Raw command line arguments (passed verbatim to Windows).
    pub arguments: String,
}

/// Target folder without trailing separator (a trailing `\` before a quote would
/// escape it).
fn clean_target(target: &Path) -> String {
    let text = target.to_string_lossy();
    let trimmed = text.trim_end_matches(['\\', '/']);
    if trimmed.ends_with(':') {
        // `C:` alone means "current folder of drive C": keep the root separator.
        format!("{trimmed}\\.")
    } else {
        trimmed.to_owned()
    }
}

/// `msiexec.exe` from the Windows folder.
fn msiexec() -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(|root| PathBuf::from(root).join("System32").join("msiexec.exe"))
        .unwrap_or_else(|| PathBuf::from("msiexec.exe"))
}

/// Command of a silent installation, when the installer supports one.
pub fn silent_command(
    kind: InstallerKind,
    installer: &Path,
    target: &Path,
) -> Option<InstallerCommand> {
    let target = clean_target(target);
    match kind {
        InstallerKind::InnoSetup => Some(InstallerCommand {
            program: installer.to_path_buf(),
            arguments: format!("/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /DIR=\"{target}\""),
        }),
        // `/D` must be the last argument and must not be quoted.
        InstallerKind::Nsis => Some(InstallerCommand {
            program: installer.to_path_buf(),
            arguments: format!("/S /D={target}"),
        }),
        InstallerKind::Msi => Some(InstallerCommand {
            program: msiexec(),
            arguments: format!(
                "/i \"{}\" /qn /norestart INSTALLDIR=\"{target}\"",
                installer.display()
            ),
        }),
        _ => None,
    }
}

/// Command of an interactive installation, with the target folder prefilled when the
/// installer supports it.
pub fn interactive_command(
    kind: InstallerKind,
    installer: &Path,
    target: &Path,
) -> InstallerCommand {
    let target = clean_target(target);
    match kind {
        InstallerKind::InnoSetup => InstallerCommand {
            program: installer.to_path_buf(),
            arguments: format!("/DIR=\"{target}\""),
        },
        InstallerKind::Nsis => InstallerCommand {
            program: installer.to_path_buf(),
            arguments: format!("/D={target}"),
        },
        InstallerKind::Msi => InstallerCommand {
            program: msiexec(),
            arguments: format!("/i \"{}\" INSTALLDIR=\"{target}\"", installer.display()),
        },
        _ => InstallerCommand {
            program: installer.to_path_buf(),
            arguments: String::new(),
        },
    }
}

/// Whether an exit code means success.
pub fn is_success(kind: InstallerKind, code: i64) -> bool {
    match kind {
        // 3010: success, restart required. 1641: success, restart started.
        InstallerKind::Msi => matches!(code, 0 | 3010 | 1641),
        _ => code == 0,
    }
}

/// Whether an exit code means that the user cancelled the installer.
pub fn is_user_cancel(kind: InstallerKind, code: i64) -> bool {
    match kind {
        InstallerKind::InnoSetup => matches!(code, 2 | 5),
        InstallerKind::Nsis => code == 1,
        InstallerKind::Msi => code == 1602,
        _ => false,
    }
}

/// Options of an installer run.
#[derive(Debug, Clone)]
pub struct InstallerOptions {
    pub mode: InstallMode,
    /// Open the installer window when the silent installation fails.
    pub interactive_fallback: bool,
    pub allow_elevation: bool,
    pub run_as_invoker: bool,
    /// Maximum duration of a silent installation.
    pub timeout: Option<Duration>,
}

/// How the installer was run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InstallerRun {
    pub interactive: bool,
    pub elevated: bool,
}

/// Runs an installer into `target`.
pub fn run_installer(
    kind: InstallerKind,
    installer: &Path,
    target: &Path,
    options: &InstallerOptions,
    observer: &dyn Observer,
) -> Result<InstallerRun> {
    let working_dir = installer
        .parent()
        .map_or_else(|| target.to_path_buf(), Path::to_path_buf);
    let mut elevated = false;
    if options.mode == InstallMode::Silent
        && let Some(command) = silent_command(kind, installer, target)
    {
        let run_options = RunOptions {
            allow_elevation: options.allow_elevation,
            run_as_invoker: options.run_as_invoker,
            timeout: options.timeout,
        };
        match platform::run(
            &command.program,
            &command.arguments,
            &working_dir,
            &run_options,
            observer,
            Phase::Installing,
        ) {
            Ok(run) if is_success(kind, run.exit_code) => {
                return Ok(InstallerRun {
                    interactive: false,
                    elevated: run.elevated,
                });
            }
            Ok(run) => {
                tracing::warn!(
                    kind = kind.as_str(),
                    code = run.exit_code,
                    "silent installation failed"
                );
                elevated = run.elevated;
                if !options.interactive_fallback {
                    return Err(InstallError::InstallerFailed(run.exit_code));
                }
            }
            Err(
                error @ (InstallError::Cancelled
                | InstallError::Timeout
                | InstallError::ElevationRefused
                | InstallError::ElevationRequired),
            ) => return Err(error),
            Err(error) => {
                tracing::warn!(kind = kind.as_str(), %error, "silent installation could not run");
                if !options.interactive_fallback {
                    return Err(error);
                }
            }
        }
    } else if options.mode == InstallMode::Silent && !options.interactive_fallback {
        // No silent mode for this installer and no window allowed.
        return Err(InstallError::Launch(
            "this installer has no silent mode".to_owned(),
        ));
    }

    let command = interactive_command(kind, installer, target);
    let run_options = RunOptions {
        allow_elevation: options.allow_elevation,
        run_as_invoker: options.run_as_invoker,
        timeout: None,
    };
    let run = platform::run(
        &command.program,
        &command.arguments,
        &working_dir,
        &run_options,
        observer,
        Phase::InstallingInteractive,
    )?;
    if is_success(kind, run.exit_code) {
        Ok(InstallerRun {
            interactive: true,
            elevated: elevated || run.elevated,
        })
    } else if is_user_cancel(kind, run.exit_code) {
        Err(InstallError::Cancelled)
    } else {
        Err(InstallError::InstallerFailed(run.exit_code))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silent_commands() {
        let target = Path::new(r"D:\Games\My Game");
        let inno = silent_command(
            InstallerKind::InnoSetup,
            Path::new(r"C:\dl\setup.exe"),
            target,
        )
        .unwrap();
        assert_eq!(
            inno.arguments,
            r#"/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /DIR="D:\Games\My Game""#
        );
        let nsis = silent_command(InstallerKind::Nsis, Path::new("setup.exe"), target).unwrap();
        assert_eq!(nsis.arguments, r"/S /D=D:\Games\My Game");
        let msi = silent_command(InstallerKind::Msi, Path::new(r"C:\dl\game.msi"), target).unwrap();
        assert!(
            msi.program
                .to_string_lossy()
                .to_lowercase()
                .ends_with("msiexec.exe")
        );
        assert_eq!(
            msi.arguments,
            r#"/i "C:\dl\game.msi" /qn /norestart INSTALLDIR="D:\Games\My Game""#
        );
        assert_eq!(
            silent_command(InstallerKind::OtherInstaller, Path::new("x.exe"), target),
            None
        );
    }

    #[test]
    fn trailing_separators_are_removed() {
        let nsis = silent_command(
            InstallerKind::Nsis,
            Path::new("setup.exe"),
            Path::new(r"D:\Games\Game\"),
        )
        .unwrap();
        assert_eq!(nsis.arguments, r"/S /D=D:\Games\Game");
        let inno = interactive_command(
            InstallerKind::InnoSetup,
            Path::new("setup.exe"),
            Path::new(r"E:\"),
        );
        assert_eq!(inno.arguments, r#"/DIR="E:\.""#);
    }

    #[test]
    fn interactive_commands() {
        let target = Path::new(r"D:\Games\Game");
        assert_eq!(
            interactive_command(InstallerKind::Nsis, Path::new("setup.exe"), target).arguments,
            r"/D=D:\Games\Game"
        );
        assert_eq!(
            interactive_command(
                InstallerKind::OtherInstaller,
                Path::new("setup.exe"),
                target
            )
            .arguments,
            ""
        );
    }

    #[test]
    fn exit_codes() {
        assert!(is_success(InstallerKind::Msi, 3010));
        assert!(!is_success(InstallerKind::InnoSetup, 3010));
        assert!(is_user_cancel(InstallerKind::InnoSetup, 5));
        assert!(is_user_cancel(InstallerKind::Msi, 1602));
        assert!(!is_user_cancel(InstallerKind::OtherInstaller, 1));
    }
}
