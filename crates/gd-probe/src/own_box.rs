//! Programs of the box and programs of the real machine.
//!
//! A program of the box sees the ones that run outside. While the update of an installed
//! game is tested, the user may play this game: its program has the same path as the one
//! tested, and only Sandboxie tells them apart.

use std::path::Path;

use gd_sandbox::api::SbieApi;

/// The box this program runs in.
pub struct OwnBox(Option<(SbieApi, String)>);

impl OwnBox {
    /// `sandboxie` is the installation folder of Sandboxie.
    pub fn of_this_process(sandboxie: Option<&Path>) -> Self {
        Self(sandboxie.and_then(|root| {
            let api = SbieApi::load(root).ok()?;
            let name = api.process_box(std::process::id())?;
            Some((api, name))
        }))
    }

    /// Outside of a box, or without the interface of Sandboxie: nothing is left out.
    #[cfg(test)]
    pub fn unknown() -> Self {
        Self(None)
    }

    /// Whether a program runs in this box.
    pub fn holds(&self, pid: u32) -> bool {
        match &self.0 {
            Some((api, name)) => api.process_box(pid).as_ref() == Some(name),
            None => true,
        }
    }
}
