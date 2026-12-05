//! Launching installed games: the process tree is followed with a Job object and the
//! play time is accumulated.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use gd_core::installations;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::error::{CommandError, CommandResult};
use crate::events;
use crate::state::AppState;

/// Interval between two checks of a running game.
const POLL_INTERVAL: Duration = Duration::from_secs(1);

/// The play time is saved at least this often while a game runs.
const FLUSH_INTERVAL_SECS: u64 = 60;

/// Payload of the `game-running` event.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameRunning {
    pub game_id: i64,
    pub running: bool,
}

/// Games started from GameDweller, with their start time (ms).
#[derive(Default)]
pub struct RunningGames {
    games: Mutex<HashMap<i64, i64>>,
}

impl RunningGames {
    fn lock(&self) -> MutexGuard<'_, HashMap<i64, i64>> {
        self.games
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn insert(&self, game_id: i64) -> bool {
        let mut games = self.lock();
        if games.contains_key(&game_id) {
            return false;
        }
        games.insert(game_id, gd_core::time::now_ms());
        true
    }

    fn remove(&self, game_id: i64) {
        self.lock().remove(&game_id);
    }

    pub fn list(&self) -> Vec<i64> {
        let mut games: Vec<i64> = self.lock().keys().copied().collect();
        games.sort_unstable();
        games
    }
}

/// Absolute path of an installation executable (stored relative to the folder, with
/// `/` separators, or absolute).
pub fn executable_path(install_path: &str, executable: &str) -> PathBuf {
    let native = executable.replace('/', std::path::MAIN_SEPARATOR_STR);
    let path = Path::new(&native);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        Path::new(install_path).join(path)
    }
}

#[cfg(windows)]
mod imp {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_TIMEOUT};
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
        JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
        QueryInformationJobObject, SetInformationJobObject,
    };
    use windows::Win32::System::Threading::{
        CREATE_SUSPENDED, CreateProcessW, PROCESS_INFORMATION, ResumeThread, STARTUPINFOW,
        WaitForSingleObject,
    };
    use windows::Win32::UI::Shell::{
        SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
        ShellExecuteExW,
    };
    use windows::core::{HRESULT, PCWSTR, PWSTR};

    /// `ERROR_ELEVATION_REQUIRED`.
    const ELEVATION_REQUIRED: u32 = 740;
    /// `SW_SHOWNORMAL`.
    const SHOW_NORMAL: i32 = 1;

    fn wide(value: &OsStr) -> Vec<u16> {
        value.encode_wide().chain(std::iter::once(0)).collect()
    }

    struct Owned(HANDLE);

    impl Drop for Owned {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: the handle is owned and closed once.
                let _ = unsafe { CloseHandle(self.0) };
            }
        }
    }

    /// A started game: its main process and the Job object holding its process tree.
    pub struct Tracked {
        process: Owned,
        job: Option<Owned>,
    }

    impl Tracked {
        pub fn is_running(&self) -> bool {
            if let Some(job) = &self.job {
                let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
                // SAFETY: valid job handle and correctly sized output structure.
                let queried = unsafe {
                    QueryInformationJobObject(
                        Some(job.0),
                        JobObjectBasicAccountingInformation,
                        (&raw mut info).cast(),
                        std::mem::size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                        None,
                    )
                };
                if queried.is_ok() {
                    return info.ActiveProcesses > 0;
                }
            }
            // SAFETY: valid process handle.
            unsafe { WaitForSingleObject(self.process.0, 0) == WAIT_TIMEOUT }
        }
    }

    fn create_job() -> Option<Owned> {
        // SAFETY: no security attributes, unnamed job.
        let job = Owned(unsafe { CreateJobObjectW(None, PCWSTR::null()) }.ok()?);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        // Programs may still start processes outside of the job explicitly; without this
        // flag such games would fail to start.
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_BREAKAWAY_OK;
        // SAFETY: valid job handle and correctly sized input structure.
        let configured = unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if let Err(error) = configured {
            tracing::warn!(%error, "could not configure the job object");
        }
        Some(job)
    }

    fn attach(job: Option<Owned>, process: &Owned) -> Option<Owned> {
        let job = job?;
        // SAFETY: valid job and process handles.
        match unsafe { AssignProcessToJobObject(job.0, process.0) } {
            Ok(()) => Some(job),
            Err(error) => {
                tracing::warn!(%error, "the game could not be added to a job object");
                None
            }
        }
    }

    pub fn spawn(exe: &Path, arguments: Option<&str>, directory: &Path) -> Result<Tracked, String> {
        let application = wide(exe.as_os_str());
        let line = match arguments {
            Some(arguments) if !arguments.trim().is_empty() => {
                format!("\"{}\" {arguments}", exe.display())
            }
            _ => format!("\"{}\"", exe.display()),
        };
        let mut command_line = wide(OsStr::new(&line));
        let working_dir = wide(directory.as_os_str());
        let startup = STARTUPINFOW {
            cb: std::mem::size_of::<STARTUPINFOW>() as u32,
            ..Default::default()
        };
        let mut info = PROCESS_INFORMATION::default();
        // SAFETY: every buffer is null-terminated and outlives the call.
        let created = unsafe {
            CreateProcessW(
                PCWSTR(application.as_ptr()),
                Some(PWSTR(command_line.as_mut_ptr())),
                None,
                None,
                false,
                CREATE_SUSPENDED,
                None,
                PCWSTR(working_dir.as_ptr()),
                &startup,
                &mut info,
            )
        };
        match created {
            Ok(()) => {
                let process = Owned(info.hProcess);
                let thread = Owned(info.hThread);
                let job = attach(create_job(), &process);
                // SAFETY: the thread handle comes from CreateProcessW.
                unsafe { ResumeThread(thread.0) };
                Ok(Tracked { process, job })
            }
            Err(error) if error.code() == HRESULT::from_win32(ELEVATION_REQUIRED) => {
                spawn_elevated(exe, arguments, directory)
            }
            Err(error) => Err(error.message()),
        }
    }

    fn spawn_elevated(
        exe: &Path,
        arguments: Option<&str>,
        directory: &Path,
    ) -> Result<Tracked, String> {
        let verb = wide(OsStr::new("runas"));
        let file = wide(exe.as_os_str());
        let parameters = wide(OsStr::new(arguments.unwrap_or_default()));
        let working_dir = wide(directory.as_os_str());
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: PCWSTR(verb.as_ptr()),
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: PCWSTR(parameters.as_ptr()),
            lpDirectory: PCWSTR(working_dir.as_ptr()),
            nShow: SHOW_NORMAL,
            ..Default::default()
        };
        // SAFETY: every string outlives the call and `info` is fully initialised.
        unsafe { ShellExecuteExW(&mut info) }.map_err(|error| error.message())?;
        if info.hProcess.is_invalid() {
            return Err("the game did not start".to_owned());
        }
        let process = Owned(info.hProcess);
        let job = attach(create_job(), &process);
        Ok(Tracked { process, job })
    }
}

