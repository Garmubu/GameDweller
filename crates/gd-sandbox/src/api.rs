//! Access to the Sandboxie driver through `SbieDll.dll` (loaded from the Sandboxie
//! folder): processes of a box, Sandboxie messages and the resource access monitor.
//!
//! Only used by the probe, never by the application itself.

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

/// Kinds and flags of the entries of the resource access monitor (`api_flags.h`).
pub mod monitor {
    pub const TYPE_MASK: u32 = 0x0000_00FF;
    pub const PIPE: u32 = 0x0000_0002;
    pub const IPC: u32 = 0x0000_0003;
    pub const RPC: u32 = 0x0000_0010;
    /// Access to a closed resource.
    pub const DENY: u32 = 0x0002_0000;
    /// Entry of a trace setting (`IpcTrace`…).
    pub const TRACE: u32 = 0x4000_0000;
}

/// An entry of the resource access monitor of Sandboxie.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorEntry {
    /// Kind and flags (see [`monitor`]).
    pub kind: u32,
    pub pid: u32,
    /// Strings of the entry (object name, access, object type, or a trace message).
    pub parts: Vec<String>,
}

/// Result of reading the resource access monitor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MonitorRead {
    Entry(MonitorEntry),
    /// An entry too long for the buffer, dropped by the driver.
    Skipped,
    /// No entry left, or the monitor is not running.
    Empty,
}

