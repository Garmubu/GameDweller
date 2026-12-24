//! Section "Diagnostic" of an isolated test report: how the game ended (normally, crash,
//! hang, temporary stall, no window, closed), a short timeline from its start, the summary
//! of the captures of the hung or crashed program, the service refused by the sandbox just
//! before a freeze, the logs of the game, and a synthesis built by simple rules. It adds
//! no detection: a crash or a hang only makes the test incomplete.

use std::path::{Path, PathBuf};

use gd_common::files::base_name;
use gd_install::prerequisites::{AntiCheat, Lack, Lacking, Prerequisite};
use serde::Serialize;

use crate::boxfs::{self, BoxFile, PathMapping};
use crate::dump::{self, CaptureContent, DiagnosticData, Frame};
use crate::logs::{self, LogExtract, LogSearch};
use crate::model::{
    DumpReason, GameEvent, HANG_CAPTURE_MS, MonitorEvent, MonitorOutput, ProbeResult, RunEndReason,
    STARTUP_MS, SandboxTrace, TraceKind,
};
use crate::network::INTERNET_BLOCKED;

/// After a temporary stall, the game must run this long for the test to be complete.
pub const OBSERVED_AFTER_STALL_MS: i64 = 30_000;
/// A refusal of the sandbox this long before a freeze may be linked to it: 5 seconds
/// before the program stopped answering, which Windows notices 5 seconds later.
pub const TRACE_LINK_MS: i64 = 10_000;
/// The entries of the Sandboxie monitor are dated when the collector reads them, and the
/// freeze may be noticed first: a refusal dated this long after it is still linked.
pub const TRACE_LATE_MS: i64 = 2_000;
/// A blocked network attempt this long before a problem may be linked to it.
pub const NETWORK_WINDOW_MS: i64 = 10_000;
/// Network events listed at most in the timeline.
const MAX_NETWORK_EVENTS: usize = 20;
/// Largest capture read.
const MAX_CAPTURE_BYTES: u64 = 64 * 1024 * 1024;
/// Captures of Windows Error Reporting read at most.
const MAX_CRASH_CAPTURES: usize = 1;

/// How the game ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    RanNormally,
    Crashed,
    /// A window stopped responding until the end of the execution.
    Hung,
    /// A window stopped responding for a while, then responded again.
    Stalled,
    /// No program of the game showed a window.
    NoWindow,
    /// The game closed before the end without an error (by the user or by itself).
    ClosedByUser,
}

/// Kind of an event of the timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    Exit,
    HangStart,
    HangEnd,
    NoWindow,
    NetworkBlocked,
    /// Windows Error Reporting, or the crash reporter of Unreal, started in the box.
    CrashReport,
    Capture,
    /// The game showed a message box.
    Message,
}

/// An event of the timeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticEvent {
    /// Milliseconds since the start of the game.
    pub at_ms: i64,
    pub kind: EventKind,
    /// File name of the program.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    /// Exit code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<u32>,
    /// Destination of a network attempt.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<Message>,
}

/// A message box shown by the game.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub title: String,
    pub text: String,
}

/// A summarized capture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Capture {
    pub reason: DumpReason,
    pub program: String,
    pub at_ms: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<CaptureContent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Whether the network blocking may explain the problem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NetworkLink {
    /// No blocked attempt shortly before the problem.
    None,
    /// A blocked attempt shortly before, without sign of a network wait or error.
    Coincidence,
    /// A blocked attempt shortly before, and the capture or the log shows a network wait
    /// or error.
    Probable,
}

/// The call where the main thread was (`ws2_32!connect`, category `network`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadHint {
    pub module: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub function: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
}

/// The Windows service a frozen program waited for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceHint {
    /// Service of `diagnostic-modules.toml` (`bthserv`), when recognised.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Refused object (`\\RPC Control\\…`) or RPC binding.
    pub name: String,
}

/// Why the game never opened, when it is known.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Cause {
    /// A component of Windows is missing, or too old.
    Prerequisite(Lacking),
    /// Another library is missing, with its name when it is known.
    Library { name: Option<String> },
    /// The game comes with an anti-cheat program that rarely works in a sandbox.
    AntiCheat { name: AntiCheat },
    /// The game only showed this message.
    Message(Message),
}

/// Elements of the synthesis sentence, translated by the interface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Synthesis {
    pub outcome: Outcome,
    /// When the problem started, in milliseconds since the start of the game.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    /// Exit code or exception code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<u32>,
    /// Crash, or start of a stall, within 10 seconds of the start.
    pub startup: bool,
    /// Duration of a temporary stall.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
    /// The game stopped during a stall, or less than 30 seconds after it: it could not be
    /// observed.
    pub stopped_after: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service: Option<ServiceHint>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadHint>,
    pub network: NetworkLink,
    /// Time between the blocked attempt and the problem.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub network_gap_ms: Option<i64>,
    /// Last line of the main log that mentions an error (or its last line).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub log_line: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cause: Option<Cause>,
}

/// The section "Diagnostic".
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostic {
    pub outcome: Outcome,
    pub synthesis: Synthesis,
    pub events: Vec<DiagnosticEvent>,
    pub captures: Vec<Capture>,
    pub logs: Vec<LogExtract>,
}

