#![windows_subsystem = "windows"]

use std::env;
use std::ffi::c_void;
use std::path::Path;

#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(
        hwnd: *mut c_void,
        text: *const u16,
        caption: *const u16,
        utype: u32,
    ) -> i32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn main() {
    if env::args().any(|argument| argument == "--check") {
        return;
    }

    let executable = env::current_exe().unwrap_or_else(|_| Path::new("MyApp.exe").to_path_buf());
    let message = format!(
        "MyApp is installed and running.\n\nExecutable:\n{}\n\nVersion 1.0.0",
        executable.display()
    );
    let message = wide(&message);
    let title = wide("MyApp");
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            message.as_ptr(),
            title.as_ptr(),
            0x0000_0040,
        );
    }
}
