//! Network filter of Sandboxie, based on the Windows Filtering Platform: it blocks the
//! connections of the boxes with `AllowNetworkAccess=n` ([`crate::config::NetworkMode::Filter`]).
//!
//! It is a setting of the whole Sandboxie installation, off by default: it is only turned on
//! during a test, with the agreement of the user, then put back as it was. The driver applies
//! it at once. Its previous value is kept in a file, so that an interrupted test is repaired
//! at the next start.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::api::SbieApi;
use crate::control::Sandboxie;
use crate::error::{Result, SandboxError};

const SECTION: &str = "GlobalSettings";
const SETTING: &str = "NetworkEnableWFP";
/// Longest wait for the driver.
const TIMEOUT: Duration = Duration::from_secs(5);

/// Turns the filter on, unless the user already uses it. `previous` receives the value to
/// put back with [`restore`].
pub fn enable(sandboxie: &Sandboxie, api: &SbieApi, previous: &Path) -> Result<()> {
    if api.is_filter_active() {
        return Ok(());
    }
    let value = sandboxie.query(SECTION, SETTING).unwrap_or_default();
    let value = value.lines().next().unwrap_or_default().trim();
    std::fs::write(previous, value).map_err(|error| SandboxError::io(previous, error))?;
    let result = sandboxie
        .set(SECTION, SETTING, "y")
        .and_then(|()| api.apply_global_settings())
        .and_then(|()| wait_until_active(api));
    if result.is_err()
        && let Err(error) = restore(sandboxie, api, previous)
    {
        tracing::warn!(%error, "could not put the network filter back as it was");
    }
    result
}

fn wait_until_active(api: &SbieApi) -> Result<()> {
    let started = Instant::now();
    while !api.is_filter_active() {
        if started.elapsed() > TIMEOUT {
            return Err(SandboxError::FilterUnavailable);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// Puts the filter back as it was before [`enable`]. Nothing to do without the file
/// `previous`.
pub fn restore(sandboxie: &Sandboxie, api: &SbieApi, previous: &Path) -> Result<()> {
    let Ok(value) = std::fs::read_to_string(previous) else {
        return Ok(());
    };
    sandboxie.set(SECTION, SETTING, value.trim())?;
    api.apply_global_settings()?;
    std::fs::remove_file(previous).map_err(|error| SandboxError::io(previous, error))
}
