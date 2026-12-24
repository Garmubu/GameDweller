//! Detection of Sandboxie and installation of the bundled Sandboxie Classic installer.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gd_common::text::to_hex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{Result, SandboxError};

/// Sandboxie edition found on the computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Edition {
    Classic,
    Plus,
}

/// State of the `SbieSvc` service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceState {
    Running,
    Starting,
    Stopped,
    Missing,
    Unknown,
}

/// Sandboxie installation found on the computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxieStatus {
    pub installed: bool,
    pub root: Option<PathBuf>,
    pub edition: Option<Edition>,
    pub version: Option<String>,
    pub service: ServiceState,
}

impl SandboxieStatus {
    pub fn not_installed() -> Self {
        SandboxieStatus {
            installed: false,
            root: None,
            edition: None,
            version: None,
            service: ServiceState::Missing,
        }
    }

    /// Whether boxes can be used right now.
    pub fn is_ready(&self) -> bool {
        self.installed && self.service == ServiceState::Running
    }

    /// Whether the bundled installer can update this installation: Sandboxie Classic, in an
    /// older version. Sandboxie-Plus has its own updates.
    pub fn is_older_than(&self, pin: &InstallerPin) -> bool {
        self.edition == Some(Edition::Classic)
            && self
                .version
                .as_deref()
                .is_some_and(|version| numbers(version) < numbers(&pin.version))
    }
}

/// Numbers of a version, compared one by one.
fn numbers(version: &str) -> Vec<u32> {
    version
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .collect()
}

/// Bundled Sandboxie Classic installer, as pinned in `sandboxie.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallerPin {
    pub edition: String,
    pub version: String,
    pub file_name: String,
    pub sha256: String,
    pub size: u64,
    pub license: String,
}

