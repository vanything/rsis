use rsis_ir::RsisError;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use super::wide::wide;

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

    fn self_elevate(&self, arguments: &[String]) -> Result<(), RsisError> {
        let current = std::env::current_exe()
            .map_err(|error| RsisError::Execution(format!("current_exe failed: {error}")))?;
        let parameters = arguments.join(" ");
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            lpVerb: windows::core::PCWSTR(wide("runas").as_ptr()),
            lpFile: windows::core::PCWSTR(wide(&current.to_string_lossy()).as_ptr()),
            lpParameters: windows::core::PCWSTR(wide(&parameters).as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            ..Default::default()
        };
        unsafe {
            ShellExecuteExW(&mut info as *mut SHELLEXECUTEINFOW)
                .map_err(|error| RsisError::Execution(format!("elevation failed: {error}")))?;
            if !info.hProcess.is_invalid() {
                let _ = CloseHandle(info.hProcess);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsis_platform::Elevation;

    #[test]
    fn elevation_check_does_not_panic() {
        let _ = WindowsElevation.is_elevated();
    }
}
