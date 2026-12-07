//! Harmless program used by the `e2e` example in `--baseline` mode: it only waits a few
//! seconds, so that the registry changes of the box are those of Windows, of Sandboxie and
//! of the probe (the background noise of every test).

#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    std::thread::sleep(std::time::Duration::from_secs(5));
}