/// Installation folder from the `ImagePath` of the Sandboxie driver or service
/// (`\??\C:\Program Files\Sandboxie\SbieDrv.sys`, `"C:\…\SbieSvc.exe"`).
pub fn root_from_image_path(value: &str) -> Option<PathBuf> {
    let trimmed = value.trim();
    let path = if let Some(rest) = trimmed.strip_prefix('"') {
        rest.split('"').next()?
    } else {
        trimmed
    };
    let path = path
        .strip_prefix(r"\??\")
        .or_else(|| path.strip_prefix(r"\\?\"))
        .unwrap_or(path);
    let separator = path.rfind(['\\', '/'])?;
    let folder = &path[..separator];
    (!folder.is_empty()).then(|| PathBuf::from(folder))
}

/// `major.minor.build` from the version fields of a program (`5.74.1`).
pub fn format_version(most_significant: u32, least_significant: u32) -> String {
    let major = most_significant >> 16;
    let minor = most_significant & 0xFFFF;
    let build = least_significant >> 16;
    let revision = least_significant & 0xFFFF;
    if revision == 0 {
        format!("{major}.{minor}.{build}")
    } else {
        format!("{major}.{minor}.{build}.{revision}")
    }
}

/// SHA-256 of a file, in lowercase hexadecimal.
pub fn sha256_file(path: &Path) -> Result<String> {
    let mut file = std::fs::File::open(path).map_err(|error| SandboxError::io(path, error))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| SandboxError::io(path, error))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(to_hex(&hasher.finalize()))
}

/// Checks the bundled installer against its pinned checksum.
pub fn verify_installer(path: &Path, pin: &InstallerPin) -> Result<()> {
    if !path.is_file() {
        return Err(SandboxError::InstallerMissing);
    }
    let actual = sha256_file(path)?;
    if !actual.eq_ignore_ascii_case(&pin.sha256) {
        return Err(SandboxError::InstallerChecksum {
            expected: pin.sha256.to_lowercase(),
            actual,
        });
    }
    Ok(())
}

/// Reads the pin file shipped next to the installer.
pub fn read_pin(path: &Path) -> Result<InstallerPin> {
    let text = std::fs::read_to_string(path).map_err(|error| SandboxError::io(path, error))?;
    serde_json::from_str(&text).map_err(|error| SandboxError::Command {
        program: "sandboxie.json".to_owned(),
        message: error.to_string(),
    })
}

#[cfg(windows)]
mod imp {
    use std::time::Instant;

    use gd_common::win::{OwnedHandle, start_elevated, wide};
    use windows::Win32::Foundation::{ERROR_SUCCESS, WAIT_OBJECT_0};
    use windows::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
    };
    use windows::Win32::System::Registry::{
        HKEY_LOCAL_MACHINE, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RegGetValueW,
    };
    use windows::Win32::System::Services::{
        CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_MANAGER_CONNECT,
        SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START_PENDING, SERVICE_STATUS,
        SERVICE_STOPPED,
    };
    use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
    use windows::core::PCWSTR;

    use super::*;

    fn registry_string(subkey: &str, value: &str) -> Option<String> {
        let subkey = wide(subkey);
        let value = wide(value);
        let mut size = 0u32;
        // SAFETY: first call only asks for the size.
        let status = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(subkey.as_ptr()),
                PCWSTR(value.as_ptr()),
                RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
                None,
                None,
                Some(&raw mut size),
            )
        };
        if status != ERROR_SUCCESS || size == 0 {
            return None;
        }
        let mut buffer = vec![0u16; (size as usize).div_ceil(2) + 1];
        let mut size = (buffer.len() * 2) as u32;
        // SAFETY: the buffer size is given in bytes.
        let status = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(subkey.as_ptr()),
                PCWSTR(value.as_ptr()),
                RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
                None,
                Some(buffer.as_mut_ptr().cast()),
                Some(&raw mut size),
            )
        };
        if status != ERROR_SUCCESS {
            return None;
        }
        let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
        Some(String::from_utf16_lossy(&buffer[..end]))
    }

    fn file_version(path: &Path) -> Option<String> {
        let file = wide(path.as_os_str());
        // SAFETY: valid null-terminated path.
        let size = unsafe { GetFileVersionInfoSizeW(PCWSTR(file.as_ptr()), None) };
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        // SAFETY: the buffer has the size returned above.
        unsafe { GetFileVersionInfoW(PCWSTR(file.as_ptr()), None, size, data.as_mut_ptr().cast()) }
            .ok()?;
        let root = wide("\\");
        let mut info: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut length = 0u32;
        // SAFETY: `data` holds a version resource; the returned pointer points into it.
        let found = unsafe {
            VerQueryValueW(
                data.as_ptr().cast(),
                PCWSTR(root.as_ptr()),
                &raw mut info,
                &raw mut length,
            )
        };
        if !found.as_bool()
            || info.is_null()
            || (length as usize) < std::mem::size_of::<VS_FIXEDFILEINFO>()
        {
            return None;
        }
        // SAFETY: VerQueryValueW returned a VS_FIXEDFILEINFO inside `data`.
        let fixed = unsafe { std::ptr::read_unaligned(info.cast::<VS_FIXEDFILEINFO>()) };
        Some(format_version(fixed.dwFileVersionMS, fixed.dwFileVersionLS))
    }

    fn service_state(name: &str) -> ServiceState {
        let service_name = wide(name);
        // SAFETY: local service manager, read-only access; handles are closed below.
        unsafe {
            let Ok(manager) = OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT)
            else {
                return ServiceState::Unknown;
            };
            let state =
                match OpenServiceW(manager, PCWSTR(service_name.as_ptr()), SERVICE_QUERY_STATUS) {
                    Ok(service) => {
                        let mut status = SERVICE_STATUS::default();
                        let state = match QueryServiceStatus(service, &mut status) {
                            Ok(()) if status.dwCurrentState == SERVICE_RUNNING => {
                                ServiceState::Running
                            }
                            Ok(()) if status.dwCurrentState == SERVICE_START_PENDING => {
                                ServiceState::Starting
                            }
                            Ok(()) if status.dwCurrentState == SERVICE_STOPPED => {
                                ServiceState::Stopped
                            }
                            Ok(()) => ServiceState::Unknown,
                            Err(_) => ServiceState::Unknown,
                        };
                        let _ = CloseServiceHandle(service);
                        state
                    }
                    Err(_) => ServiceState::Missing,
                };
            let _ = CloseServiceHandle(manager);
            state
        }
    }

    pub fn detect() -> SandboxieStatus {
        let root = [
            r"SYSTEM\CurrentControlSet\Services\SbieDrv",
            r"SYSTEM\CurrentControlSet\Services\SbieSvc",
        ]
        .iter()
        .filter_map(|key| registry_string(key, "ImagePath"))
        .find_map(|value| root_from_image_path(&value))
        .filter(|root| root.join("Start.exe").is_file() && root.join("SbieIni.exe").is_file());
        let Some(root) = root else {
            return SandboxieStatus::not_installed();
        };
        let edition = if root.join("SandMan.exe").is_file() {
            Edition::Plus
        } else {
            Edition::Classic
        };
        SandboxieStatus {
            installed: true,
            version: file_version(&root.join("SbieSvc.exe"))
                .or_else(|| file_version(&root.join("Start.exe"))),
            root: Some(root),
            edition: Some(edition),
            service: service_state("SbieSvc"),
        }
    }

    pub fn run_installer(path: &Path, timeout: Duration) -> Result<()> {
        let process = start_elevated(path, "/S", None, false)
            .map(OwnedHandle)
            .map_err(|error| SandboxError::InstallFailed(error.to_string()))?;
        let started = Instant::now();
        loop {
            // SAFETY: valid process handle.
            if unsafe { WaitForSingleObject(process.0, 500) } == WAIT_OBJECT_0 {
                let mut code = 0u32;
                // SAFETY: valid process handle and output pointer.
                let _ = unsafe { GetExitCodeProcess(process.0, &mut code) };
                break if code == 0 {
                    Ok(())
                } else {
                    Err(SandboxError::InstallFailed(format!(
                        "the installer exited with code {code}"
                    )))
                };
            }
            if started.elapsed() > timeout {
                break Err(SandboxError::Timeout);
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub fn detect() -> SandboxieStatus {
        SandboxieStatus::not_installed()
    }

    pub fn run_installer(_path: &Path, _timeout: Duration) -> Result<()> {
        Err(SandboxError::Unsupported)
    }
}

pub use imp::{detect, run_installer};

/// Runs the bundled installer (with the UAC prompt) after checking it, then waits until
/// the Sandboxie service runs. An older Sandboxie Classic is updated in place.
pub fn install(installer: &Path, pin: &InstallerPin, timeout: Duration) -> Result<SandboxieStatus> {
    verify_installer(installer, pin)?;
    run_installer(installer, timeout)?;
    for _ in 0..60 {
        let status = detect();
        if status.is_ready() && !status.is_older_than(pin) {
            return Ok(status);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    let status = detect();
    if status.is_older_than(pin) {
        Err(SandboxError::InstallFailed(
            "the previous version is still in use: restart Windows, then try again".to_owned(),
        ))
    } else if status.installed {
        Ok(status)
    } else {
        Err(SandboxError::InstallFailed(
            "Sandboxie was not found after the installation".to_owned(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_from_service_paths() {
        assert_eq!(
            root_from_image_path(r"\??\C:\Program Files\Sandboxie\SbieDrv.sys"),
            Some(PathBuf::from(r"C:\Program Files\Sandboxie"))
        );
        assert_eq!(
            root_from_image_path(r#""C:\Program Files\Sandboxie-Plus\SbieSvc.exe""#),
            Some(PathBuf::from(r"C:\Program Files\Sandboxie-Plus"))
        );
        assert_eq!(
            root_from_image_path(r"C:\Sandboxie\SbieSvc.exe"),
            Some(PathBuf::from(r"C:\Sandboxie"))
        );
        assert_eq!(root_from_image_path("SbieSvc.exe"), None);
        assert_eq!(root_from_image_path(""), None);
    }

    #[test]
    fn versions() {
        assert_eq!(format_version((5 << 16) | 74, 1 << 16), "5.74.1");
        assert_eq!(format_version((1 << 16) | 15, (2 << 16) | 3), "1.15.2.3");
    }

    #[test]
    fn only_an_older_classic_edition_is_updated() {
        let pin: InstallerPin =
            serde_json::from_str(include_str!("../../../scripts/sandboxie.json")).unwrap();
        let older = |edition, version: &str| {
            let status = SandboxieStatus {
                installed: true,
                edition: Some(edition),
                version: Some(version.to_owned()),
                ..SandboxieStatus::not_installed()
            };
            status.is_older_than(&pin)
        };
        assert!(older(Edition::Classic, "5.74.1"));
        assert!(older(Edition::Classic, "5.9.12"));
        assert!(!older(Edition::Classic, &pin.version));
        assert!(!older(Edition::Classic, "6.0.0"));
        assert!(!older(Edition::Plus, "1.15.0"));
        assert!(!SandboxieStatus::not_installed().is_older_than(&pin));
    }

    #[test]
    fn installer_checksum() {
        let dir = std::env::temp_dir().join(format!("gd-sbie-pin-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let installer = dir.join("installer.exe");
        std::fs::write(&installer, b"abc").unwrap();
        let mut pin = InstallerPin {
            edition: "Classic".into(),
            version: "5.74.1".into(),
            file_name: "installer.exe".into(),
            sha256: "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD".into(),
            size: 3,
            license: "GPL-3.0".into(),
        };
        verify_installer(&installer, &pin).unwrap();
        pin.sha256 = "00".repeat(32);
        assert!(matches!(
            verify_installer(&installer, &pin),
            Err(SandboxError::InstallerChecksum { .. })
        ));
        assert!(matches!(
            verify_installer(&dir.join("missing.exe"), &pin),
            Err(SandboxError::InstallerMissing)
        ));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn pin_file_format() {
        let pin: InstallerPin =
            serde_json::from_str(include_str!("../../../scripts/sandboxie.json")).unwrap();
        assert_eq!(pin.edition, "Classic");
        assert_eq!(pin.sha256.len(), 64);
        assert!(pin.file_name.ends_with(".exe"));
    }
}
