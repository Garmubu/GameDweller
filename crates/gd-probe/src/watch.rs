//! Watch of the game during the execution phase: ends of its programs with their exit
//! code, windows that stop responding, programs without a window, and captures
//! (minidumps) of a hung program, so that the report can say why a game crashed or froze.
//!
//! [`Watcher`] decides from successive observations; the Windows functions that observe
//! the programs and write the captures are in [`os`].

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gd_monitor::model::{
    DumpReason, GameEvent, MAX_STARTUP_EXTENSION_MS, ProbeDiagnostic, ProbeDump, RunEndReason,
    STARTUP_MS, now_ms,
};

use crate::own_box::OwnBox;

/// Windows says a window is hung after 5 seconds without processing messages.
pub const HUNG_DELAY_MS: i64 = 5_000;
/// A window hung this long is captured.
pub const CAPTURE_AFTER_MS: i64 = gd_monitor::model::HANG_CAPTURE_MS;
/// A program without a visible window this long after it was seen is noted.
pub const NO_WINDOW_AFTER_MS: i64 = 20_000;
/// Captures written at most during a test.
pub const MAX_CAPTURES: usize = 2;
/// Message boxes recorded at most during a test.
pub const MAX_MESSAGES: usize = 5;
/// Interval between two observations.
const INTERVAL: Duration = Duration::from_secs(1);

/// State of a program of the game at one observation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessState {
    pub pid: u32,
    pub image: String,
    /// Exit code, once the program has ended.
    pub exit_code: Option<u32>,
    /// It shows a visible window, other than a message box.
    pub window: bool,
    /// One of its visible windows does not respond.
    pub hung: bool,
    /// Title and text of the message box it shows.
    pub message: Option<(String, String)>,
}

/// A capture to write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureRequest {
    pub pid: u32,
    pub image: String,
    pub reason: DumpReason,
}

#[derive(Debug, Default)]
struct Seen {
    first_seen: i64,
    image: String,
    window_seen: bool,
    no_window_noted: bool,
    ended: bool,
    /// Start of the current hang.
    hung_since: Option<i64>,
    /// The current hang was captured.
    captured: bool,
    /// The last message box recorded.
    message: Option<(String, String)>,
}

/// Decides the events and the captures from the observations of the game.
#[derive(Debug, Default)]
pub struct Watcher {
    seen: HashMap<u32, Seen>,
    captures: usize,
    messages: usize,
    pub diagnostic: ProbeDiagnostic,
}

impl Watcher {
    /// Takes one observation; returns the captures to write now. `changed` tells whether
    /// something new was recorded.
    pub fn observe(&mut self, now: i64, states: &[ProcessState]) -> (Vec<CaptureRequest>, bool) {
        let before = self.diagnostic.events.len();
        let mut requests = Vec::new();
        for state in states {
            let seen = self.seen.entry(state.pid).or_insert_with(|| Seen {
                first_seen: now,
                image: state.image.clone(),
                ..Seen::default()
            });
            if seen.ended {
                continue;
            }
            if let Some(code) = state.exit_code {
                seen.ended = true;
                if seen.hung_since.take().is_some() {
                    self.diagnostic.events.push(GameEvent::HangEnd {
                        time: now,
                        pid: state.pid,
                    });
                }
                self.diagnostic.events.push(GameEvent::Exit {
                    time: now,
                    pid: state.pid,
                    image: seen.image.clone(),
                    code,
                });
                continue;
            }
            if let Some(message) = &state.message
                && seen.message.as_ref() != Some(message)
                && self.messages < MAX_MESSAGES
            {
                self.messages += 1;
                seen.message = Some(message.clone());
                let (title, text) = message.clone();
                self.diagnostic.events.push(GameEvent::Message {
                    time: now,
                    pid: state.pid,
                    image: seen.image.clone(),
                    title,
                    text,
                });
            }
            if state.window {
                seen.window_seen = true;
                self.diagnostic.window_seen = true;
            } else if !seen.window_seen
                && !seen.no_window_noted
                && now - seen.first_seen >= NO_WINDOW_AFTER_MS
            {
                seen.no_window_noted = true;
                self.diagnostic.events.push(GameEvent::NoWindow {
                    time: now,
                    pid: state.pid,
                    image: seen.image.clone(),
                });
            }
            match (state.hung, seen.hung_since) {
                (true, None) => {
                    let start = now - HUNG_DELAY_MS;
                    seen.hung_since = Some(start);
                    seen.captured = false;
                    self.diagnostic.events.push(GameEvent::HangStart {
                        time: start,
                        pid: state.pid,
                        image: seen.image.clone(),
                    });
                }
                (true, Some(since)) => {
                    if !seen.captured
                        && now - since >= CAPTURE_AFTER_MS
                        && self.captures < MAX_CAPTURES
                    {
                        seen.captured = true;
                        self.captures += 1;
                        requests.push(CaptureRequest {
                            pid: state.pid,
                            image: seen.image.clone(),
                            reason: DumpReason::Hung,
                        });
                    }
                }
                (false, Some(_)) => {
                    seen.hung_since = None;
                    self.diagnostic.events.push(GameEvent::HangEnd {
                        time: now,
                        pid: state.pid,
                    });
                }
                (false, None) => {}
            }
        }
        let changed = self.diagnostic.events.len() != before || !requests.is_empty();
        (requests, changed)
    }

