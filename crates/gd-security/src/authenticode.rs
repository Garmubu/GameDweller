//! Authenticode signature verification (`WinVerifyTrust`).
//!
//! Revocation is not checked online: the verification never contacts a server.

use std::path::Path;

use serde::Serialize;

/// Result of a signature verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SignatureStatus {
    /// Valid signature from a trusted publisher.
    Valid,
    Unsigned,
    /// The file was modified after being signed.
    Tampered,
    /// The certificate was revoked or explicitly distrusted.
    Revoked,
    /// Signed with a certificate that does not chain to a trusted root (often self-signed).
    Untrusted,
    Expired,
    /// The verification failed for another reason.
    Error,
    /// Not checked (non-Windows build).
    NotChecked,
}

impl SignatureStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            SignatureStatus::Valid => "valid",
            SignatureStatus::Unsigned => "unsigned",
            SignatureStatus::Tampered => "tampered",
            SignatureStatus::Revoked => "revoked",
            SignatureStatus::Untrusted => "untrusted",
            SignatureStatus::Expired => "expired",
            SignatureStatus::Error => "error",
            SignatureStatus::NotChecked => "not_checked",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignatureInfo {
    pub status: SignatureStatus,
    /// Name of the signer, for valid signatures.
    pub signer: Option<String>,
    /// `WinVerifyTrust` result code.
    pub code: Option<u32>,
}

/// Maps a `WinVerifyTrust` result to a status.
pub fn status_from_code(code: u32) -> SignatureStatus {
    match code {
        0 => SignatureStatus::Valid,
        // TRUST_E_NOSIGNATURE, TRUST_E_SUBJECT_FORM_UNKNOWN, TRUST_E_PROVIDER_UNKNOWN
        0x800B_0100 | 0x800B_0003 | 0x800B_0001 => SignatureStatus::Unsigned,
        // TRUST_E_BAD_DIGEST
        0x8009_6010 => SignatureStatus::Tampered,
        // CERT_E_REVOKED, TRUST_E_EXPLICIT_DISTRUST
        0x800B_010C | 0x800B_0111 => SignatureStatus::Revoked,
        // CERT_E_UNTRUSTEDROOT, CERT_E_CHAINING, TRUST_E_SUBJECT_NOT_TRUSTED, CERT_E_UNTRUSTEDTESTROOT
        0x800B_0109 | 0x800B_010A | 0x800B_0004 | 0x800B_010D => SignatureStatus::Untrusted,
        // CERT_E_EXPIRED
        0x800B_0101 => SignatureStatus::Expired,
        _ => SignatureStatus::Error,
    }
}

#[cfg(windows)]
pub fn verify(path: &Path) -> SignatureInfo {
    windows_impl::verify(path)
}

#[cfg(not(windows))]
pub fn verify(_path: &Path) -> SignatureInfo {
    SignatureInfo {
        status: SignatureStatus::NotChecked,
        signer: None,
        code: None,
    }
}

#[cfg(windows)]
mod windows_impl {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use windows::Win32::Foundation::{HANDLE, HWND};
    use windows::Win32::Security::Cryptography::{
        CERT_NAME_SIMPLE_DISPLAY_TYPE, CertGetNameStringW,
    };
    use windows::Win32::Security::WinTrust::{
        WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO,
        WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_FILE, WTD_REVOCATION_CHECK_NONE, WTD_REVOKE_NONE,
        WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE, WTHelperGetProvCertFromChain,
        WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData, WinVerifyTrust,
    };
    use windows::core::PCWSTR;

    use super::{SignatureInfo, status_from_code};

