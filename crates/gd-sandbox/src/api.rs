//! Access to the Sandboxie driver through `SbieDll.dll` (loaded from the Sandboxie
//! folder): processes of a box and Sandboxie messages.
//!
//! Only used by the elevated collector of the probe, never by the application itself.

use std::path::Path;

use crate::error::{Result, SandboxError};

/// A message issued by Sandboxie (`SBIE1307`: Internet access denied…).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SbieMessage {
    /// Message number (`1307`).
    pub code: u32,
    pub pid: u32,
    /// Message parameters (program, box…), separated by spaces.
    pub text: String,
}

/// Splits the parameter strings of a message buffer (NUL separated).
pub fn message_text(buffer: &[u16]) -> String {
    buffer
        .split(|c| *c == 0)
        .filter(|part| !part.is_empty())
        .map(String::from_utf16_lossy)
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;

    use windows::Win32::Foundation::{FreeLibrary, HMODULE};
    use windows::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW,
    };
    use windows::core::{PCSTR, PCWSTR};

    use super::*;

    type GetVersionFn = unsafe extern "system" fn(*mut u16) -> i32;
    type QueryProcessFn =
        unsafe extern "system" fn(*mut c_void, *mut u16, *mut u16, *mut u16, *mut u32) -> i32;
    type EnumProcessFn = unsafe extern "system" fn(*const u16, u8, u32, *mut u32, *mut u32) -> i32;
    type GetMessageFn =
        unsafe extern "system" fn(*mut u32, u32, *mut u32, *mut u32, *mut u16, u32) -> u32;

    /// Maximum number of processes returned for a box.
    const MAX_PROCESSES: usize = 512;
    /// `BOXNAME_COUNT`.
    const BOX_NAME_LENGTH: usize = 34;
    /// `STATUS_SUCCESS`.
    const SUCCESS: u32 = 0;

    /// Functions of `SbieDll.dll`.
    pub struct SbieApi {
        module: HMODULE,
        get_version: GetVersionFn,
        query_process: QueryProcessFn,
        enum_process: EnumProcessFn,
        get_message: Option<GetMessageFn>,
    }

    fn function(
        module: HMODULE,
        name: &'static [u8],
    ) -> Option<unsafe extern "system" fn() -> isize> {
        // SAFETY: `name` is a null-terminated ASCII string and `module` is loaded.
        unsafe { GetProcAddress(module, PCSTR(name.as_ptr())) }
    }

    impl SbieApi {
        /// Loads `SbieDll.dll` from the Sandboxie folder.
        pub fn load(root: &Path) -> Result<Self> {
            let path = crate::install::wide(root.join("SbieDll.dll").as_os_str());
            // SAFETY: valid null-terminated path; the module is released on drop.
            let module = unsafe {
                LoadLibraryExW(PCWSTR(path.as_ptr()), None, LOAD_WITH_ALTERED_SEARCH_PATH)
            }
            .map_err(|error| SandboxError::Api(error.message()))?;
            let missing = |name: &str| {
                // SAFETY: the module was loaded above and is not used afterwards.
                let _ = unsafe { FreeLibrary(module) };
                SandboxError::Api(format!("{name} is missing from SbieDll.dll"))
            };
            let get_version = function(module, b"SbieApi_GetVersion\0")
                .ok_or_else(|| missing("SbieApi_GetVersion"))?;
            let query_process = function(module, b"SbieApi_QueryProcess\0")
                .ok_or_else(|| missing("SbieApi_QueryProcess"))?;
            let enum_process = function(module, b"SbieApi_EnumProcessEx\0")
                .ok_or_else(|| missing("SbieApi_EnumProcessEx"))?;
            let get_message = function(module, b"SbieApi_GetMessage\0");
            // SAFETY: the exported functions have the signatures declared in
            // Sandboxie's `sbieapi.h`.
            unsafe {
                Ok(SbieApi {
                    module,
                    get_version: std::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        GetVersionFn,
                    >(get_version),
                    query_process: std::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        QueryProcessFn,
                    >(query_process),
                    enum_process: std::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        EnumProcessFn,
                    >(enum_process),
                    get_message: get_message.map(|function| {
                        std::mem::transmute::<unsafe extern "system" fn() -> isize, GetMessageFn>(
                            function,
                        )
                    }),
                })
            }
        }

        /// Version of the running Sandboxie driver.
        pub fn version(&self) -> Option<String> {
            let mut buffer = [0u16; 16];
            // SAFETY: the buffer has the 16 characters required by the API.
            let status = unsafe { (self.get_version)(buffer.as_mut_ptr()) };
            if status != 0 {
                return None;
            }
            let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
            Some(String::from_utf16_lossy(&buffer[..end]))
        }

        /// Box of a process, if it runs in a sandbox.
        pub fn process_box(&self, pid: u32) -> Option<String> {
            let mut box_name = [0u16; BOX_NAME_LENGTH];
            let mut image = [0u16; 96];
            let mut sid = [0u16; 96];
            let mut session = 0u32;
            // SAFETY: buffers have the sizes documented in `sbieapi.h`; the process id
            // is passed as a handle-sized value, as the API expects.
            let status = unsafe {
                (self.query_process)(
                    pid as usize as *mut c_void,
                    box_name.as_mut_ptr(),
                    image.as_mut_ptr(),
                    sid.as_mut_ptr(),
                    &raw mut session,
                )
            };
            if status != 0 {
                return None;
            }
            let end = box_name
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(box_name.len());
            (end > 0).then(|| String::from_utf16_lossy(&box_name[..end]))
        }

        /// Processes running in a box, in every session.
        pub fn box_processes(&self, box_name: &str) -> Vec<u32> {
            let mut name: Vec<u16> = box_name.encode_utf16().take(BOX_NAME_LENGTH - 1).collect();
            name.resize(BOX_NAME_LENGTH, 0);
            let mut pids = [0u32; MAX_PROCESSES];
            // SAFETY: `pids` holds the 512 entries required by the API; the first entry
            // receives the count.
            let status = unsafe {
                (self.enum_process)(
                    name.as_ptr(),
                    1,
                    u32::MAX,
                    pids.as_mut_ptr(),
                    std::ptr::null_mut(),
                )
            };
            if status != 0 {
                return Vec::new();
            }
            let count = (pids[0] as usize).min(MAX_PROCESSES - 1);
            pids[1..=count].to_vec()
        }

        /// Next Sandboxie message after `cursor` (updated), if any.
        pub fn next_message(&self, cursor: &mut u32) -> Option<SbieMessage> {
            let get_message = self.get_message?;
            let mut buffer = vec![0u16; 1024];
            let mut code = 0u32;
            let mut pid = 0u32;
            // SAFETY: the buffer length is given in bytes; `cursor` is updated by the
            // driver.
            let status = unsafe {
                get_message(
                    cursor,
                    u32::MAX,
                    &raw mut code,
                    &raw mut pid,
                    buffer.as_mut_ptr(),
                    (buffer.len() * 2) as u32,
                )
            };
            if status != SUCCESS {
                return None;
            }
            Some(SbieMessage {
                code: code & 0xFFFF,
                pid,
                text: message_text(&buffer),
            })
        }
    }

    impl Drop for SbieApi {
        fn drop(&mut self) {
            // SAFETY: the module was loaded by `load` and is released once.
            let _ = unsafe { FreeLibrary(self.module) };
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub struct SbieApi;

    impl SbieApi {
        pub fn load(_root: &Path) -> Result<Self> {
            Err(SandboxError::Unsupported)
        }

        pub fn version(&self) -> Option<String> {
            None
        }

        pub fn process_box(&self, _pid: u32) -> Option<String> {
            None
        }

        pub fn box_processes(&self, _box_name: &str) -> Vec<u32> {
            Vec::new()
        }

        pub fn next_message(&self, _cursor: &mut u32) -> Option<SbieMessage> {
            None
        }
    }
}

pub use imp::SbieApi;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_parameters() {
        let buffer: Vec<u16> = "powershell.exe\0GD_Test_3\0\0\0".encode_utf16().collect();
        assert_eq!(message_text(&buffer), "powershell.exe GD_Test_3");
    }
}
