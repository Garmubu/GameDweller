//! Windows helpers: wide strings, programs started without a window or with administrator
//! rights, processes and their windows.

use std::ffi::OsStr;
use std::fmt;
use std::process::Command;

/// A command whose program opens no console window of its own.
pub fn quiet_command(program: impl AsRef<OsStr>) -> Command {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        /// `CREATE_NO_WINDOW`.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Why a program could not be started with administrator rights.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ElevationError {
    /// The user refused the administrator rights request (UAC prompt).
    Refused,
    /// Any other failure, with its message.
    Failed(String),
}

impl fmt::Display for ElevationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ElevationError::Refused => f.write_str("the administrator rights request was refused"),
            ElevationError::Failed(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for ElevationError {}

#[cfg(windows)]
mod imp {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::time::Duration;

    use windows::Win32::Foundation::{
        CloseHandle, ERROR_CANCELLED, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM,
    };
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
    };
    use windows::Win32::UI::Shell::{
        SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
        ShellExecuteExW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumChildWindows, EnumWindows, GetClassNameW, GetWindowThreadProcessId, IsHungAppWindow,
        IsWindowVisible, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_GETTEXT,
    };
    use windows::core::{BOOL, HRESULT, PCWSTR, PWSTR};

    use super::{ElevationError, ShownMessage, Window};

    /// `SW_SHOWNORMAL`.
    const SHOW_NORMAL: i32 = 1;

    /// Null-terminated UTF-16 copy of a string, for the Windows API.
    pub fn wide(value: impl AsRef<OsStr>) -> Vec<u16> {
        value
            .as_ref()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    /// Starts `program` with administrator rights through the UAC prompt, with `parameters`,
    /// in `directory` when given, its window shown or hidden. Blocks until the prompt is
    /// answered. The returned process handle belongs to the caller, who closes it.
    pub fn start_elevated(
        program: &Path,
        parameters: &str,
        directory: Option<&Path>,
        visible: bool,
    ) -> Result<HANDLE, ElevationError> {
        let verb = wide("runas");
        let file = wide(program);
        let parameters = wide(parameters);
        let directory = directory.map(wide);
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: PCWSTR(verb.as_ptr()),
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: PCWSTR(parameters.as_ptr()),
            lpDirectory: directory
                .as_ref()
                .map_or(PCWSTR::null(), |directory| PCWSTR(directory.as_ptr())),
            nShow: if visible { SHOW_NORMAL } else { 0 },
            ..Default::default()
        };
        // SAFETY: every string outlives the call and `info` is fully initialised.
        if let Err(error) = unsafe { ShellExecuteExW(&mut info) } {
            return Err(if error.code() == HRESULT::from_win32(ERROR_CANCELLED.0) {
                ElevationError::Refused
            } else {
                ElevationError::Failed(error.message())
            });
        }
        if info.hProcess.is_invalid() {
            return Err(ElevationError::Failed(
                "no process was created by the elevated start".to_owned(),
            ));
        }
        Ok(info.hProcess)
    }

    /// Runs `program` with administrator rights through the UAC prompt and waits for its end.
    /// Returns its exit code, `None` when it still runs after `timeout`.
    pub fn run_elevated(
        program: &Path,
        parameters: &str,
        timeout: Duration,
    ) -> Result<Option<u32>, ElevationError> {
        let process = start_elevated(program, parameters, None, false).map(OwnedHandle)?;
        let milliseconds = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
        // SAFETY: valid process handle.
        if unsafe { WaitForSingleObject(process.0, milliseconds) } != WAIT_OBJECT_0 {
            return Ok(None);
        }
        let mut code = 0u32;
        // SAFETY: valid process handle and output pointer.
        unsafe { GetExitCodeProcess(process.0, &raw mut code) }
            .map_err(|error| ElevationError::Failed(error.message()))?;
        Ok(Some(code))
    }

    /// A handle of the Windows API, closed when dropped.
    pub struct OwnedHandle(pub HANDLE);

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: the handle is owned by this wrapper and closed once.
                let _ = unsafe { CloseHandle(self.0) };
            }
        }
    }

    /// Full path of the program of a process, when it can be read.
    pub fn process_image(pid: u32) -> Option<String> {
        // SAFETY: read-only query access; the handle is closed by `OwnedHandle`.
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
            .ok()
            .map(OwnedHandle)?;
        let mut buffer = vec![0u16; 1024];
        let mut size = buffer.len() as u32;
        // SAFETY: the size is given in characters.
        unsafe {
            QueryFullProcessImageNameW(
                process.0,
                PROCESS_NAME_WIN32,
                PWSTR(buffer.as_mut_ptr()),
                &raw mut size,
            )
        }
        .ok()?;
        Some(String::from_utf16_lossy(&buffer[..size as usize]))
    }

    /// Process ids of the running processes with their program file name.
    pub fn processes() -> Vec<(u32, String)> {
        // SAFETY: snapshot of the processes; the handle is closed by `OwnedHandle`.
        let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
            return Vec::new();
        };
        let snapshot = OwnedHandle(snapshot);
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut list = Vec::new();
        // SAFETY: valid snapshot handle and correctly sized entry.
        let mut found = unsafe { Process32FirstW(snapshot.0, &raw mut entry) }.is_ok();
        while found {
            let length = entry
                .szExeFile
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(entry.szExeFile.len());
            list.push((
                entry.th32ProcessID,
                String::from_utf16_lossy(&entry.szExeFile[..length]),
            ));
            // SAFETY: same snapshot and entry.
            found = unsafe { Process32NextW(snapshot.0, &raw mut entry) }.is_ok();
        }
        list
    }

    unsafe extern "system" fn collect_window(hwnd: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` is the address of the list passed to EnumWindows below, which
        // outlives the enumeration.
        let windows = unsafe { &mut *(data.0 as *mut Vec<Window>) };
        // SAFETY: valid window handle given by EnumWindows.
        if unsafe { IsWindowVisible(hwnd) }.as_bool() {
            let mut pid = 0u32;
            // SAFETY: valid window handle and output pointer.
            unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) };
            // SAFETY: valid window handle.
            let hung = unsafe { IsHungAppWindow(hwnd) }.as_bool();
            windows.push(Window {
                handle: hwnd.0 as isize,
                pid,
                hung,
            });
        }
        BOOL(1)
    }

    /// Visible top-level windows of the desktop.
    pub fn visible_windows() -> Vec<Window> {
        let mut windows: Vec<Window> = Vec::new();
        // SAFETY: the callback only uses the list for the duration of the call.
        let _ = unsafe { EnumWindows(Some(collect_window), LPARAM(&raw mut windows as isize)) };
        windows
    }

    fn class_name(hwnd: HWND) -> String {
        let mut buffer = [0u16; 64];
        // SAFETY: valid buffer; a closed window gives an empty name.
        let length = unsafe { GetClassNameW(hwnd, &mut buffer) };
        String::from_utf16_lossy(&buffer[..usize::try_from(length).unwrap_or(0)])
    }

    /// Text of a window of any program, given up after a short wait when it does not answer.
    fn window_text(hwnd: HWND) -> String {
        const TIMEOUT_MS: u32 = 300;
        let mut buffer = [0u16; 1024];
        let mut length = 0usize;
        // SAFETY: Windows copies the text of the other program into the buffer, whose size is
        // given in characters.
        unsafe {
            SendMessageTimeoutW(
                hwnd,
                WM_GETTEXT,
                WPARAM(buffer.len()),
                LPARAM(buffer.as_mut_ptr() as isize),
                SMTO_ABORTIFHUNG,
                TIMEOUT_MS,
                Some(&raw mut length),
            )
        };
        String::from_utf16_lossy(&buffer[..length.min(buffer.len())])
            .trim()
            .to_owned()
    }

    unsafe extern "system" fn collect_child(hwnd: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` is the address of the list passed to EnumChildWindows below, which
        // outlives the enumeration.
        let children = unsafe { &mut *(data.0 as *mut Vec<HWND>) };
        children.push(hwnd);
        BOOL(1)
    }

    /// The text of a message box (`MessageBox`): a dialog that only holds texts and buttons.
    /// `None` for any other window.
    pub fn message_of(window: &Window) -> Option<ShownMessage> {
        const DIALOG_CLASS: &str = "#32770";
        const MAX_BUTTONS: usize = 4;
        let hwnd = HWND(window.handle as *mut core::ffi::c_void);
        if class_name(hwnd) != DIALOG_CLASS {
            return None;
        }
        let mut children: Vec<HWND> = Vec::new();
        // SAFETY: the callback only uses the list for the duration of the call.
        let _ = unsafe {
            EnumChildWindows(
                Some(hwnd),
                Some(collect_child),
                LPARAM(&raw mut children as isize),
            )
        };
        let (buttons, others): (Vec<_>, Vec<_>) = children
            .into_iter()
            .partition(|child| class_name(*child) == "Button");
        if !(1..=MAX_BUTTONS).contains(&buttons.len())
            || others.iter().any(|child| class_name(*child) != "Static")
        {
            return None;
        }
        let texts: Vec<String> = others
            .into_iter()
            .map(window_text)
            .filter(|text| !text.is_empty())
            .collect();
        Some(ShownMessage {
            title: window_text(hwnd),
            text: texts.join("\n"),
        })
    }

    /// Difference between the local time and UTC, in milliseconds (positive east of
    /// Greenwich).
    pub fn local_offset_ms() -> i64 {
        // SAFETY: both calls only fill the returned structures.
        let (local, utc) = unsafe { (GetLocalTime(), GetSystemTime()) };
        crate::time::system_time_ms(&local) - crate::time::system_time_ms(&utc)
    }

    /// Stops a process. Returns whether it was stopped.
    pub fn terminate_process(pid: u32) -> bool {
        // SAFETY: the handle is closed by `OwnedHandle`.
        let Ok(process) = (unsafe { OpenProcess(PROCESS_TERMINATE, false, pid) }) else {
            return false;
        };
        let process = OwnedHandle(process);
        // SAFETY: valid process handle with the terminate right.
        unsafe { TerminateProcess(process.0, 1) }.is_ok()
    }
}

