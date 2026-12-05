//! Windows specific operations: running programs (with elevation when required),
//! mounting disc images and reading the free disk space.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::error::{InstallError, Result};
use crate::progress::{Observer, Phase, Progress};

/// How a program is started.
#[derive(Debug, Clone)]
pub struct RunOptions {
    /// Ask for administrator rights (UAC) when the program requires them.
    pub allow_elevation: bool,
    /// Ignore the elevation request of the program manifest (used in the sandbox, where
    /// administrator rights are simulated).
    pub run_as_invoker: bool,
    /// Maximum duration; `None` waits until the program exits.
    pub timeout: Option<Duration>,
}

/// Result of a program run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunResult {
    pub exit_code: i64,
    pub elevated: bool,
}

/// Interval between two checks of a running program.
#[cfg(windows)]
const POLL_INTERVAL: Duration = Duration::from_millis(250);

#[cfg(windows)]
mod imp {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    use std::time::Instant;

    use windows::Win32::Foundation::{
        CloseHandle, ERROR_CANCELLED, ERROR_SUCCESS, HANDLE, WAIT_OBJECT_0,
    };
    use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, QueryDosDeviceW};
    use windows::Win32::Storage::Vhd::{
        ATTACH_VIRTUAL_DISK_FLAG_READ_ONLY, AttachVirtualDisk, DETACH_VIRTUAL_DISK_FLAG_NONE,
        DetachVirtualDisk, GetVirtualDiskPhysicalPath, OPEN_VIRTUAL_DISK_FLAG_NONE,
        OpenVirtualDisk, VIRTUAL_DISK_ACCESS_READ, VIRTUAL_STORAGE_TYPE,
        VIRTUAL_STORAGE_TYPE_DEVICE_ISO, VIRTUAL_STORAGE_TYPE_VENDOR_MICROSOFT,
    };
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, TerminateProcess, WaitForSingleObject,
    };
    use windows::Win32::UI::Shell::{
        SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
        ShellExecuteExW,
    };
    use windows::core::{HRESULT, PCWSTR, PWSTR};

    use super::*;

    /// `ERROR_ELEVATION_REQUIRED`.
    const ELEVATION_REQUIRED: i32 = 740;
    /// `SW_SHOWNORMAL`.
    const SHOW_NORMAL: i32 = 1;

    fn wide(value: &OsStr) -> Vec<u16> {
        value.encode_wide().chain(std::iter::once(0)).collect()
    }

    /// Process handle closed on drop.
    struct OwnedHandle(HANDLE);

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: the handle is owned by this wrapper and closed once.
                let _ = unsafe { CloseHandle(self.0) };
            }
        }
    }

    pub fn run(
        program: &Path,
        arguments: &str,
        working_dir: &Path,
        options: &RunOptions,
        observer: &dyn Observer,
        phase: Phase,
    ) -> Result<RunResult> {
        let mut command = Command::new(program);
        if !arguments.is_empty() {
            command.raw_arg(arguments);
        }
        command.current_dir(working_dir);
        if options.run_as_invoker {
            command.env("__COMPAT_LAYER", "RunAsInvoker");
        }
        let started = Instant::now();
        match command.spawn() {
            Ok(mut child) => loop {
                if let Some(status) = child
                    .try_wait()
                    .map_err(|error| InstallError::Launch(error.to_string()))?
                {
                    return Ok(RunResult {
                        exit_code: status.code().map_or(-1, i64::from),
                        elevated: false,
                    });
                }
                if observer.cancelled() {
                    let _ = child.kill();
                    return Err(InstallError::Cancelled);
                }
                if options
                    .timeout
                    .is_some_and(|limit| started.elapsed() > limit)
                {
                    let _ = child.kill();
                    return Err(InstallError::Timeout);
                }
                std::thread::sleep(POLL_INTERVAL);
            },
            Err(error) if error.raw_os_error() == Some(ELEVATION_REQUIRED) => {
                if !options.allow_elevation {
                    return Err(InstallError::ElevationRequired);
                }
                observer.progress(Progress::new(Phase::WaitingElevation));
                let handle = run_elevated(program, arguments, working_dir)?;
                observer.progress(Progress::new(phase));
                let exit_code = wait(&handle, options.timeout, started, observer)?;
                Ok(RunResult {
                    exit_code,
                    elevated: true,
                })
            }
            Err(error) => Err(InstallError::Launch(error.to_string())),
        }
    }

    fn run_elevated(program: &Path, arguments: &str, working_dir: &Path) -> Result<OwnedHandle> {
        let verb = wide(OsStr::new("runas"));
        let file = wide(program.as_os_str());
        let parameters = wide(OsStr::new(arguments));
        let directory = wide(working_dir.as_os_str());
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: PCWSTR(verb.as_ptr()),
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: PCWSTR(parameters.as_ptr()),
            lpDirectory: PCWSTR(directory.as_ptr()),
            nShow: SHOW_NORMAL,
            ..Default::default()
        };
        // SAFETY: every string outlives the call and `info` is fully initialised.
        if let Err(error) = unsafe { ShellExecuteExW(&mut info) } {
            if error.code() == HRESULT::from_win32(ERROR_CANCELLED.0) {
                return Err(InstallError::ElevationRefused);
            }
            return Err(InstallError::Launch(error.message()));
        }
        if info.hProcess.is_invalid() {
            return Err(InstallError::Launch(
                "no process was created by the elevated launch".to_owned(),
            ));
        }
        Ok(OwnedHandle(info.hProcess))
    }

    fn wait(
        handle: &OwnedHandle,
        timeout: Option<Duration>,
        started: Instant,
        observer: &dyn Observer,
    ) -> Result<i64> {
        loop {
            // SAFETY: the handle is a valid process handle owned by `handle`.
            let event = unsafe { WaitForSingleObject(handle.0, POLL_INTERVAL.as_millis() as u32) };
            if event == WAIT_OBJECT_0 {
                let mut code = 0u32;
                // SAFETY: valid handle and output pointer.
                unsafe { GetExitCodeProcess(handle.0, &mut code) }
                    .map_err(|error| InstallError::Launch(error.message()))?;
                return Ok(i64::from(code as i32));
            }
            let expired = timeout.is_some_and(|limit| started.elapsed() > limit);
            if observer.cancelled() || expired {
                // SAFETY: valid handle; failure (missing rights) is ignored.
                let _ = unsafe { TerminateProcess(handle.0, 1) };
                return Err(if expired {
                    InstallError::Timeout
                } else {
                    InstallError::Cancelled
                });
            }
        }
    }

    pub fn free_space(path: &Path) -> Option<u64> {
        let existing = path.ancestors().find(|candidate| candidate.exists())?;
        let directory = wide(existing.as_os_str());
        let mut available = 0u64;
        // SAFETY: valid null-terminated path and output pointer.
        unsafe {
            GetDiskFreeSpaceExW(
                PCWSTR(directory.as_ptr()),
                Some(&raw mut available),
                None,
                None,
            )
        }
        .ok()?;
        Some(available)
    }

    /// A disc image attached read-only; detached on drop.
    pub struct MountedImage {
        handle: HANDLE,
        attached: bool,
        root: PathBuf,
    }

    impl MountedImage {
        pub fn root(&self) -> &Path {
            &self.root
        }
    }

    impl Drop for MountedImage {
        fn drop(&mut self) {
            // SAFETY: the handle comes from OpenVirtualDisk and is released once.
            unsafe {
                if self.attached {
                    let _ = DetachVirtualDisk(self.handle, DETACH_VIRTUAL_DISK_FLAG_NONE, 0);
                }
                let _ = CloseHandle(self.handle);
            }
        }
    }

    fn device_number(physical_path: &str) -> Option<String> {
        let upper = physical_path.to_uppercase();
        let index = upper.find("CDROM")?;
        let digits: String = upper[index + 5..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        (!digits.is_empty()).then_some(digits)
    }

    fn drive_of_device(number: &str) -> Option<PathBuf> {
        let expected = format!("\\DEVICE\\CDROM{number}");
        for letter in 'A'..='Z' {
            let name = wide(OsStr::new(&format!("{letter}:")));
            let mut target = vec![0u16; 512];
            // SAFETY: valid null-terminated name and output buffer.
            let length = unsafe { QueryDosDeviceW(PCWSTR(name.as_ptr()), Some(&mut target)) };
            if length == 0 {
                continue;
            }
            let end = target.iter().position(|c| *c == 0).unwrap_or(target.len());
            let device = String::from_utf16_lossy(&target[..end]).to_uppercase();
            if device == expected {
                return Some(PathBuf::from(format!("{letter}:\\")));
            }
        }
        None
    }

    pub fn mount_iso(path: &Path) -> Result<MountedImage> {
        let storage = VIRTUAL_STORAGE_TYPE {
            DeviceId: VIRTUAL_STORAGE_TYPE_DEVICE_ISO,
            VendorId: VIRTUAL_STORAGE_TYPE_VENDOR_MICROSOFT,
        };
        let file = wide(path.as_os_str());
        let mut handle = HANDLE::default();
        // SAFETY: valid storage type, path and output handle.
        let status = unsafe {
            OpenVirtualDisk(
                &storage,
                PCWSTR(file.as_ptr()),
                VIRTUAL_DISK_ACCESS_READ,
                OPEN_VIRTUAL_DISK_FLAG_NONE,
                None,
                &mut handle,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(InstallError::Mount(format!(
                "OpenVirtualDisk failed ({})",
                status.0
            )));
        }
        let mut image = MountedImage {
            handle,
            attached: false,
            root: PathBuf::new(),
        };
        // SAFETY: the handle was just opened.
        let status = unsafe {
            AttachVirtualDisk(
                image.handle,
                None,
                ATTACH_VIRTUAL_DISK_FLAG_READ_ONLY,
                0,
                None,
                None,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(InstallError::Mount(format!(
                "AttachVirtualDisk failed ({})",
                status.0
            )));
        }
        image.attached = true;

        let mut buffer = vec![0u16; 512];
        let mut size = (buffer.len() * 2) as u32;
        // SAFETY: the buffer size is given in bytes.
        let status = unsafe {
            GetVirtualDiskPhysicalPath(image.handle, &mut size, PWSTR(buffer.as_mut_ptr()))
        };
        if status != ERROR_SUCCESS {
            return Err(InstallError::Mount(format!(
                "GetVirtualDiskPhysicalPath failed ({})",
                status.0
            )));
        }
        let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
        let physical = String::from_utf16_lossy(&buffer[..end]);
        let number = device_number(&physical)
            .ok_or_else(|| InstallError::Mount(format!("unexpected device {physical}")))?;
        // The drive letter is assigned asynchronously.
        for _ in 0..60 {
            if let Some(root) = drive_of_device(&number) {
                image.root = root;
                return Ok(image);
            }
            std::thread::sleep(POLL_INTERVAL);
        }
        Err(InstallError::Mount(
            "no drive letter was assigned to the image".to_owned(),
        ))
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub fn run(
        _program: &Path,
        _arguments: &str,
        _working_dir: &Path,
        _options: &RunOptions,
        _observer: &dyn Observer,
        _phase: Phase,
    ) -> Result<RunResult> {
        Err(InstallError::Unsupported)
    }

    pub fn free_space(_path: &Path) -> Option<u64> {
        None
    }

    pub struct MountedImage {
        root: PathBuf,
    }

    impl MountedImage {
        pub fn root(&self) -> &Path {
            &self.root
        }
    }

    pub fn mount_iso(_path: &Path) -> Result<MountedImage> {
        Err(InstallError::Unsupported)
    }
}

pub use imp::{MountedImage, free_space, mount_iso};

/// Starts a program and waits for it. When Windows reports that the program requires
/// administrator rights, it is started again through the UAC prompt (if allowed).
pub fn run(
    program: &Path,
    arguments: &str,
    working_dir: &Path,
    options: &RunOptions,
    observer: &dyn Observer,
    phase: Phase,
) -> Result<RunResult> {
    observer.progress(Progress::new(phase));
    imp::run(program, arguments, working_dir, options, observer, phase)
}
