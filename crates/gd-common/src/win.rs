//! Windows helpers: wide strings and programs started with administrator rights.

use std::fmt;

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

    use windows::Win32::Foundation::{ERROR_CANCELLED, HANDLE};
    use windows::Win32::UI::Shell::{
        SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
        ShellExecuteExW,
    };
    use windows::core::{HRESULT, PCWSTR};

    use super::ElevationError;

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
}

#[cfg(windows)]
pub use imp::{start_elevated, wide};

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

    #[cfg(windows)]
    #[test]
    fn wide_strings_end_with_a_null() {
        assert_eq!(wide("ab"), [97, 98, 0]);
    }
}