    /// End of the execution phase: the programs still hung and not captured yet are
    /// captured before the game is stopped.
    pub fn finish(&mut self) -> Vec<CaptureRequest> {
        let mut requests = Vec::new();
        let mut hung: Vec<(&u32, &mut Seen)> = self
            .seen
            .iter_mut()
            .filter(|(_, seen)| !seen.ended && seen.hung_since.is_some() && !seen.captured)
            .collect();
        hung.sort_by_key(|(pid, _)| **pid);
        for (pid, seen) in hung {
            if self.captures >= MAX_CAPTURES {
                break;
            }
            seen.captured = true;
            self.captures += 1;
            requests.push(CaptureRequest {
                pid: *pid,
                image: seen.image.clone(),
                reason: DumpReason::End,
            });
        }
        requests
    }

    /// Records a capture that was written (or that failed).
    pub fn record_capture(&mut self, request: &CaptureRequest, file: &Path, error: Option<String>) {
        self.diagnostic.dumps.push(ProbeDump {
            time: now_ms(),
            pid: request.pid,
            image: request.image.clone(),
            reason: request.reason,
            file: file.display().to_string(),
            error,
        });
    }
}

/// Writes the captures asked by the watcher in `folder` (inside the box).
fn capture(watcher: &mut Watcher, requests: &[CaptureRequest], folder: &Path) {
    for request in requests {
        let file = folder.join(format!(
            "{}-{}.dmp",
            request.pid,
            watcher.diagnostic.dumps.len() + 1
        ));
        let error = std::fs::create_dir_all(folder)
            .map_err(|error| error.to_string())
            .and_then(|()| os::write_minidump(request.pid, &file))
            .err();
        watcher.record_capture(request, &file, error);
    }
}

/// Watches the game until `duration` elapses or the application asks to end the phase
/// (`finish` file). `launched` is the started program, when the probe started it;
/// `save` writes the result after each new event, so that it survives an interruption.
pub fn run_phase(
    game_folder: &Path,
    own_box: &OwnBox,
    launched: Option<u32>,
    finish: &Path,
    duration: Duration,
    captures: &Path,
    save: &mut dyn FnMut(&ProbeDiagnostic),
) -> (RunEndReason, ProbeDiagnostic) {
    let started = Instant::now();
    let run_start = now_ms();
    let mut watcher = Watcher::default();
    let mut programs = os::Programs::new(game_folder, launched);
    let reason = loop {
        let (requests, changed) = watcher.observe(now_ms(), &programs.observe(own_box));
        capture(&mut watcher, &requests, captures);
        if changed {
            save(&watcher.diagnostic);
        }
        if let Some(reason) = super::finish_reason(finish) {
            break reason;
        }
        let extension = startup_extension_ms(&watcher.diagnostic.events, run_start, now_ms());
        let extension = Duration::from_millis(u64::try_from(extension).unwrap_or(0));
        if started.elapsed() >= duration + extension {
            break RunEndReason::DurationElapsed;
        }
        std::thread::sleep(INTERVAL);
    };
    let requests = watcher.finish();
    capture(&mut watcher, &requests, captures);
    (reason, watcher.diagnostic)
}

