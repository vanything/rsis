pub mod branding;

#[cfg(target_os = "windows")]
mod native;

#[cfg(target_os = "windows")]
pub use native::WindowsBackend;

#[cfg(target_os = "windows")]
pub static BACKEND: WindowsBackend = WindowsBackend::new();
