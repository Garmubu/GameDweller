//! Programs started with administrator rights (UAC prompt), without waiting for them.

use std::path::Path;
use std::time::Duration;

/// Quotes a command line argument following the rules of `CommandLineToArgvW`.
#[cfg(any(windows, test))]
pub fn quote_argument(argument: &str) -> String {
    if !argument.is_empty() && !argument.contains([' ', '\t', '"']) {
        return argument.to_owned();
    }
    let mut quoted = String::with_capacity(argument.len() + 2);
    quoted.push('"');
    let mut backslashes = 0usize;
    for c in argument.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                quoted.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                quoted.push('"');
                backslashes = 0;
            }
            other => {
                quoted.extend(std::iter::repeat_n('\\', backslashes));
                quoted.push(other);
                backslashes = 0;
            }
        }
    }
    // Backslashes before the closing quote are doubled.
    quoted.extend(std::iter::repeat_n('\\', backslashes * 2));
    quoted.push('"');
    quoted
}

/// Command line made of several arguments.
#[cfg(any(windows, test))]
pub fn command_line(arguments: &[String]) -> String {
    arguments
        .iter()
        .map(|argument| quote_argument(argument))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Why an elevated program did not start (`Refused` when the user refused the UAC prompt).
pub use gd_common::win::ElevationError as ElevateError;

#[cfg(windows)]
mod imp {
    use gd_common::win::start_elevated;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{TerminateProcess, WaitForSingleObject};

    use super::*;

    /// An elevated process; its handle value is kept as an integer so that the value can
    /// move between threads.
    pub struct ElevatedProcess(isize);

    impl ElevatedProcess {
        fn handle(&self) -> HANDLE {
            HANDLE(self.0 as *mut core::ffi::c_void)
        }

        /// Starts `program` through the UAC prompt (blocks until the prompt is answered).
        pub fn spawn(program: &Path, arguments: &[String]) -> Result<Self, ElevateError> {
            let process = start_elevated(program, &command_line(arguments), None, false)?;
            Ok(ElevatedProcess(process.0 as isize))
        }

        /// Waits for the process to exit; `false` when it is still running.
        pub fn wait(&self, timeout: Duration) -> bool {
            let milliseconds = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
            // SAFETY: valid process handle.
            unsafe { WaitForSingleObject(self.handle(), milliseconds) == WAIT_OBJECT_0 }
        }

        pub fn terminate(&self) {
            // SAFETY: valid process handle; a failure is ignored.
            let _ = unsafe { TerminateProcess(self.handle(), 1) };
        }
    }

    impl Drop for ElevatedProcess {
        fn drop(&mut self) {
            // SAFETY: the handle was returned by ShellExecuteExW and is closed once.
            let _ = unsafe { CloseHandle(self.handle()) };
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub struct ElevatedProcess;

    impl ElevatedProcess {
        pub fn spawn(_program: &Path, _arguments: &[String]) -> Result<Self, ElevateError> {
            Err(ElevateError::Failed("only available on Windows".to_owned()))
        }

        pub fn wait(&self, _timeout: Duration) -> bool {
            true
        }

        pub fn terminate(&self) {}
    }
}

pub use imp::ElevatedProcess;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_arguments() {
        assert_eq!(quote_argument("plain"), "plain");
        assert_eq!(quote_argument(""), "\"\"");
        assert_eq!(
            quote_argument(r"C:\Program Files\x"),
            r#""C:\Program Files\x""#
        );
        assert_eq!(quote_argument(r"E:\ "), r#""E:\ ""#);
        assert_eq!(quote_argument(r"C:\with space\"), r#""C:\with space\\""#);
        assert_eq!(quote_argument(r#"say "hi""#), r#""say \"hi\"""#);
        assert_eq!(
            command_line(&["monitor".into(), "--box".into(), "GD Test".into()]),
            r#"monitor --box "GD Test""#
        );
    }
}