/// Time added to the execution phase by a freeze that started at startup: the timed
/// execution starts when the game responds again, at most 2 minutes later.
pub fn startup_extension_ms(events: &[GameEvent], run_start: i64, now: i64) -> i64 {
    let Some((start, pid)) = events.iter().find_map(|event| match event {
        GameEvent::HangStart { time, pid, .. } => Some((*time, *pid)),
        _ => None,
    }) else {
        return 0;
    };
    if start - run_start > STARTUP_MS {
        return 0;
    }
    let end = events
        .iter()
        .find_map(|event| match event {
            GameEvent::HangEnd { time, pid: ended } if *ended == pid && *time >= start => {
                Some(*time)
            }
            _ => None,
        })
        .unwrap_or(now);
    (end - run_start).clamp(0, MAX_STARTUP_EXTENSION_MS)
}

/// Folder of the captures, next to the probe result.
pub fn captures_folder(result: &Path) -> PathBuf {
    result.with_file_name("captures")
}

#[cfg(windows)]
mod os {
    use std::collections::HashMap;
    use std::path::Path;

    use gd_common::win::{
        OwnedHandle, message_of, path_in_folder, process_image, processes, visible_windows,
    };
    use windows::Win32::Foundation::{HANDLE, STILL_ACTIVE};
    use windows::Win32::System::Diagnostics::Debug::{
        MINIDUMP_TYPE, MiniDumpNormal, MiniDumpWithThreadInfo, MiniDumpWithUnloadedModules,
        MiniDumpWriteDump,
    };
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_INFORMATION,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
    };

    use super::{OwnBox, ProcessState};

    struct Program {
        image: String,
        /// Kept open so that the exit code can be read once the program has ended.
        handle: Option<OwnedHandle>,
    }

    /// The programs of the game: those started from its folder, and the started one.
    pub struct Programs {
        folder: String,
        own: u32,
        known: HashMap<u32, Program>,
    }

    impl Programs {
        pub fn new(folder: &Path, launched: Option<u32>) -> Self {
            let mut programs = Programs {
                folder: folder.display().to_string(),
                own: std::process::id(),
                known: HashMap::new(),
            };
            if let Some(pid) = launched {
                programs.add(pid, process_image(pid).unwrap_or_default());
            }
            programs
        }

        fn add(&mut self, pid: u32, image: String) {
            // SAFETY: query access only; the handle is closed by `OwnedHandle`.
            let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
                .ok()
                .map(OwnedHandle);
            self.known.insert(pid, Program { image, handle });
        }

        pub fn observe(&mut self, own_box: &OwnBox) -> Vec<ProcessState> {
            for (pid, _) in processes() {
                if pid == self.own || self.known.contains_key(&pid) {
                    continue;
                }
                if let Some(image) = process_image(pid)
                    && path_in_folder(&image, &self.folder)
                    && own_box.holds(pid)
                {
                    self.add(pid, image);
                }
            }
            let windows = visible_windows();
            let mut states = Vec::new();
            for (pid, program) in &mut self.known {
                let Some(handle) = &program.handle else {
                    continue;
                };
                let mut code = 0u32;
                // SAFETY: valid process handle and output pointer.
                let exit_code = unsafe { GetExitCodeProcess(handle.0, &raw mut code) }
                    .ok()
                    .and_then(|()| (code != STILL_ACTIVE.0 as u32).then_some(code));
                if exit_code.is_some() {
                    program.handle = None;
                }
                let own: Vec<_> = windows.iter().filter(|window| window.pid == *pid).collect();
                let mut messages: Vec<_> = own.iter().filter_map(|own| message_of(own)).collect();
                states.push(ProcessState {
                    pid: *pid,
                    image: program.image.clone(),
                    exit_code,
                    window: own.len() > messages.len(),
                    hung: own.iter().any(|window| window.hung),
                    message: messages.pop().map(|message| (message.title, message.text)),
                });
            }
            states
        }
    }

    /// Writes a minidump of a program: threads, stacks and modules, without its memory
    /// (a few megabytes).
    pub fn write_minidump(pid: u32, file: &Path) -> Result<(), String> {
        use std::os::windows::io::AsRawHandle;

        // SAFETY: read access to the program; the handle is closed by `OwnedHandle`.
        let process =
            unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid) }
                .map(OwnedHandle)
                .map_err(|error| error.to_string())?;
        let output = std::fs::File::create(file).map_err(|error| error.to_string())?;
        let kind = MINIDUMP_TYPE(
            MiniDumpNormal.0 | MiniDumpWithThreadInfo.0 | MiniDumpWithUnloadedModules.0,
        );
        // SAFETY: valid process and file handles, no optional parameter.
        let written = unsafe {
            MiniDumpWriteDump(
                process.0,
                pid,
                HANDLE(output.as_raw_handle()),
                kind,
                None,
                None,
                None,
            )
        };
        drop(output);
        written.map_err(|error| {
            let _ = std::fs::remove_file(file);
            error.to_string()
        })
    }
}