/// What the diagnostic is built from.
pub struct DiagnosticInput<'a> {
    pub probe: &'a ProbeResult,
    pub monitor: Option<&'a MonitorOutput>,
    pub messages: &'a [boxfs::LoggedMessage],
    pub box_folder: &'a Path,
    pub mapping: &'a PathMapping,
    /// Files written in the box (captures of Windows Error Reporting).
    pub files: &'a [BoxFile],
    /// Game folder (real path).
    pub game_folder: Option<&'a str>,
    pub data: &'a DiagnosticData,
}

/// Whether an exit code is an error (`NTSTATUS` error or exception: `0xC0000005`…).
pub fn is_error_code(code: u32) -> bool {
    code >= 0x8000_0000
}

/// A hang with its duration (`None` while it lasts).
struct Hang {
    start: i64,
    pid: u32,
    program: String,
    end: Option<i64>,
}

fn hangs(events: &[GameEvent]) -> Vec<Hang> {
    let mut list: Vec<Hang> = Vec::new();
    for event in events {
        match event {
            GameEvent::HangStart { time, pid, image } => list.push(Hang {
                start: *time,
                pid: *pid,
                program: base_name(image).to_owned(),
                end: None,
            }),
            GameEvent::HangEnd { time, pid } => {
                if let Some(hang) = list
                    .iter_mut()
                    .rev()
                    .find(|hang| hang.pid == *pid && hang.end.is_none())
                {
                    hang.end = Some(*time);
                }
            }
            _ => {}
        }
    }
    list
}

/// Times and destinations of the network attempts of the box (all of them are blocked).
fn network_attempts(input: &DiagnosticInput) -> Vec<(i64, Option<String>)> {
    let mut list: Vec<(i64, Option<String>)> = input
        .messages
        .iter()
        .filter(|message| message.code == INTERNET_BLOCKED)
        .filter_map(|message| Some((message.time?, None)))
        .collect();
    if let Some(monitor) = input.monitor {
        for event in &monitor.events {
            match event {
                MonitorEvent::DnsQuery { time, name, .. } => list.push((*time, Some(name.clone()))),
                MonitorEvent::NetworkConnect {
                    time,
                    address,
                    port,
                    ..
                } => list.push((*time, Some(format!("{address}:{port}")))),
                _ => {}
            }
        }
    }
    list.sort();
    list
}

/// Programs that start when a game crashes: Windows Error Reporting and the reporter that
/// Unreal games carry.
const CRASH_REPORTERS: [&str; 2] = ["werfault.exe", "crashreportclient.exe"];

