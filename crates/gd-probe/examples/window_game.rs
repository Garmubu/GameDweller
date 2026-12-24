//! Harmless program used by the `e2e` example to check the diagnostic of the isolated
//! test. What it does depends on its file name:
//! - `NormalGame.exe` shows a window and processes its messages for 60 seconds;
//! - `HungGame.exe` shows a window, tries to reach an Internet address (blocked by
//!   Sandboxie), writes the failure in its log, then stops processing its messages: the
//!   window stops responding;
//! - `FaultyGame.exe` shows a window, then ends after 2 seconds with the code `0xC0000005`
//!   (invalid memory access). Its name does not hold `crash`, which marks crash reporters
//!   that are never the game;
//! - `BluetoothGame.exe` shows a window, makes a local RPC binding (traced by Sandboxie),
//!   registers with the Bluetooth service of Windows like a Unity game at startup without
//!   processing its messages meanwhile, writes how long it took in its log, then processes
//!   its messages for 60 seconds;
//! - `NetworkGame.exe` shows a window and tries twice a second to reach the Internet in three
//!   ways (connection, datagram, name resolution), writing each result in its log;
//! - `MessageGame.exe` only shows the message of an Unreal game that lacks Visual C++.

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

/// Writes the log of the game, as a game engine would (`%LOCALAPPDATA%\<name>\<name>.log`).
#[cfg(windows)]
fn write_log(name: &str, lines: &[&str]) {
    let Some(folder) = std::env::var_os("LOCALAPPDATA") else {
        return;
    };
    let folder = std::path::Path::new(&folder).join(name);
    if std::fs::create_dir_all(&folder).is_ok() {
        let _ = std::fs::write(folder.join(format!("{name}.log")), lines.join("\r\n"));
    }
}

/// Local RPC binding made by the game itself (traced by Sandboxie with `IpcTrace`).
#[cfg(windows)]
fn rpc_bind() -> bool {
    use windows::Win32::System::Rpc::{RpcBindingFree, RpcBindingFromStringBindingW};
    use windows::core::HSTRING;

    let text = HSTRING::from("ncalrpc:[GameDwellerE2E]");
    let mut binding: *mut core::ffi::c_void = std::ptr::null_mut();
    // SAFETY: valid string binding and output pointer; the binding is freed below.
    let status = unsafe { RpcBindingFromStringBindingW(&text, &raw mut binding) };
    if status.0 != 0 {
        return false;
    }
    // SAFETY: the binding was created above.
    let _ = unsafe { RpcBindingFree(&raw mut binding) };
    true
}

/// Registers for Bluetooth authentication requests: an RPC call to the Bluetooth service
/// of Windows (`bthserv`), made by `BluetoothApis.dll`. Returns the error code.
#[cfg(windows)]
fn bluetooth_query() -> u32 {
    use windows::Win32::Devices::Bluetooth::{
        BLUETOOTH_AUTHENTICATION_CALLBACK_PARAMS, BluetoothRegisterForAuthenticationEx,
        BluetoothUnregisterAuthentication,
    };
    use windows::core::BOOL;

    unsafe extern "system" fn ignore(
        _parameter: *const core::ffi::c_void,
        _request: *const BLUETOOTH_AUTHENTICATION_CALLBACK_PARAMS,
    ) -> BOOL {
        BOOL(0)
    }

    let mut registration = 0isize;
    // SAFETY: valid output pointer and callback; the registration is released below.
    let status = unsafe {
        BluetoothRegisterForAuthenticationEx(None, &raw mut registration, Some(ignore), None)
    };
    if status == 0 {
        // SAFETY: the registration was created above.
        let _ = unsafe { BluetoothUnregisterAuthentication(registration) };
    }
    status
}

/// Tries to reach the Internet for 30 seconds, and writes what gets through.
#[cfg(windows)]
fn try_network() {
    use std::io::Write;
    use std::net::{SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
    use std::time::{Duration, Instant};

    /// DNS query for `example.com`.
    const QUERY: &[u8] =
        b"\x12\x34\x01\x00\x00\x01\x00\x00\x00\x00\x00\x00\x07example\x03com\x00\x00\x01\x00\x01";
    const WAIT: Duration = Duration::from_millis(800);

    write_log("NetworkGame", &["Starting NetworkGame", ""]);
    let Some(folder) = std::env::var_os("LOCALAPPDATA") else {
        return;
    };
    let path = std::path::Path::new(&folder).join(r"NetworkGame\NetworkGame.log");
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(30) {
        let tcp = TcpStream::connect_timeout(&SocketAddr::from(([1, 1, 1, 1], 443)), WAIT);
        let udp = || -> std::io::Result<usize> {
            let socket = UdpSocket::bind("0.0.0.0:0")?;
            socket.set_read_timeout(Some(WAIT))?;
            socket.send_to(QUERY, "1.1.1.1:53")?;
            socket.recv(&mut [0u8; 512])
        };
        let udp = udp();
        let name = format!("gd{}.example.com:80", started.elapsed().as_millis());
        let known = ("example.com", 80).to_socket_addrs().is_ok();
        let resolved = known || name.to_socket_addrs().is_ok();
        let line = format!(
            "{} tcp {} udp {} dns {}\r\n",
            started.elapsed().as_millis(),
            if tcp.is_ok() { "OPEN" } else { "blocked" },
            if udp.is_ok() { "OPEN" } else { "blocked" },
            if resolved { "OPEN" } else { "blocked" },
        );
        if let Ok(mut file) = std::fs::OpenOptions::new().append(true).open(&path) {
            let _ = file.write_all(line.as_bytes());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The message of an Unreal game that lacks a component of Windows, until it is closed.
#[cfg(windows)]
fn show_message() {
    use windows::Win32::UI::WindowsAndMessaging::{MB_OK, MessageBoxW};
    use windows::core::w;

    // SAFETY: constant strings, no owner window.
    unsafe {
        MessageBoxW(
            None,
            w!(
                "The following component(s) are required to run this program:\n\nMicrosoft Visual C++ Runtime"
            ),
            w!("Error"),
            MB_OK,
        )
    };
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
    if name == "messagegame" {
        show_message();
        return;
    }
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
            write_log(
                "HungGame",
                &[
                    "Starting HungGame",
                    "Connecting to the update server 192.0.2.1:443",
                    &format!("Error: socket connect failed: {failure}"),
                    "Waiting for the server",
                ],
            );
            // The main thread no longer processes its messages: the window freezes.
            std::thread::sleep(Duration::from_secs(300));
        }
        "faultygame" => std::process::exit(0xC000_0005_u32 as i32),
        "bluetoothgame" => {
            let bound = rpc_bind();
            let started = std::time::Instant::now();
            let status = bluetooth_query();
            let elapsed = started.elapsed().as_millis();
            write_log(
                "BluetoothGame",
                &[
                    &format!("RPC binding made: {bound}"),
                    &format!("Bluetooth query took {elapsed} ms (status {status})"),
                ],
            );
            window::pump(Duration::from_secs(60));
        }
        "networkgame" => {
            std::thread::spawn(try_network);
            window::pump(Duration::from_secs(60));
        }
        _ => window::pump(Duration::from_secs(60)),
    }
}

#[cfg(not(windows))]
fn main() {}