#[cfg(not(windows))]
mod os {
    use std::path::Path;

    use super::{OwnBox, ProcessState};

    /// No program can be observed on the other systems.
    pub struct Programs;

    impl Programs {
        pub fn new(_folder: &Path, _launched: Option<u32>) -> Self {
            Programs
        }

        pub fn observe(&mut self, _own_box: &OwnBox) -> Vec<ProcessState> {
            Vec::new()
        }
    }

    pub fn write_minidump(_pid: u32, _file: &Path) -> Result<(), String> {
        Err("captures are only written on Windows".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(pid: u32, window: bool, hung: bool) -> ProcessState {
        ProcessState {
            pid,
            image: format!(r"D:\Jeux\Game\p{pid}.exe"),
            exit_code: None,
            window,
            hung,
            message: None,
        }
    }

    #[test]
    fn message_boxes_are_recorded_once_and_are_not_the_game() {
        let message = |text: &str| Some(("Error".to_owned(), text.to_owned()));
        let shown = |text: &str| ProcessState {
            message: message(text),
            ..state(4, false, false)
        };
        let mut watcher = Watcher::default();
        for time in 0..3 {
            watcher.observe(time * 1_000, &[shown("Missing component")]);
        }
        assert_eq!(watcher.diagnostic.events.len(), 1);
        assert!(!watcher.diagnostic.window_seen);
        for number in 0..10 {
            watcher.observe(5_000 + number, &[shown(&format!("Error {number}"))]);
        }
        assert_eq!(watcher.diagnostic.events.len(), MAX_MESSAGES);
        assert!(matches!(
            &watcher.diagnostic.events[1],
            GameEvent::Message { pid: 4, title, text, .. } if title == "Error" && text == "Error 0"
        ));
        watcher.observe(NO_WINDOW_AFTER_MS, &[shown("Error 9")]);
        assert!(matches!(
            watcher.diagnostic.events.last(),
            Some(GameEvent::NoWindow { .. })
        ));
    }

    #[test]
    fn a_freeze_at_startup_extends_the_execution() {
        let hang = |time: i64| GameEvent::HangStart {
            time,
            pid: 4,
            image: "Game.exe".into(),
        };
        let end = |time: i64| GameEvent::HangEnd { time, pid: 4 };
        assert_eq!(startup_extension_ms(&[], 1_000, 50_000), 0);
        // Frozen from 0:02 to 0:35: the timed execution starts at 0:35.
        assert_eq!(
            startup_extension_ms(&[hang(3_000), end(36_000)], 1_000, 90_000),
            35_000
        );
        // Still frozen: the extension grows, up to 2 minutes.
        assert_eq!(startup_extension_ms(&[hang(3_000)], 1_000, 21_000), 20_000);
        assert_eq!(
            startup_extension_ms(&[hang(3_000)], 1_000, 500_000),
            120_000
        );
        // A freeze after the startup does not extend the execution.
        assert_eq!(startup_extension_ms(&[hang(40_000)], 1_000, 90_000), 0);
    }

    #[test]
    fn a_crash_at_start_is_recorded_with_its_code() {
        let mut watcher = Watcher::default();
        let (_, changed) = watcher.observe(1_000, &[state(10, false, false)]);
        assert!(!changed);
        let mut ended = state(10, false, false);
        ended.exit_code = Some(0xC000_0005);
        let (requests, changed) = watcher.observe(3_000, &[ended.clone()]);
        assert!(changed && requests.is_empty());
        assert_eq!(
            watcher.diagnostic.events,
            vec![GameEvent::Exit {
                time: 3_000,
                pid: 10,
                image: ended.image.clone(),
                code: 0xC000_0005
            }]
        );
        // An ended program is not reported again.
        assert!(!watcher.observe(4_000, &[ended]).1);
        assert!(!watcher.diagnostic.window_seen);
    }

    #[test]
    fn a_hang_is_dated_captured_once_then_ended() {
        let mut watcher = Watcher::default();
        watcher.observe(0, &[state(7, true, false)]);
        watcher.observe(10_000, &[state(7, true, true)]);
        assert_eq!(
            watcher.diagnostic.events[0],
            GameEvent::HangStart {
                time: 10_000 - HUNG_DELAY_MS,
                pid: 7,
                image: r"D:\Jeux\Game\p7.exe".into()
            }
        );
        // Captured once it has lasted 15 seconds.
        assert!(
            watcher
                .observe(15_000, &[state(7, true, true)])
                .0
                .is_empty()
        );
        let (requests, _) = watcher.observe(20_000, &[state(7, true, true)]);
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].reason, DumpReason::Hung);
        assert!(
            watcher
                .observe(25_000, &[state(7, true, true)])
                .0
                .is_empty()
        );
        watcher.observe(26_000, &[state(7, true, false)]);
        assert_eq!(
            watcher.diagnostic.events.last(),
            Some(&GameEvent::HangEnd {
                time: 26_000,
                pid: 7
            })
        );
        assert!(watcher.finish().is_empty());
        assert!(watcher.diagnostic.window_seen);
    }

