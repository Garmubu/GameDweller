//! Harmless program used by the `e2e` example: it needs `d3dx9_43.dll`, which Windows does not
//! include. Windows refuses to start it when this library is missing.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    #[link(name = "d3dx9_43", kind = "raw-dylib")]
    unsafe extern "system" {
        fn D3DXCheckVersion(d3d_version: u32, d3dx_version: u32) -> i32;
    }
    // SAFETY: plain numbers: the versions of Direct3D 9 and of this library.
    let is_expected = unsafe { D3DXCheckVersion(32, 43) } != 0;
    std::thread::sleep(std::time::Duration::from_secs(60));
    std::process::exit(i32::from(!is_expected));
}

#[cfg(not(windows))]
fn main() {}