/// Starts of a crash reporter in the box: time and name of the program.
fn crash_reports(monitor: Option<&MonitorOutput>) -> Vec<(i64, String)> {
    monitor
        .map(|monitor| {
            monitor
                .events
                .iter()
                .filter_map(|event| match event {
                    MonitorEvent::ProcessStart { time, image, .. } => {
                        let name = base_name(image);
                        CRASH_REPORTERS
                            .contains(&name.to_lowercase().as_str())
                            .then(|| (*time, name.to_owned()))
                    }
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Readable file of a module path seen in the box: its copy in the box, else the real one.
fn module_file(path: &str, box_folder: &Path, mapping: &PathMapping) -> Option<PathBuf> {
    let in_box = boxfs::box_relative(path, mapping)
        .map(|relative| {
            relative
                .split('\\')
                .fold(box_folder.to_path_buf(), |p, part| p.join(part))
        })
        .filter(|candidate| candidate.is_file());
    in_box.or_else(|| Some(PathBuf::from(path)).filter(|real| real.is_file()))
}

/// Reads and summarizes a capture file.
fn read_capture(file: &Path, input: &DiagnosticInput) -> Result<CaptureContent, String> {
    let size = std::fs::metadata(file)
        .map_err(|error| error.to_string())?
        .len();
    if size > MAX_CAPTURE_BYTES {
        return Err(format!("capture too large ({size} bytes)"));
    }
    let bytes = std::fs::read(file).map_err(|error| error.to_string())?;
    let resolve = |path: &str| module_file(path, input.box_folder, input.mapping);
    dump::summarize(&bytes, &resolve, input.data)
}

/// The captures of the probe, then those of Windows Error Reporting.
fn captures(input: &DiagnosticInput, start: i64) -> Vec<Capture> {
    let mut list = Vec::new();
    for dump in &input.probe.diagnostic.dumps {
        let (content, error) = match &dump.error {
            Some(error) => (None, Some(error.clone())),
            None => {
                let file = boxfs::box_relative(&dump.file, input.mapping).map(|relative| {
                    relative
                        .split('\\')
                        .fold(input.box_folder.to_path_buf(), |path, part| path.join(part))
                });
                match file.map(|file| read_capture(&file, input)) {
                    Some(Ok(content)) => (Some(content), None),
                    Some(Err(error)) => (None, Some(error)),
                    None => (None, Some("capture not found".to_owned())),
                }
            }
        };
        list.push(Capture {
            reason: dump.reason,
            program: base_name(&dump.image).to_owned(),
            at_ms: dump.time - start,
            content,
            error,
        });
    }
    let reports = input
        .files
        .iter()
        .filter(|file| {
            let lower = file.path.to_lowercase();
            (lower.ends_with(".dmp") || lower.ends_with(".mdmp"))
                && (lower.contains(r"\crashdumps\") || lower.contains(r"\wer\"))
        })
        .take(MAX_CRASH_CAPTURES);
    for file in reports {
        let (content, error) = match read_capture(&file.box_path, input) {
            Ok(content) => (Some(content), None),
            Err(error) => (None, Some(error)),
        };
        list.push(Capture {
            reason: DumpReason::Crash,
            program: base_name(&file.path).to_owned(),
            at_ms: 0,
            content,
            error,
        });
    }
    list
}

/// The meaningful call of the main thread of a capture, for a crash where the exception
/// happened. The waits and system calls at the top of the stack are skipped: the hint is
/// the first call of the category of the thread among the others (for a restriction of
/// the sandbox, the first named RPC or COM call after the Sandboxie layer), else the first
/// of them.
fn thread_hint(content: &CaptureContent, data: &DiagnosticData) -> Option<ThreadHint> {
    if let Some(frame) = content.exception.as_ref().and_then(|e| e.frame.as_ref()) {
        return Some(ThreadHint {
            module: frame.module.clone(),
            function: frame.function.clone(),
            category: dump::classify(std::slice::from_ref(frame), data),
        });
    }
    let main = content.threads.iter().find(|thread| thread.main)?;
    let category = main.category.clone();
    let definition = category.as_deref().and_then(|id| data.category(id));
    let significant = data.significant(&main.frames);
    let candidates =
        match definition.and_then(|definition| definition.sequence_positions(significant)) {
            // After the previous module of the sequence (the Sandboxie layer).
            Some(positions) if positions.len() > 1 => {
                &significant[positions[positions.len() - 2] + 1..]
            }
            _ => significant,
        };
    let matching = |frame: &&Frame| definition.is_some_and(|definition| definition.matches(frame));
    let frame = candidates
        .iter()
        .filter(matching)
        .find(|frame| frame.function.is_some())
        .or_else(|| candidates.iter().find(matching))
        .or_else(|| significant.first())
        .or_else(|| main.frames.first())?;
    Some(ThreadHint {
        module: frame.module.clone(),
        function: frame.function.clone(),
        category,
    })
}

/// The Windows service a frozen program waited for: an access Sandboxie refused to it, or
/// an RPC binding it did not redirect to an opened port, shortly before the freeze.
fn service_hint(
    traces: &[SandboxTrace],
    pid: Option<u32>,
    at: i64,
    data: &DiagnosticData,
) -> Option<ServiceHint> {
    let recent: Vec<&SandboxTrace> = traces
        .iter()
        .filter(|trace| pid.is_none_or(|pid| trace.pid == pid))
        .filter(|trace| trace.time - at <= TRACE_LATE_MS && at - trace.time <= TRACE_LINK_MS)
        .filter(|trace| !trace.opened)
        .collect();
    let service_of = |trace: &SandboxTrace| {
        let name = trace.name.to_lowercase();
        data.service
            .iter()
            .find(|service| service.matches(trace.caller.as_deref(), &name))
            .map(|service| service.id.clone())
    };
    let known = recent
        .iter()
        .rev()
        .find_map(|trace| service_of(trace).map(|id| (trace, Some(id))));
    let (trace, id) = known.or_else(|| {
        recent
            .iter()
            .rev()
            .find(|trace| trace.kind != TraceKind::Rpc)
            .map(|trace| (trace, None))
    })?;
    Some(ServiceHint {
        id,
        name: trace.name.clone(),
    })
}

/// The message box of an event.
fn message(event: &GameEvent) -> Option<Message> {
    match event {
        GameEvent::Message { title, text, .. } => Some(Message {
            title: title.clone(),
            text: text.clone(),
        }),
        _ => None,
    }
}

/// The component named by the message that Unreal games show before they stop: "The following
/// component(s) are required to run this program".
fn announced(message: &Message, is_x64: bool) -> Option<Prerequisite> {
    let text = message.text.to_lowercase();
    if !text.contains("required to run this program") {
        None
    } else if text.contains("visual c++") {
        Some(Prerequisite::visual_cpp(is_x64))
    } else {
        text.contains("directx").then_some(Prerequisite::DirectX)
    }
}

/// Why the game never opened: a missing library, an anti-cheat program, or what the game itself
/// said. An older Visual C++ is only blamed for a crash in its libraries, or for a missing
/// function: most of the time, it works.
fn cause(
    outcome: Outcome,
    code: Option<u32>,
    thread: Option<&ThreadHint>,
    probe: &ProbeResult,
) -> Option<Cause> {
    /// `STATUS_DLL_NOT_FOUND`.
    const DLL_NOT_FOUND: u32 = 0xC000_0135;
    /// `STATUS_ENTRYPOINT_NOT_FOUND`.
    const FUNCTION_NOT_FOUND: u32 = 0xC000_0139;

    if matches!(outcome, Outcome::RanNormally | Outcome::Stalled) {
        return None;
    }
    let requirements = probe.requirements.clone().unwrap_or_default();
    let lacking = |reason| {
        let found = requirements.lacking.iter().find(|l| l.reason == reason);
        found.cloned().map(Cause::Prerequisite)
    };
    let in_visual_cpp = thread.is_some_and(|thread| {
        let module = thread.module.to_lowercase();
        module.starts_with("msvcp140") || module.starts_with("vcruntime140")
    });
    let is_blamed = code == Some(FUNCTION_NOT_FOUND) || in_visual_cpp;
    let outdated = || lacking(Lack::Outdated).filter(|_| is_blamed);
    if probe.diagnostic.window_seen {
        return outdated();
    }
    let messages: Vec<Message> = probe.diagnostic.events.iter().filter_map(message).collect();
    let announced = || {
        let is_x64 = requirements.needs.first().is_none_or(|need| need.is_x64);
        let prerequisite = messages
            .iter()
            .find_map(|message| announced(message, is_x64))?;
        Some(Cause::Prerequisite(Lacking::missing(prerequisite)))
    };
    let library = || {
        (code == Some(DLL_NOT_FOUND)).then(|| Cause::Library {
            name: requirements.unknown.first().cloned(),
        })
    };
    lacking(Lack::Missing)
        .or_else(announced)
        .or_else(library)
        .or_else(outdated)
        .or_else(|| {
            let name = requirements.anti_cheat?;
            Some(Cause::AntiCheat { name })
        })
        .or_else(|| messages.last().cloned().map(Cause::Message))
}

/// Builds the diagnostic of a test whose game ran.
pub fn build(input: &DiagnosticInput) -> Option<Diagnostic> {
    let probe = input.probe;
    let start = probe.run_started_at?;
    let end = probe.run_finished_at.unwrap_or(i64::MAX);
    let game_events = &probe.diagnostic.events;
    let reports = crash_reports(input.monitor);
    let crash = game_events.iter().find_map(|event| match event {
        GameEvent::Exit {
            time, image, code, ..
        } if is_error_code(*code) => Some((*time, base_name(image).to_owned(), Some(*code))),
        _ => None,
    });
    let crash = crash.or_else(|| {
        reports
            .iter()
            .find(|(time, _)| (start..=end).contains(time))
            .map(|(time, _)| (*time, String::new(), None))
    });
    let hang = hangs(game_events).into_iter().find(|hang| {
        hang.end
            .is_none_or(|finish| finish - hang.start >= HANG_CAPTURE_MS)
    });
    // After a stall: whether the frozen program stopped before 30 seconds of execution.
    let stopped_after = hang
        .as_ref()
        .and_then(|hang| hang.end.map(|finish| (hang, finish)))
        .is_some_and(|(hang, finish)| {
            let stop = game_events
                .iter()
                .find_map(|event| match event {
                    GameEvent::Exit { time, pid, .. }
                        if *pid == hang.pid && *time >= hang.start =>
                    {
                        Some(*time)
                    }
                    _ => None,
                })
                .unwrap_or(end);
            stop - finish < OBSERVED_AFTER_STALL_MS
        });
    let no_window = !probe.diagnostic.window_seen
        && game_events
            .iter()
            .any(|event| matches!(event, GameEvent::NoWindow { .. }));
    let closed = probe.end_reason == Some(RunEndReason::AllProcessesExited);
    let outcome = if crash.is_some() {
        Outcome::Crashed
    } else if let Some(hang) = &hang {
        if hang.end.is_some() {
            Outcome::Stalled
        } else {
            Outcome::Hung
        }
    } else if no_window {
        Outcome::NoWindow
    } else if closed {
        Outcome::ClosedByUser
    } else {
        Outcome::RanNormally
    };

    // Timeline.
    let attempts = network_attempts(input);
    let mut events: Vec<DiagnosticEvent> = game_events
        .iter()
        .map(|event| {
            let (kind, program, code) = match event {
                GameEvent::Exit { image, code, .. } => (
                    EventKind::Exit,
                    Some(base_name(image).to_owned()),
                    Some(*code),
                ),
                GameEvent::HangStart { image, .. } => (
                    EventKind::HangStart,
                    Some(base_name(image).to_owned()),
                    None,
                ),
                GameEvent::HangEnd { .. } => (EventKind::HangEnd, None, None),
                GameEvent::NoWindow { image, .. } => {
                    (EventKind::NoWindow, Some(base_name(image).to_owned()), None)
                }
                GameEvent::Message { image, .. } => {
                    (EventKind::Message, Some(base_name(image).to_owned()), None)
                }
            };
            DiagnosticEvent {
                at_ms: event.time() - start,
                kind,
                program,
                code,
                target: None,
                message: message(event),
            }
        })
        .collect();
    events.extend(
        attempts
            .iter()
            .filter(|(time, _)| (start..=end).contains(time))
            .take(MAX_NETWORK_EVENTS)
            .map(|(time, target)| DiagnosticEvent {
                at_ms: time - start,
                kind: EventKind::NetworkBlocked,
                program: None,
                code: None,
                target: target.clone(),
                message: None,
            }),
    );
    events.extend(
        reports
            .iter()
            .filter(|(time, _)| (start..=end).contains(time))
            .map(|(time, program)| DiagnosticEvent {
                at_ms: time - start,
                kind: EventKind::CrashReport,
                program: Some(program.clone()),
                code: None,
                target: None,
                message: None,
            }),
    );
    events.extend(probe.diagnostic.dumps.iter().map(|dump| DiagnosticEvent {
        at_ms: dump.time - start,
        kind: EventKind::Capture,
        program: Some(base_name(&dump.image).to_owned()),
        code: None,
        target: None,
        message: None,
    }));
    events.sort_by_key(|event| event.at_ms);

    // Captures and logs only when something went wrong.
    let troubled = outcome != Outcome::RanNormally;
    let captures = if troubled {
        captures(input, start)
    } else {
        Vec::new()
    };
    let engine = input.game_folder.and_then(|folder| {
        let relative = boxfs::box_relative(folder, input.mapping)?;
        let in_box = relative
            .split('\\')
            .fold(input.box_folder.to_path_buf(), |path, part| path.join(part));
        // the box only holds the changed files of an installed game
        gd_install::engine::find(&in_box)
            .or_else(|| gd_install::engine::find(Path::new(folder)))
            .map(gd_install::Engine::as_str)
    });
    let logs = if troubled {
        logs::collect(&LogSearch {
            box_folder: input.box_folder,
            mapping: input.mapping,
            game_folder: input.game_folder,
            engine,
        })
    } else {
        Vec::new()
    };

    // Synthesis.
    let (problem_at, program, code, hung_pid) = match (outcome, &crash, &hang) {
        (Outcome::Crashed, Some((time, program, code)), _) => (
            Some(*time),
            Some(program.clone()).filter(|p| !p.is_empty()),
            *code,
            None,
        ),
        (Outcome::Hung | Outcome::Stalled, _, Some(hang)) => (
            Some(hang.start),
            Some(hang.program.clone()),
            None,
            Some(hang.pid),
        ),
        (Outcome::NoWindow, ..) => (
            game_events.iter().find_map(|event| match event {
                GameEvent::NoWindow { time, .. } => Some(*time),
                _ => None,
            }),
            None,
            None,
            None,
        ),
        (Outcome::ClosedByUser, ..) => (
            game_events
                .iter()
                .filter_map(|event| match event {
                    GameEvent::Exit { time, .. } => Some(*time),
                    _ => None,
                })
                .max(),
            None,
            game_events.iter().rev().find_map(|event| match event {
                GameEvent::Exit { code, .. } => Some(*code),
                _ => None,
            }),
            None,
        ),
        _ => (None, None, None, None),
    };
    // The capture of the problem: of the hung program, else a crash report.
    let capture = captures
        .iter()
        .filter(|capture| capture.content.is_some())
        .find(|capture| match (outcome, hung_pid) {
            (Outcome::Hung | Outcome::Stalled, Some(_)) => {
                matches!(capture.reason, DumpReason::Hung | DumpReason::End)
                    && Some(&capture.program) == program.as_ref()
            }
            (Outcome::Crashed, _) => capture.reason == DumpReason::Crash,
            _ => false,
        })
        .and_then(|capture| capture.content.as_ref());
    let thread = capture.and_then(|content| thread_hint(content, input.data));
    let service = match (outcome, problem_at) {
        (Outcome::Hung | Outcome::Stalled, Some(at)) => input
            .monitor
            .and_then(|monitor| service_hint(&monitor.traces, hung_pid, at, input.data)),
        _ => None,
    };
    let code = code.or_else(|| {
        capture
            .and_then(|content| content.exception.as_ref())
            .map(|exception| exception.code)
    });
    let network_capture = capture.is_some_and(|content| {
        content
            .threads
            .iter()
            .any(|thread| thread.category.as_deref() == Some("network"))
    });
    let network_log = logs.iter().any(LogExtract::mentions_network);
    let (network, network_gap_ms) = match problem_at {
        Some(at) if matches!(outcome, Outcome::Crashed | Outcome::Hung | Outcome::Stalled) => {
            match attempts
                .iter()
                .rev()
                .find(|(time, _)| *time <= at && at - time <= NETWORK_WINDOW_MS)
            {
                Some((time, _)) if network_capture || network_log => {
                    (NetworkLink::Probable, Some(at - time))
                }
                Some((time, _)) => (NetworkLink::Coincidence, Some(at - time)),
                None => (NetworkLink::None, None),
            }
        }
        _ => (NetworkLink::None, None),
    };
    let main_log = logs.iter().find(|log| log.main).or_else(|| logs.first());
    let log_line = main_log.and_then(|log| {
        log.important
            .last()
            .map(|line| line.text.clone())
            .or_else(|| log.text.lines().last().map(str::to_owned))
    });
    let cause = cause(outcome, code, thread.as_ref(), probe);
    let synthesis = Synthesis {
        outcome,
        at_ms: problem_at.map(|at| at - start),
        program,
        code,
        startup: matches!(outcome, Outcome::Crashed | Outcome::Hung | Outcome::Stalled)
            && problem_at.is_some_and(|at| at - start < STARTUP_MS),
        duration_ms: hang
            .as_ref()
            .filter(|_| outcome == Outcome::Stalled)
            .and_then(|hang| hang.end.map(|finish| finish - hang.start)),
        stopped_after: outcome == Outcome::Stalled && stopped_after,
        service,
        thread,
        network,
        network_gap_ms,
        log_line: log_line.filter(|_| troubled),
        engine: engine.map(str::to_owned),
        cause,
    };
    Some(Diagnostic {
        outcome,
        synthesis,
        events,
        captures,
        logs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boxfs::LoggedMessage;
    use crate::dump::{ThreadSummary, data};
    use crate::model::{ProbeDiagnostic, ProbeDump};

    const START: i64 = 1_000_000;

    fn probe(events: Vec<GameEvent>, window_seen: bool) -> ProbeResult {
        ProbeResult {
            run_started_at: Some(START),
            run_finished_at: Some(START + 60_000),
            end_reason: Some(RunEndReason::DurationElapsed),
            diagnostic: ProbeDiagnostic {
                events,
                dumps: Vec::new(),
                window_seen,
            },
            ..ProbeResult::default()
        }
    }

    fn input<'a>(
        probe: &'a ProbeResult,
        messages: &'a [LoggedMessage],
        folder: &'a Path,
        mapping: &'a PathMapping,
    ) -> DiagnosticInput<'a> {
        DiagnosticInput {
            probe,
            monitor: None,
            messages,
            box_folder: folder,
            mapping,
            files: &[],
            game_folder: None,
            data: data(),
        }
    }

    fn blocked(time: i64) -> LoggedMessage {
        LoggedMessage {
            code: INTERNET_BLOCKED,
            text: "SBIE1307 … - Game.exe [GD_Test_1]".into(),
            time: Some(time),
        }
    }

    fn image() -> String {
        r"D:\Jeux\Signalis\SIGNALIS.exe".into()
    }

    #[test]
    fn a_game_that_runs_normally_has_no_problem() {
        let probe = probe(Vec::new(), true);
        let folder = PathBuf::from("/nonexistent");
        let mapping = PathMapping::default();
        let diagnostic = build(&input(&probe, &[], &folder, &mapping)).unwrap();
        assert_eq!(diagnostic.outcome, Outcome::RanNormally);
        assert!(diagnostic.logs.is_empty() && diagnostic.captures.is_empty());
        assert_eq!(diagnostic.synthesis.network, NetworkLink::None);
        // No diagnostic when the game did not run.
        let not_run = ProbeResult::default();
        assert!(build(&input(&not_run, &[], &folder, &mapping)).is_none());
    }

    #[test]
    fn a_crash_at_startup_gives_its_code() {
        let probe = probe(
            vec![GameEvent::Exit {
                time: START + 3_000,
                pid: 4,
                image: image(),
                code: 0xC000_0135,
            }],
            false,
        );
        let folder = PathBuf::from("/nonexistent");
        let mapping = PathMapping::default();
        let diagnostic = build(&input(&probe, &[], &folder, &mapping)).unwrap();
        assert_eq!(diagnostic.outcome, Outcome::Crashed);
        let synthesis = &diagnostic.synthesis;
        assert_eq!(synthesis.at_ms, Some(3_000));
        assert_eq!(synthesis.code, Some(0xC000_0135));
        assert!(synthesis.startup);
        assert_eq!(synthesis.program.as_deref(), Some("SIGNALIS.exe"));
        assert_eq!(diagnostic.events[0].kind, EventKind::Exit);
        assert_eq!(diagnostic.events[0].at_ms, 3_000);
        assert!(!is_error_code(0) && !is_error_code(1) && is_error_code(0xE06D_7363));
    }

    #[test]
    fn the_reason_of_a_game_that_never_opened_is_found() {
        use gd_install::prerequisites::Requirements;

        let folder = PathBuf::from("/nonexistent");
        let mapping = PathMapping::default();
        let cause = |events: Vec<GameEvent>, window, requirements: Requirements| {
            let mut probe = probe(events, window);
            probe.requirements = Some(requirements);
            let diagnostic = build(&input(&probe, &[], &folder, &mapping)).unwrap();
            diagnostic.synthesis.cause
        };
        let exit = |code| {
            vec![GameEvent::Exit {
                time: START + 500,
                pid: 4,
                image: image(),
                code,
            }]
        };
        let no_window = |text: Option<&str>| {
            let message = text.map(|text| GameEvent::Message {
                time: START + 900,
                pid: 4,
                image: image(),
                title: "Error".into(),
                text: text.into(),
            });
            let no_window = GameEvent::NoWindow {
                time: START + 20_000,
                pid: 4,
                image: image(),
            };
            message.into_iter().chain([no_window]).collect::<Vec<_>>()
        };
        let old = Lacking {
            reason: Lack::Outdated,
            installed: Some("14.29".into()),
            required: Some("14.38".into()),
            ..Lacking::missing(Prerequisite::VisualCppX64)
        };
        let lacking = |lacking: &Lacking| Requirements {
            lacking: vec![lacking.clone()],
            ..Requirements::default()
        };
        let directx = Lacking::missing(Prerequisite::DirectX);
        let prerequisite = |lacking: &Lacking| Some(Cause::Prerequisite(lacking.clone()));

        assert_eq!(
            cause(exit(0xC000_0135), false, lacking(&directx)),
            prerequisite(&directx)
        );
        let unknown = Requirements {
            unknown: vec!["steam_api64.dll".into()],
            ..Requirements::default()
        };
        assert_eq!(
            cause(exit(0xC000_0135), false, unknown.clone()),
            Some(Cause::Library {
                name: Some("steam_api64.dll".into())
            })
        );
        assert_eq!(cause(exit(0xC000_0005), false, unknown), None);
        // an older version is not blamed for any crash
        assert_eq!(cause(exit(0xC000_0005), false, lacking(&old)), None);
        assert_eq!(
            cause(exit(0xC000_0139), false, lacking(&old)),
            prerequisite(&old)
        );
        // Unreal names what is missing
        let text = "The following component(s) are required to run this program:\n\n\
                    Microsoft Visual C++ 2015-2022 Runtime";
        assert_eq!(
            cause(no_window(Some(text)), false, Requirements::default()),
            prerequisite(&Lacking::missing(Prerequisite::VisualCppX64))
        );
        let protected = Requirements {
            anti_cheat: Some(AntiCheat::BattlEye),
            ..Requirements::default()
        };
        assert_eq!(
            cause(no_window(Some("Error 30005")), false, protected.clone()),
            Some(Cause::AntiCheat {
                name: AntiCheat::BattlEye
            })
        );
        assert_eq!(
            cause(no_window(Some("No disc")), false, Requirements::default()),
            Some(Cause::Message(Message {
                title: "Error".into(),
                text: "No disc".into()
            }))
        );
        assert_eq!(cause(no_window(None), false, Requirements::default()), None);
        // the game opened: nothing kept it from starting
        assert_eq!(cause(exit(0xC000_0005), true, protected), None);
    }

    #[test]
    fn the_crash_reporter_of_unreal_is_a_crash() {
        let monitor = MonitorOutput {
            events: vec![MonitorEvent::ProcessStart {
                time: START + 8_000,
                pid: 9,
                parent_pid: 4,
                image: r"D:\Jeux\Demo\Engine\Binaries\Win64\CrashReportClient.exe".into(),
                command_line: String::new(),
            }],
            ..MonitorOutput::default()
        };
        let probe = probe(Vec::new(), true);
        let folder = PathBuf::from("/nonexistent");
        let mapping = PathMapping::default();
        let diagnostic = build(&DiagnosticInput {
            monitor: Some(&monitor),
            ..input(&probe, &[], &folder, &mapping)
        })
        .unwrap();
        assert_eq!(diagnostic.outcome, Outcome::Crashed);
        assert_eq!(diagnostic.events[0].kind, EventKind::CrashReport);
        assert_eq!(
            diagnostic.events[0].program.as_deref(),
            Some("CrashReportClient.exe")
        );
    }

    #[test]
    fn a_hang_after_a_blocked_attempt_is_a_coincidence_without_network_sign() {
        let events = vec![GameEvent::HangStart {
            time: START + 12_000,
            pid: 4,
            image: image(),
        }];
        let hung = probe(events, true);
        let messages = [blocked(START + 10_000), blocked(START - 30_000)];
        let folder = PathBuf::from("/nonexistent");
        let mapping = PathMapping::default();
        let diagnostic = build(&input(&hung, &messages, &folder, &mapping)).unwrap();
        assert_eq!(diagnostic.outcome, Outcome::Hung);
        let synthesis = &diagnostic.synthesis;
        assert_eq!(synthesis.at_ms, Some(12_000));
        assert_eq!(synthesis.network, NetworkLink::Coincidence);
        assert_eq!(synthesis.network_gap_ms, Some(2_000));
        // The attempt before the start of the game is not in the timeline.
        let kinds: Vec<EventKind> = diagnostic.events.iter().map(|e| e.kind).collect();
        assert_eq!(kinds, [EventKind::NetworkBlocked, EventKind::HangStart]);
        // A short hang that ended is not a problem.
        let short = probe(
            vec![
                GameEvent::HangStart {
                    time: START + 1_000,
                    pid: 4,
                    image: image(),
                },
                GameEvent::HangEnd {
                    time: START + 8_000,
                    pid: 4,
                },
            ],
            true,
        );
        let diagnostic = build(&input(&short, &[], &folder, &mapping)).unwrap();
        assert_eq!(diagnostic.outcome, Outcome::RanNormally);
    }

    #[test]
    fn a_network_wait_in_the_capture_makes_the_blocking_the_probable_cause() {
        let content = CaptureContent {
            threads: vec![ThreadSummary {
                id: 1,
                main: true,
                cpu_ms: 10,
                frames: vec![
                    Frame {
                        module: "ntdll.dll".into(),
                        function: Some("NtWaitForSingleObject".into()),
                    },
                    Frame {
                        module: "WS2_32.dll".into(),
                        function: Some("connect".into()),
                    },
                ],
                category: Some("network".into()),
            }],
            exception: None,
        };
        let hint = thread_hint(&content, data()).unwrap();
        assert_eq!(hint.module, "WS2_32.dll");
        assert_eq!(hint.function.as_deref(), Some("connect"));
        assert_eq!(hint.category.as_deref(), Some("network"));

        // The capture written by the probe is read from the box.
        let root = std::env::temp_dir().join(format!("gd-diagnostic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("drive").join("C").join("gd-probe-1")).unwrap();
        let mut hung = probe(
            vec![GameEvent::HangStart {
                time: START + 12_000,
                pid: 4,
                image: image(),
            }],
            true,
        );
        hung.diagnostic.dumps.push(ProbeDump {
            time: START + 27_000,
            pid: 4,
            image: image(),
            reason: DumpReason::Hung,
            file: r"C:\gd-probe-1\captures\4-1.dmp".into(),
            error: None,
        });
        let messages = [blocked(START + 10_000)];
        let mapping = PathMapping::default();
        let diagnostic = build(&input(&hung, &messages, &root, &mapping)).unwrap();
        // The file is missing: the capture says so and the link stays a coincidence.
        assert_eq!(diagnostic.captures.len(), 1);
        assert!(diagnostic.captures[0].error.is_some());
        assert_eq!(diagnostic.captures[0].at_ms, 27_000);
        assert_eq!(diagnostic.synthesis.network, NetworkLink::Coincidence);
        assert!(
            diagnostic
                .events
                .iter()
                .any(|e| e.kind == EventKind::Capture)
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn no_window_and_closed_games() {
        let folder = PathBuf::from("/nonexistent");
        let mapping = PathMapping::default();
        let probe_without_window = probe(
            vec![GameEvent::NoWindow {
                time: START + 20_000,
                pid: 4,
                image: image(),
            }],
            false,
        );
        let diagnostic = build(&input(&probe_without_window, &[], &folder, &mapping)).unwrap();
        assert_eq!(diagnostic.outcome, Outcome::NoWindow);
        assert_eq!(diagnostic.synthesis.at_ms, Some(20_000));
        let mut closed = probe(
            vec![GameEvent::Exit {
                time: START + 45_000,
                pid: 4,
                image: image(),
                code: 0,
            }],
            true,
        );
        closed.end_reason = Some(RunEndReason::AllProcessesExited);
        let diagnostic = build(&input(&closed, &[], &folder, &mapping)).unwrap();
        assert_eq!(diagnostic.outcome, Outcome::ClosedByUser);
        assert_eq!(diagnostic.synthesis.code, Some(0));
        assert_eq!(diagnostic.synthesis.at_ms, Some(45_000));
        assert!(!diagnostic.synthesis.startup);
    }

    fn trace(time: i64, kind: TraceKind, name: &str, caller: Option<&str>) -> SandboxTrace {
        SandboxTrace {
            time,
            pid: 4,
            kind,
            name: name.into(),
            caller: caller.map(str::to_owned),
            opened: false,
        }
    }

    #[test]
    fn a_wait_in_the_sandbox_layer_names_the_rpc_call_and_the_service() {
        let frames = crate::dump::tests::signalis_frames();
        let content = CaptureContent {
            threads: vec![ThreadSummary {
                id: 1,
                main: true,
                cpu_ms: 3,
                category: dump::classify(&frames, data()),
                frames,
            }],
            exception: None,
        };
        let hint = thread_hint(&content, data()).unwrap();
        assert_eq!(hint.module, "RPCRT4.dll");
        assert_eq!(
            hint.function.as_deref(),
            Some("RpcBindingFromStringBindingW")
        );
        assert_eq!(hint.category.as_deref(), Some("sandbox_ipc"));

        let at = START + 7_000;
        let traces = [
            trace(START - 60_000, TraceKind::Ipc, r"\RPC Control\old", None),
            trace(
                START + 1_000,
                TraceKind::Rpc,
                "ncalrpc:",
                Some("BluetoothApis.dll"),
            ),
            trace(START + 2_000, TraceKind::Rpc, "ncalrpc:", Some("Game.exe")),
        ];
        let service = service_hint(&traces, Some(4), at, data()).unwrap();
        assert_eq!(service.id.as_deref(), Some("bthserv"));
        assert_eq!(service.name, "ncalrpc:");
        // Read by the collector just after the freeze was noticed: still linked.
        let late = [trace(
            at + 100,
            TraceKind::Rpc,
            "ncalrpc:",
            Some("BluetoothApis.dll"),
        )];
        assert!(service_hint(&late, Some(4), at, data()).is_some());
        assert!(service_hint(&late, Some(4), at - 3_000, data()).is_none());
        // Another process, or too long before: nothing.
        assert!(service_hint(&traces, Some(5), at, data()).is_none());
        assert!(service_hint(&traces, Some(4), START + 30_000, data()).is_none());
        // A binding redirected by Sandboxie to an opened port was not refused.
        let mut opened = traces[1].clone();
        opened.opened = true;
        assert!(service_hint(&[opened], Some(4), at, data()).is_none());
        // A refused object of an unknown service is still named.
        let unknown = [trace(
            START + 1_000,
            TraceKind::Ipc,
            r"\RPC Control\Xyz",
            None,
        )];
        let service = service_hint(&unknown, Some(4), at, data()).unwrap();
        assert_eq!(service.id, None);
        assert_eq!(service.name, r"\RPC Control\Xyz");
    }

    #[test]
    fn a_temporary_stall_is_told_apart_from_a_hang() {
        let folder = PathBuf::from("/nonexistent");
        let mapping = PathMapping::default();
        // Signalis: frozen from 0:02 to 0:35, then closed at once.
        let mut closed = probe(
            vec![
                GameEvent::HangStart {
                    time: START + 2_000,
                    pid: 4,
                    image: image(),
                },
                GameEvent::HangEnd {
                    time: START + 35_000,
                    pid: 4,
                },
                GameEvent::Exit {
                    time: START + 35_000,
                    pid: 4,
                    image: image(),
                    code: 0,
                },
            ],
            true,
        );
        closed.end_reason = Some(RunEndReason::AllProcessesExited);
        let diagnostic = build(&input(&closed, &[], &folder, &mapping)).unwrap();
        assert_eq!(diagnostic.outcome, Outcome::Stalled);
        let synthesis = &diagnostic.synthesis;
        assert_eq!(synthesis.duration_ms, Some(33_000));
        assert!(synthesis.startup && synthesis.stopped_after);
        assert_eq!(synthesis.at_ms, Some(2_000));

        // Frozen 30 seconds, then 60 seconds of normal execution.
        let mut resumed = probe(
            vec![
                GameEvent::HangStart {
                    time: START + 5_000,
                    pid: 4,
                    image: image(),
                },
                GameEvent::HangEnd {
                    time: START + 35_000,
                    pid: 4,
                },
            ],
            true,
        );
        resumed.run_finished_at = Some(START + 95_000);
        let diagnostic = build(&input(&resumed, &[], &folder, &mapping)).unwrap();
        assert_eq!(diagnostic.outcome, Outcome::Stalled);
        assert!(!diagnostic.synthesis.stopped_after);
        assert_eq!(diagnostic.synthesis.duration_ms, Some(30_000));
    }
}