/// Text of a message box shown by a program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownMessage {
    pub title: String,
    pub text: String,
}

/// A visible top-level window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    /// Handle given by Windows.
    pub handle: isize,
    /// Process that owns the window.
    pub pid: u32,
    /// Windows considers the window hung: it has not processed messages for 5 seconds.
    pub hung: bool,
}

#[cfg(windows)]
pub use imp::{
    OwnedHandle, local_offset_ms, message_of, process_image, processes, run_elevated,
    start_elevated, terminate_process, visible_windows, wide,
};

/// Stubs for the other systems, where no process or window is ever found, no program is
/// started and the local time is UTC.
#[cfg(not(windows))]
mod stub {
    use std::path::Path;
    use std::time::Duration;

    use super::{ElevationError, Window};

    pub fn run_elevated(
        _program: &Path,
        _parameters: &str,
        _timeout: Duration,
    ) -> Result<Option<u32>, ElevationError> {
        Err(ElevationError::Failed(
            "only available on Windows".to_owned(),
        ))
    }

    pub fn process_image(_pid: u32) -> Option<String> {
        None
    }

    pub fn processes() -> Vec<(u32, String)> {
        Vec::new()
    }

    pub fn terminate_process(_pid: u32) -> bool {
        false
    }

    pub fn visible_windows() -> Vec<Window> {
        Vec::new()
    }

