//! Small GUI program started in the test box by the `validate` example, like the probe:
//! each command performs one action and exits with 0 on success, 1 on failure.
//!
//! Commands: `write-file <path>`, `read-file <path>`, `write-registry <subkey>`
//! (under HKLM), `connect <host:port>`, `sleep <seconds>`.

#![windows_subsystem = "windows"]

use std::time::Duration;

fn run(command: &str, argument: &str) -> bool {
    match command {
        "write-file" => std::fs::write(argument, b"boxed").is_ok(),
        "read-file" => std::fs::read(argument).is_ok(),
        "connect" => std::net::ToSocketAddrs::to_socket_addrs(argument)
            .ok()
            .and_then(|mut addresses| addresses.next())
            .is_some_and(|address| {
                std::net::TcpStream::connect_timeout(&address, Duration::from_secs(5)).is_ok()
            }),
        "sleep" => {
            std::thread::sleep(Duration::from_secs(argument.parse().unwrap_or(30)));
            true
        }
        "write-registry" => write_registry(argument),
        _ => false,
    }
}

#[cfg(windows)]
fn write_registry(subkey: &str) -> bool {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_LOCAL_MACHINE, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
        RegCreateKeyExW, RegSetValueExW,
    };
    use windows::core::{HSTRING, PCWSTR};

    let name = HSTRING::from(subkey);
    let mut key = HKEY::default();
    // SAFETY: valid key name and output pointer.
    let created = unsafe {
        RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            &name,
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &raw mut key,
            None,
        )
    };
    if created != ERROR_SUCCESS {
        return false;
    }
    let data: Vec<u8> = "1\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
    // SAFETY: the key was created above.
    let written = unsafe { RegSetValueExW(key, &HSTRING::from("Run"), None, REG_SZ, Some(&data)) };
    // SAFETY: the key is closed once.
    let _ = unsafe { RegCloseKey(key) };
    written == ERROR_SUCCESS
}

#[cfg(not(windows))]
fn write_registry(_subkey: &str) -> bool {
    false
}

fn main() {
    let mut args = std::env::args().skip(1);
    let command = args.next().unwrap_or_default();
    let argument = args.next().unwrap_or_default();
    std::process::exit(if run(&command, &argument) { 0 } else { 1 });
}