    #[test]
    fn captures_are_limited_and_taken_at_the_end_for_hung_programs() {
        let mut watcher = Watcher::default();
        let all_hung = [
            state(1, true, true),
            state(2, true, true),
            state(3, true, true),
        ];
        watcher.observe(0, &all_hung);
        let (requests, _) = watcher.observe(CAPTURE_AFTER_MS, &all_hung[..1]);
        assert_eq!(requests.len(), 1);
        // Program 2 is still hung at the end: captured; program 3 exceeds the limit.
        let finish = watcher.finish();
        assert_eq!(
            finish,
            vec![CaptureRequest {
                pid: 2,
                image: r"D:\Jeux\Game\p2.exe".into(),
                reason: DumpReason::End
            }]
        );
        assert!(watcher.finish().is_empty());
        watcher.record_capture(
            &finish[0],
            Path::new(r"C:\gd-probe-1\captures\2-1.dmp"),
            None,
        );
        assert_eq!(watcher.diagnostic.dumps.len(), 1);
        assert_eq!(watcher.diagnostic.dumps[0].reason, DumpReason::End);
    }

    #[test]
    fn a_program_without_window_is_noted_once() {
        let mut watcher = Watcher::default();
        watcher.observe(0, &[state(4, false, false)]);
        watcher.observe(NO_WINDOW_AFTER_MS - 1, &[state(4, false, false)]);
        assert!(watcher.diagnostic.events.is_empty());
        watcher.observe(NO_WINDOW_AFTER_MS, &[state(4, false, false)]);
        watcher.observe(NO_WINDOW_AFTER_MS + 1_000, &[state(4, false, false)]);
        assert_eq!(watcher.diagnostic.events.len(), 1);
        assert!(matches!(
            watcher.diagnostic.events[0],
            GameEvent::NoWindow { pid: 4, .. }
        ));
        // A program that showed a window is not noted.
        let mut watcher = Watcher::default();
        watcher.observe(0, &[state(5, true, false)]);
        watcher.observe(NO_WINDOW_AFTER_MS, &[state(5, false, false)]);
        assert!(watcher.diagnostic.events.is_empty());
    }

    #[test]
    fn the_phase_ends_on_request_and_captures_fail_outside_windows() {
        let dir = std::env::temp_dir().join(format!("gd-probe-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let finish = dir.join(gd_monitor::model::FINISH_FILE);
        std::fs::write(&finish, "finish_requested").unwrap();
        let mut saved = 0;
        let (reason, diagnostic) = run_phase(
            &dir,
            &OwnBox::unknown(),
            None,
            &finish,
            Duration::from_secs(60),
            &captures_folder(&dir.join("result.json")),
            &mut |_| saved += 1,
        );
        assert_eq!(reason, RunEndReason::FinishRequested);
        assert!(diagnostic.events.is_empty());
        assert_eq!(saved, 0);
        assert_eq!(
            captures_folder(&dir.join("result.json")),
            dir.join("captures")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
