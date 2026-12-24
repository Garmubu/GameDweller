//! Network filter of Sandboxie during a test.
//!
//! * `gd-probe filter …` runs outside of the box: it turns the filter on, watches it, and puts
//!   it back as it was at the end of the test or when the application stops. If something
//!   turns it off, the programs of the box are stopped at once: their network would be open.
//! * [`check_blocked`] runs in the box, before anything of the download.

use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::Result;
use gd_common::win::{process_image, terminate_process};
use gd_monitor::model::FilterState;
use gd_sandbox::api::SbieApi;
use gd_sandbox::{Sandboxie, filter};

use crate::{Options, write_json};

/// Interval between two checks of the filter.
const CHECK_INTERVAL: Duration = Duration::from_millis(50);
/// Longest wait for the end of the programs of the box.
const STOP_TIMEOUT: Duration = Duration::from_secs(5);
/// An address of the documentation range (RFC 5737): it belongs to nobody.
const TEST_ADDRESS: ([u8; 4], u16) = ([192, 0, 2, 1], 443);
/// Longest wait for the refusal, which is immediate.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
/// `WSAEACCES`: the connection is refused by the filter, or the socket by the box.
const ACCESS_DENIED: i32 = 10_013;

/// Turns the filter on and keeps it on for the time of a test.
pub fn run(options: &Options) -> Result<()> {
    let box_name = options.get("box")?;
    let state_path = options.path("state")?;
    let stop_path = options.path("stop")?;
    let previous = options.path("previous")?;
    let parent = options.get("parent")?.parse::<u32>()?;
    let max = Duration::from_secs(options.seconds("max-secs", 3600));
    let sandboxie = Sandboxie::new(options.path("sandboxie")?);
    let api = SbieApi::load(sandboxie.root())?;

    if let Err(error) = filter::enable(&sandboxie, &api, &previous) {
        let state = FilterState {
            error: Some(error.to_string()),
            ..FilterState::default()
        };
        return write_json(&state_path, &state);
    }
    write_json(
        &state_path,
        &FilterState {
            active: true,
            ..FilterState::default()
        },
    )?;
    let started = Instant::now();
    let mut lost = false;
    while !stop_path.exists() {
        lost = !api.is_filter_active();
        if lost || started.elapsed() > max || process_image(parent).is_none() {
            stop_box(&sandboxie, &api, box_name);
            break;
        }
        std::thread::sleep(CHECK_INTERVAL);
    }
    write_json(
        &state_path,
        &FilterState {
            lost,
            ..FilterState::default()
        },
    )?;
    Ok(filter::restore(&sandboxie, &api, &previous)?)
}

/// Puts the filter back as it was before a test that was interrupted.
pub fn restore(options: &Options) -> Result<()> {
    let sandboxie = Sandboxie::new(options.path("sandboxie")?);
    let api = SbieApi::load(sandboxie.root())?;
    Ok(filter::restore(
        &sandboxie,
        &api,
        &options.path("previous")?,
    )?)
}

/// Stops the programs of the box: directly, which is immediate, then through Sandboxie.
fn stop_box(sandboxie: &Sandboxie, api: &SbieApi, box_name: &str) {
    let started = Instant::now();
    while started.elapsed() < STOP_TIMEOUT {
        let running = api.box_processes(box_name);
        if running.is_empty() {
            return;
        }
        for pid in running {
            terminate_process(pid);
        }
        std::thread::sleep(CHECK_INTERVAL);
    }
    let _ = sandboxie.terminate(box_name);
}

/// Checks, in the box, that the filter is on and that a connection is refused.
pub fn check_blocked(sandboxie: Option<&Path>) -> Result<(), String> {
    let is_active = sandboxie
        .and_then(|root| SbieApi::load(root).ok())
        .is_some_and(|api| api.is_filter_active());
    if !is_active {
        return Err("the network filter is off".to_owned());
    }
    match TcpStream::connect_timeout(&SocketAddr::from(TEST_ADDRESS), CONNECT_TIMEOUT) {
        Err(error) if error.raw_os_error() == Some(ACCESS_DENIED) => Ok(()),
        Err(error) => Err(format!("a connection was not refused: {error}")),
        Ok(_) => Err("a connection was accepted".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_without_the_filter_is_not_blocked() {
        assert!(check_blocked(None).is_err());
        assert!(check_blocked(Some(Path::new("missing"))).is_err());
    }
}
