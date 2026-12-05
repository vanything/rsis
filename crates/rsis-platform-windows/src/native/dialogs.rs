use rsis_ir::RsisError;
use rsis_platform::{ConfirmChoice, ConfirmDialog};
use windows::Win32::UI::WindowsAndMessaging::{
    IDNO, IDYES, MB_DEFBUTTON2, MB_DEFBUTTON3, MB_ICONQUESTION, MB_SETFOREGROUND, MB_YESNO,
    MB_YESNOCANCEL, MessageBoxW,
};
use windows::core::PCWSTR;

use super::wide::wide;

#[derive(Clone, Copy, Debug)]
pub struct WindowsConfirmDialog;

impl ConfirmDialog for WindowsConfirmDialog {
    fn confirm(&self, title: &str, message: &str) -> Result<bool, RsisError> {
        let title = wide(title);
        let message = wide(message);
        let result = unsafe {
            MessageBoxW(
                None,
                PCWSTR(message.as_ptr()),
                PCWSTR(title.as_ptr()),
                MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2 | MB_SETFOREGROUND,
            )
        };
        Ok(result == IDYES)
    }

    fn choose(&self, title: &str, message: &str) -> Result<ConfirmChoice, RsisError> {
        let title = wide(title);
        let message = wide(message);
        let result = unsafe {
            MessageBoxW(
                None,
                PCWSTR(message.as_ptr()),
                PCWSTR(title.as_ptr()),
                MB_YESNOCANCEL | MB_ICONQUESTION | MB_DEFBUTTON3 | MB_SETFOREGROUND,
            )
        };
        if result == IDYES {
            Ok(ConfirmChoice::Yes)
        } else if result == IDNO {
            Ok(ConfirmChoice::No)
        } else {
            Ok(ConfirmChoice::Cancel)
        }
    }
}
