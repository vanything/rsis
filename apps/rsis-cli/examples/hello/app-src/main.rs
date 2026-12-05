#![windows_subsystem = "windows"]

use std::env;

#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(
        window: *mut core::ffi::c_void,
        text: *const u16,
        caption: *const u16,
        box_type: u32,
    ) -> i32;
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn main() {
    let executable = env::current_exe()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|_| "<unknown>".to_string());
    let arguments: Vec<String> = env::args().skip(1).collect();
    let mut message = format!(
        "RSIS Hello 1.0.0\n\nI was installed from an RSIS setup package.\n\nRunning from:\n{executable}"
    );
    if !arguments.is_empty() {
        message.push_str(&format!("\n\nArguments: {}", arguments.join(" ")));
    }
    message.push_str("\n\nClick OK to close.");
    let text = wide(&message);
    let caption = wide("RSIS Hello");
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            caption.as_ptr(),
            0x0000_0040,
        );
    }
}