/// Strings of a NUL-separated buffer, empty ones excepted.
pub fn split_strings(buffer: &[u16]) -> Vec<String> {
    buffer
        .split(|c| *c == 0)
        .filter(|part| !part.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

/// Splits the parameter strings of a message buffer (NUL separated).
pub fn message_text(buffer: &[u16]) -> String {
    split_strings(buffer).join(" ")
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
    type MonitorControlFn = unsafe extern "system" fn(*mut u32, *mut u32) -> i32;
    type QueryDriverFn = unsafe extern "system" fn(u32, *mut c_void, u32) -> i32;
    type ReloadConfFn = unsafe extern "system" fn(u32, u32) -> i32;
    type MonitorGetExFn = unsafe extern "system" fn(*mut u32, *mut u32, *mut u32, *mut u16) -> i32;

    /// Maximum number of processes returned for a box.
    const MAX_PROCESSES: usize = 512;
    /// `BOXNAME_COUNT`.
    const BOX_NAME_LENGTH: usize = 34;
    /// `STATUS_SUCCESS`.
    const SUCCESS: u32 = 0;
    /// `STATUS_BUFFER_TOO_SMALL`: the entry was longer than the buffer, and dropped.
    const BUFFER_TOO_SMALL: u32 = 0xC000_0023;
    /// Characters of the buffer of `SbieApi_MonitorGetEx` (`WCHAR [256]`).
    const MONITOR_TEXT_LENGTH: usize = 256;

    /// `SBIE_FEATURE_FLAG_WFP`: the driver filters the connections of the boxes.
    const FEATURE_FILTER: u32 = 0x0000_0001;
    /// `SBIE_CONF_FLAG_RECONFIGURE`: the driver applies its own settings too.
    const RECONFIGURE_DRIVER: u32 = 0x0000_0001;

    /// Functions of `SbieDll.dll`.
    pub struct SbieApi {
        module: HMODULE,
        get_version: GetVersionFn,
        query_process: QueryProcessFn,
        enum_process: EnumProcessFn,
        get_message: Option<GetMessageFn>,
        monitor_control: Option<MonitorControlFn>,
        monitor_get: Option<MonitorGetExFn>,
        query_driver: Option<QueryDriverFn>,
        reload_conf: Option<ReloadConfFn>,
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
            let path = gd_common::win::wide(root.join("SbieDll.dll"));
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
            let monitor_control = function(module, b"SbieApi_MonitorControl\0");
            let monitor_get = function(module, b"SbieApi_MonitorGetEx\0");
            let query_driver = function(module, b"SbieApi_QueryDrvInfo\0");
            let reload_conf = function(module, b"SbieApi_ReloadConf\0");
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
                    monitor_control:
                        monitor_control.map(|function| {
                            std::mem::transmute::<
                                unsafe extern "system" fn() -> isize,
                                MonitorControlFn,
                            >(function)
                        }),
                    monitor_get: monitor_get.map(|function| {
                        std::mem::transmute::<unsafe extern "system" fn() -> isize, MonitorGetExFn>(
                            function,
                        )
                    }),
                    query_driver: query_driver.map(|function| {
                        std::mem::transmute::<unsafe extern "system" fn() -> isize, QueryDriverFn>(
                            function,
                        )
                    }),
                    reload_conf: reload_conf.map(|function| {
                        std::mem::transmute::<unsafe extern "system" fn() -> isize, ReloadConfFn>(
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

        /// Whether the driver filters the connections of the boxes.
        pub fn is_filter_active(&self) -> bool {
            let Some(query) = self.query_driver else {
                return false;
            };
            let mut features = 0u32;
            // SAFETY: class 0 writes the feature flags of the driver in a `ULONG`.
            let status = unsafe {
                query(
                    0,
                    (&raw mut features).cast(),
                    std::mem::size_of::<u32>() as u32,
                )
            };
            status as u32 == SUCCESS && features & FEATURE_FILTER != 0
        }

        /// Makes the driver apply the changed settings of the installation (network filter).
        pub fn apply_global_settings(&self) -> Result<()> {
            let reload = self.reload_conf.ok_or(SandboxError::FilterUnavailable)?;
            // SAFETY: no pointer; every session reads the settings.
            let status = unsafe { reload(u32::MAX, RECONFIGURE_DRIVER) } as u32;
            if status == SUCCESS {
                Ok(())
            } else {
                Err(SandboxError::Api(format!(
                    "SbieApi_ReloadConf: status {status:#010x}"
                )))
            }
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

        /// Starts the resource access monitor of the session. Returns whether it was
        /// already running (another monitor reads it), or `None` when it cannot start.
        pub fn start_monitor(&self) -> Option<bool> {
            let control = self.monitor_control?;
            let mut enable = 1u32;
            let mut previous = 0u32;
            // SAFETY: both pointers reference valid `ULONG` values.
            let status = unsafe { control(&raw mut enable, &raw mut previous) };
            (status == 0).then_some(previous != 0)
        }

        /// Stops the resource access monitor of the session.
        pub fn stop_monitor(&self) {
            if let Some(control) = self.monitor_control {
                let mut disable = 0u32;
                // SAFETY: `disable` is a valid `ULONG`; the previous state is not read.
                let _ = unsafe { control(&raw mut disable, std::ptr::null_mut()) };
            }
        }

        /// Takes the next entry of the resource access monitor.
        pub fn next_monitor_entry(&self) -> MonitorRead {
            let Some(get) = self.monitor_get else {
                return MonitorRead::Empty;
            };
            let mut kind = 0u32;
            let mut pid = 0u32;
            let mut tid = 0u32;
            let mut buffer = [0u16; MONITOR_TEXT_LENGTH + 1];
            // SAFETY: the buffer holds the 256 characters written by the API, plus one.
            let status = unsafe {
                get(
                    &raw mut kind,
                    &raw mut pid,
                    &raw mut tid,
                    buffer.as_mut_ptr(),
                )
            } as u32;
            match status {
                SUCCESS if kind != 0 => MonitorRead::Entry(MonitorEntry {
                    kind,
                    pid,
                    parts: split_strings(&buffer),
                }),
                BUFFER_TOO_SMALL => MonitorRead::Skipped,
                _ => MonitorRead::Empty,
            }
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

        pub fn is_filter_active(&self) -> bool {
            false
        }

        pub fn apply_global_settings(&self) -> Result<()> {
            Err(SandboxError::Unsupported)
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

        pub fn start_monitor(&self) -> Option<bool> {
            None
        }

        pub fn stop_monitor(&self) {}

        pub fn next_monitor_entry(&self) -> MonitorRead {
            MonitorRead::Empty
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
        let entry: Vec<u16> = "\\RPC Control\\bthserv\0(ID) 00000001\0ALPC Port\0"
            .encode_utf16()
            .collect();
        assert_eq!(
            split_strings(&entry),
            [r"\RPC Control\bthserv", "(ID) 00000001", "ALPC Port"]
        );
    }
}
