//! Progress reporting and cancellation.

use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;

/// Step of an installation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Preparing,
    Extracting,
    Mounting,
    /// A silent installer is running.
    Installing,
    /// The installer window is open: the user completes the installation.
    InstallingInteractive,
    /// Windows asks the user for administrator rights.
    WaitingElevation,
    Copying,
    Detecting,
    /// The game is copied before an installer changes it.
    BackingUp,
    /// The previous version of the game is put back.
    Restoring,
}

/// Progress of an installation. `total` is 0 when the amount of work is unknown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub phase: Phase,
    pub done: u64,
    pub total: u64,
    /// File or step being processed.
    pub detail: Option<String>,
}

impl Progress {
    pub fn new(phase: Phase) -> Self {
        Progress {
            phase,
            done: 0,
            total: 0,
            detail: None,
        }
    }
}

/// Receives progress and tells whether the installation must stop.
pub trait Observer: Sync {
    fn progress(&self, progress: Progress);
    fn cancelled(&self) -> bool;
}

/// Observer that ignores progress and is never cancelled.
pub struct Silent;

impl Observer for Silent {
    fn progress(&self, _progress: Progress) {}

    fn cancelled(&self) -> bool {
        false
    }
}

/// Observer forwarding progress to a closure, with a cancellation flag.
pub struct Callback<'a, F: Fn(Progress) + Sync> {
    pub on_progress: F,
    pub cancel: &'a AtomicBool,
}

impl<F: Fn(Progress) + Sync> Observer for Callback<'_, F> {
    fn progress(&self, progress: Progress) {
        (self.on_progress)(progress);
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

/// Throttles byte-level progress so that observers are not flooded.
pub(crate) struct ByteProgress<'a> {
    observer: &'a dyn Observer,
    phase: Phase,
    total: u64,
    done: u64,
    reported: u64,
    detail: Option<String>,
}

/// Minimum amount of bytes between two reports.
const REPORT_STEP: u64 = 8 * 1024 * 1024;

impl<'a> ByteProgress<'a> {
    pub(crate) fn new(observer: &'a dyn Observer, phase: Phase, total: u64) -> Self {
        let tracker = ByteProgress {
            observer,
            phase,
            total,
            done: 0,
            reported: 0,
            detail: None,
        };
        tracker.report();
        tracker
    }

    pub(crate) fn set_detail(&mut self, detail: impl Into<String>) {
        self.detail = Some(detail.into());
    }

    pub(crate) fn add(&mut self, bytes: u64) {
        self.done = self.done.saturating_add(bytes);
        if self.done.saturating_sub(self.reported) >= REPORT_STEP {
            self.reported = self.done;
            self.report();
        }
    }

    pub(crate) fn finish(&mut self) {
        self.reported = self.done;
        self.report();
    }

    pub(crate) fn cancelled(&self) -> bool {
        self.observer.cancelled()
    }

    fn report(&self) {
        self.observer.progress(Progress {
            phase: self.phase,
            done: self.done,
            total: self.total.max(self.done),
            detail: self.detail.clone(),
        });
    }
}