    pub fn verify(path: &Path) -> SignatureInfo {
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut file_info = WINTRUST_FILE_INFO {
            cbStruct: u32::try_from(std::mem::size_of::<WINTRUST_FILE_INFO>()).unwrap_or(0),
            pcwszFilePath: PCWSTR(wide.as_ptr()),
            hFile: HANDLE::default(),
            pgKnownSubject: std::ptr::null_mut(),
        };
        let mut data = WINTRUST_DATA {
            cbStruct: u32::try_from(std::mem::size_of::<WINTRUST_DATA>()).unwrap_or(0),
            dwUIChoice: WTD_UI_NONE,
            fdwRevocationChecks: WTD_REVOKE_NONE,
            dwUnionChoice: WTD_CHOICE_FILE,
            Anonymous: WINTRUST_DATA_0 {
                pFile: &mut file_info,
            },
            dwStateAction: WTD_STATEACTION_VERIFY,
            dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_REVOCATION_CHECK_NONE,
            ..WINTRUST_DATA::default()
        };
        let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        // SAFETY: `data` and `file_info` are fully initialised and outlive both calls; the
        // state handle is released by the WTD_STATEACTION_CLOSE call.
        let result = unsafe {
            WinVerifyTrust(
                HWND::default(),
                &mut action,
                (&mut data as *mut WINTRUST_DATA).cast::<c_void>(),
            )
        };
        let code = result as u32;
        let signer = if code == 0 {
            signer_name(data.hWVTStateData)
        } else {
            None
        };
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        // SAFETY: same structure, closing the verification state.
        unsafe {
            WinVerifyTrust(
                HWND::default(),
                &mut action,
                (&mut data as *mut WINTRUST_DATA).cast::<c_void>(),
            );
        }
        SignatureInfo {
            status: status_from_code(code),
            signer,
            code: Some(code),
        }
    }

    fn signer_name(state: HANDLE) -> Option<String> {
        // SAFETY: the state data comes from a successful verification that is still open;
        // every pointer is checked before use and the buffer is sized by the first call.
        unsafe {
            let provider = WTHelperProvDataFromStateData(state);
            if provider.is_null() {
                return None;
            }
            let signer = WTHelperGetProvSignerFromChain(provider, 0, false, 0);
            if signer.is_null() {
                return None;
            }
            let certificate = WTHelperGetProvCertFromChain(signer, 0);
            if certificate.is_null() || (*certificate).pCert.is_null() {
                return None;
            }
            let context = (*certificate).pCert;
            let length = CertGetNameStringW(context, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, None, None);
            if length <= 1 {
                return None;
            }
            let mut buffer = vec![0u16; length as usize];
            let written = CertGetNameStringW(
                context,
                CERT_NAME_SIMPLE_DISPLAY_TYPE,
                0,
                None,
                Some(&mut buffer),
            );
            let end = (written as usize).saturating_sub(1).min(buffer.len());
            let name = String::from_utf16_lossy(&buffer[..end]);
            (!name.trim().is_empty()).then(|| name.trim().to_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_mapped() {
        assert_eq!(status_from_code(0), SignatureStatus::Valid);
        assert_eq!(status_from_code(0x800B_0100), SignatureStatus::Unsigned);
        assert_eq!(status_from_code(0x8009_6010), SignatureStatus::Tampered);
        assert_eq!(status_from_code(0x800B_0109), SignatureStatus::Untrusted);
        assert_eq!(status_from_code(0x800B_010C), SignatureStatus::Revoked);
        assert_eq!(status_from_code(0x800B_0101), SignatureStatus::Expired);
        assert_eq!(status_from_code(0x1234), SignatureStatus::Error);
    }

    #[cfg(windows)]
    #[test]
    fn system_files_are_signed() {
        // notepad.exe is catalog-signed on recent Windows versions: the embedded signature
        // check may report it unsigned, so only the absence of errors is asserted here.
        let path = std::path::Path::new("C:\\Windows\\System32\\notepad.exe");
        let info = verify(path);
        assert_ne!(info.status, SignatureStatus::Error);
    }

    #[test]
    fn missing_files_are_not_valid() {
        let info = verify(Path::new("Z:\\does\\not\\exist.exe"));
        assert_ne!(info.status, SignatureStatus::Valid);
    }
}
