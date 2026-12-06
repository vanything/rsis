use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::OsStrExt;

use rsis_ir::RsisError;
use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, INFINITE, OpenProcessToken, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL};
use windows::core::{HRESULT, PCWSTR};

use super::wide::wide;

const BACKSLASH: u16 = 0x5C;
const QUOTE: u16 = 0x22;
const SPACE: u16 = 0x20;

#[derive(Clone, Copy, Debug)]
pub struct WindowsElevation;

impl rsis_platform::Elevation for WindowsElevation {
    fn is_elevated(&self) -> bool {
        unsafe {
            let mut token = HANDLE::default();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
                return false;
            }
            let mut elevation = TOKEN_ELEVATION::default();
            let mut return_length = 0u32;
            let result = GetTokenInformation(
                token,
                TokenElevation,
                Some(&mut elevation as *mut TOKEN_ELEVATION as *mut core::ffi::c_void),
                std::mem::size_of::<TOKEN_ELEVATION>() as u32,
                &mut return_length,
            );
            let _ = CloseHandle(token);
            result.is_ok() && elevation.TokenIsElevated != 0
        }
    }

    fn self_elevate(&self, arguments: &[OsString], visible: bool) -> Result<i32, RsisError> {
        let current = std::env::current_exe().map_err(|error| {
            RsisError::Execution(format!("cannot locate the setup executable: {error}"))
        })?;
        let mut command_line = Vec::new();
        for (index, argument) in arguments.iter().enumerate() {
            if index > 0 {
                command_line.push(SPACE);
            }
            append_quoted(&mut command_line, argument);
        }
        command_line.push(0);
        let verb = wide("runas");
        let file = wide(&current.to_string_lossy());
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            lpVerb: PCWSTR(verb.as_ptr()),
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: PCWSTR(command_line.as_ptr()),
            nShow: if visible { SW_SHOWNORMAL } else { SW_HIDE }.0,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            ..Default::default()
        };
        unsafe {
            ShellExecuteExW(&mut info as *mut SHELLEXECUTEINFOW).map_err(|error| {
                if error.code() == HRESULT::from_win32(ERROR_CANCELLED.0) {
                    RsisError::Execution(
                        "administrator rights were declined; this package requires them \
                         ([runtime] execution-level = \"require-administrator\")"
                            .to_string(),
                    )
                } else {
                    RsisError::Execution(format!("could not start the elevated setup: {error}"))
                }
            })?;
            if info.hProcess.is_invalid() {
                return Err(RsisError::Execution(
                    "the elevated setup did not return a process handle".to_string(),
                ));
            }
            let waited = WaitForSingleObject(info.hProcess, INFINITE);
            let mut code = 0u32;
            let _ = GetExitCodeProcess(info.hProcess, &mut code);
            let _ = CloseHandle(info.hProcess);
            if waited != WAIT_OBJECT_0 {
                return Err(RsisError::Execution(
                    "waiting for the elevated setup failed".to_string(),
                ));
            }
            Ok(code as i32)
        }
    }
}

/// Appends `argument` to a command line the way the C runtime expects:
/// always quoted, backslashes doubled before a quote, quotes escaped.
fn append_quoted(command_line: &mut Vec<u16>, argument: &OsStr) {
    command_line.push(QUOTE);
    let mut backslashes = 0usize;
    for unit in argument.encode_wide() {
        if unit == BACKSLASH {
            backslashes += 1;
            continue;
        }
        let doubled = backslashes * if unit == QUOTE { 2 } else { 1 };
        command_line.extend(std::iter::repeat_n(BACKSLASH, doubled));
        if unit == QUOTE {
            command_line.push(BACKSLASH);
        }
        command_line.push(unit);
        backslashes = 0;
    }
    command_line.extend(std::iter::repeat_n(BACKSLASH, backslashes * 2));
    command_line.push(QUOTE);
}

#[cfg(test)]
mod tests {
    use super::{SPACE, WindowsElevation, append_quoted};

    fn quoted(arguments: &[&str]) -> String {
        let mut command_line = Vec::new();
        for (index, argument) in arguments.iter().enumerate() {
            if index > 0 {
                command_line.push(SPACE);
            }
            append_quoted(&mut command_line, std::ffi::OsStr::new(argument));
        }
        String::from_utf16(&command_line).unwrap()
    }

    #[test]
    fn arguments_with_spaces_stay_one_argument() {
        assert_eq!(
            quoted(&["--dir=C:\\Program Files\\App", "--silent"]),
            "\"--dir=C:\\Program Files\\App\" \"--silent\""
        );
    }

    #[test]
    fn quotes_and_trailing_backslashes_are_escaped() {
        assert_eq!(quoted(&["a\"b"]), "\"a\\\"b\"");
        assert_eq!(quoted(&["C:\\dir\\"]), "\"C:\\dir\\\\\"");
        assert_eq!(quoted(&[""]), "\"\"");
    }

    #[test]
    fn elevation_check_does_not_panic() {
        use rsis_platform::Elevation;

        let _ = WindowsElevation.is_elevated();
    }
}