    pub fn local_offset_ms() -> i64 {
        0
    }
}

#[cfg(not(windows))]
pub use stub::{
    local_offset_ms, process_image, processes, run_elevated, terminate_process, visible_windows,
};

/// Whether `path` is inside `folder`, as seen from the host or from inside a Sandboxie box
/// (`…\drive\D\Games\X` for `D:\Games\X`). Case and `\\?\` prefixes are ignored.
pub fn path_in_folder(path: &str, folder: &str) -> bool {
    fn normal(text: &str) -> String {
        let lower = text.replace('/', "\\").to_lowercase();
        let lower = lower.strip_prefix(r"\\?\").unwrap_or(&lower);
        lower.trim_end_matches('\\').to_owned()
    }
    let path = normal(path);
    let folder = normal(folder);
    if folder.is_empty() {
        return false;
    }
    let inside = |candidate: &str| {
        path == candidate
            || path
                .strip_prefix(candidate)
                .is_some_and(|rest| rest.starts_with('\\'))
    };
    if inside(&folder) {
        return true;
    }
    // In the box folder: `<box>\drive\d\games\x`.
    if let Some((drive, rest)) = folder.split_once(":\\") {
        let boxed = format!(r"\drive\{drive}\{rest}");
        if let Some(index) = path.find(&boxed) {
            let after = &path[index + boxed.len()..];
            return after.is_empty() || after.starts_with('\\');
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_read_as_sentences() {
        assert_eq!(
            ElevationError::Refused.to_string(),
            "the administrator rights request was refused"
        );
        assert_eq!(ElevationError::Failed("boom".into()).to_string(), "boom");
    }

    #[test]
    fn paths_in_folders() {
        assert!(path_in_folder(
            r"D:\Games\Undertale\UNDERTALE.exe",
            r"D:\Games\Undertale"
        ));
        assert!(path_in_folder(
            r"\\?\D:\Games\Undertale\a.exe",
            r"d:\games\undertale\"
        ));
        assert!(path_in_folder(
            r"C:\Sandbox\User\GD_Test_3\drive\D\Games\Undertale\UNDERTALE.exe",
            r"D:\Games\Undertale"
        ));
        assert!(!path_in_folder(
            r"D:\Games\Undertale2\a.exe",
            r"D:\Games\Undertale"
        ));
        assert!(!path_in_folder(
            r"C:\Windows\System32\cmd.exe",
            r"D:\Games\Undertale"
        ));
        assert!(!path_in_folder("UNDERTALE.exe", r"D:\Games\Undertale"));
        assert!(!path_in_folder(r"D:\a.exe", ""));
    }

    #[cfg(windows)]
    #[test]
    fn wide_strings_end_with_a_null() {
        assert_eq!(wide("ab"), [97, 98, 0]);
    }
}