#[cfg(not(windows))]
mod imp {
    use std::path::Path;

    pub struct Tracked;

    impl Tracked {
        pub fn is_running(&self) -> bool {
            false
        }
    }

    pub fn spawn(
        _exe: &Path,
        _arguments: Option<&str>,
        _directory: &Path,
    ) -> Result<Tracked, String> {
        Err("games can only be started on Windows".to_owned())
    }
}

fn save_playtime(app: &AppHandle, game_id: i64, seconds: u64) {
    if seconds == 0 {
        return;
    }
    let state = app.state::<AppState>();
    let seconds = i64::try_from(seconds).unwrap_or(i64::MAX);
    if let Err(error) =
        tauri::async_runtime::block_on(installations::add_playtime(&state.db, game_id, seconds))
    {
        tracing::warn!(game_id, %error, "could not save the play time");
    }
}

/// Starts a game and follows it until all its processes have exited.
pub async fn launch(
    app: &AppHandle,
    game_id: i64,
    exe: PathBuf,
    arguments: Option<String>,
) -> CommandResult<()> {
    let state = app.state::<AppState>();
    if !state.running.insert(game_id) {
        return Err(CommandError::new(
            "launch.already_running",
            "This game is already running.",
        ));
    }
    let directory = exe.parent().map_or_else(|| exe.clone(), Path::to_path_buf);
    let (sender, receiver) = tokio::sync::oneshot::channel::<Result<(), String>>();
    let handle = app.clone();
    let spawned = std::thread::Builder::new()
        .name(format!("game-{game_id}"))
        .spawn(move || {
            let tracked = match imp::spawn(&exe, arguments.as_deref(), &directory) {
                Ok(tracked) => {
                    let _ = sender.send(Ok(()));
                    tracked
                }
                Err(error) => {
                    let _ = sender.send(Err(error));
                    return;
                }
            };
            let _ = handle.emit(
                events::GAME_RUNNING,
                GameRunning {
                    game_id,
                    running: true,
                },
            );
            let started = Instant::now();
            let mut saved = 0u64;
            while tracked.is_running() {
                std::thread::sleep(POLL_INTERVAL);
                let elapsed = started.elapsed().as_secs();
                if elapsed - saved >= FLUSH_INTERVAL_SECS {
                    save_playtime(&handle, game_id, elapsed - saved);
                    saved = elapsed;
                }
            }
            let elapsed = started.elapsed().as_secs();
            save_playtime(&handle, game_id, elapsed.saturating_sub(saved));
            tracing::info!(game_id, seconds = elapsed, "game exited");
            handle.state::<AppState>().running.remove(game_id);
            let _ = handle.emit(
                events::GAME_RUNNING,
                GameRunning {
                    game_id,
                    running: false,
                },
            );
            let _ = handle.emit(events::LIBRARY_CHANGED, game_id);
        });
    if let Err(error) = spawned {
        state.running.remove(game_id);
        return Err(CommandError::internal(error.to_string()));
    }
    match receiver.await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(message)) => {
            state.running.remove(game_id);
            Err(CommandError::new("launch.failed", message))
        }
        Err(_) => {
            state.running.remove(game_id);
            Err(CommandError::internal(
                "the game thread stopped unexpectedly",
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn executable_paths() {
        let relative = executable_path("install", "x64/Hades.exe");
        assert_eq!(relative, Path::new("install").join("x64").join("Hades.exe"));
        let running = RunningGames::default();
        assert!(running.insert(3));
        assert!(!running.insert(3));
        assert!(running.insert(1));
        assert_eq!(running.list(), vec![1, 3]);
        running.remove(3);
        assert_eq!(running.list(), vec![1]);
    }
}
