pub mod context;
pub mod engine;
pub mod exec;

pub use context::{InstallContext, PayloadInfo, PayloadSource, RunMode};
pub use engine::{Engine, EngineError, EngineEvent, RunOutcome};

use rsis_platform::PlatformBackend;

pub fn backend() -> &'static dyn PlatformBackend {
    #[cfg(target_os = "windows")]
    {
        &rsis_platform_windows::BACKEND
    }
    #[cfg(target_os = "linux")]
    {
        &rsis_platform_linux::BACKEND
    }
    #[cfg(target_os = "macos")]
    {
        &rsis_platform_macos::BACKEND
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        &STUB_BACKEND
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
static STUB_BACKEND: rsis_platform_linux::LinuxBackend = rsis_platform_linux::BACKEND;
