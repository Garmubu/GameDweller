//! Harmless program used by the `e2e` example to check the diagnostic of the isolated
//! test. What it does depends on its file name:
//! - `NormalGame.exe` shows a window and processes its messages for 60 seconds;
//! - `HungGame.exe` shows a window, tries to reach an Internet address (blocked by
//!   Sandboxie), writes the failure in its log, then stops processing its messages: the
//!   window stops responding;
//! - `FaultyGame.exe` shows a window, then ends after 2 seconds with the code `0xC0000005`
//!   (invalid memory access). Its name does not hold `crash`, which marks crash reporters
//!   that are never the game.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod window {
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DispatchMessageW, MSG, PM_REMOVE,
        PeekMessageW, RegisterClassW, TranslateMessage, WINDOW_EX_STYLE, WNDCLASSW,
        WS_OVERLAPPEDWINDOW, WS_VISIBLE,
    };
    use windows::core::PCWSTR;

    unsafe extern "system" fn procedure(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        // SAFETY: default processing of a message of our own window.
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }

    /// Opens a visible window.
    pub fn open(title: &str) -> windows::core::Result<HWND> {
        let class = gd_common::win::wide("GameDwellerTestWindow");
        let title = gd_common::win::wide(title);
        // SAFETY: the class and title strings outlive the calls; the window procedure
        // only forwards to `DefWindowProcW`.
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let definition = WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: instance.into(),
                lpszClassName: PCWSTR(class.as_ptr()),
                ..Default::default()
            };
            RegisterClassW(&definition);
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                PCWSTR(class.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                640,
                360,
                None,
                None,
                Some(instance.into()),
                None,
            )
        }
    }

    /// Processes the messages of the thread for `duration`.
    pub fn pump(duration: Duration) {
        let end = Instant::now() + duration;
        let mut message = MSG::default();
        while Instant::now() < end {
            // SAFETY: `message` is a valid buffer for the messages of this thread.
            unsafe {
                while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    }
}

/// Writes the log of the frozen game, as a game engine would.
#[cfg(windows)]
fn write_log(lines: &[&str]) {
    let Some(folder) = std::env::var_os("LOCALAPPDATA") else {
        return;
    };
    let folder = std::path::Path::new(&folder).join("HungGame");
    if std::fs::create_dir_all(&folder).is_ok() {
        let _ = std::fs::write(folder.join("HungGame.log"), lines.join("\r\n"));
    }
}

#[cfg(windows)]
fn main() {
    use std::time::Duration;

    let name = std::env::current_exe()
        .ok()
        .and_then(|path| {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().to_lowercase())
        })
        .unwrap_or_default();
    if window::open(&name).is_err() {
        std::process::exit(2);
    }
    window::pump(Duration::from_secs(2));
    match name.as_str() {
        "hunggame" => {
            let address = std::net::SocketAddr::from(([192, 0, 2, 1], 443));
            let attempt = std::net::TcpStream::connect_timeout(&address, Duration::from_secs(2));
            let failure = match attempt {
                Ok(_) => "no error".to_owned(),
                Err(error) => error.to_string(),
            };
            write_log(&[
                "Starting HungGame",
                "Connecting to the update server 192.0.2.1:443",
                &format!("Error: socket connect failed: {failure}"),
                "Waiting for the server",
            ]);
            // The main thread no longer processes its messages: the window freezes.
            std::thread::sleep(Duration::from_secs(300));
        }
        "faultygame" => std::process::exit(0xC000_0005_u32 as i32),
        _ => window::pump(Duration::from_secs(60)),
    }
}

#[cfg(not(windows))]
fn main() {}
