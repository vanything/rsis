pub(crate) mod branding;
mod dialogs;
mod dll;
mod elevation;
mod env;
mod fs;
mod known_folders;
mod locks;
mod process;
mod registry;
mod service;
mod shortcut;
mod ui;
mod wide;

use rsis_platform::PlatformBackend;

pub use dialogs::WindowsConfirmDialog;
pub use dll::WindowsDllRegistration;
pub use elevation::WindowsElevation;
pub use env::WindowsEnvironment;
pub use fs::WindowsFs;
pub use known_folders::WindowsKnownFolders;
pub use locks::WindowsFileLocks;
pub use process::WindowsProcess;
pub use registry::WindowsRegistry;
pub use service::WindowsServices;
pub use shortcut::WindowsShortcuts;
pub use ui::Win32Wizard;

#[derive(Debug)]
pub struct WindowsBackend {
    fs: WindowsFs,
    registry: WindowsRegistry,
    environment: WindowsEnvironment,
    shortcut: WindowsShortcuts,
    process: WindowsProcess,
    known_folders: WindowsKnownFolders,
    elevation: WindowsElevation,
    locks: WindowsFileLocks,
    service: WindowsServices,
    dialogs: WindowsConfirmDialog,
    dll: WindowsDllRegistration,
}

impl WindowsBackend {
    pub const fn new() -> Self {
        Self {
            fs: WindowsFs,
            registry: WindowsRegistry::new(),
            environment: WindowsEnvironment,
            shortcut: WindowsShortcuts,
            process: WindowsProcess,
            known_folders: WindowsKnownFolders,
            elevation: WindowsElevation,
            locks: WindowsFileLocks,
            service: WindowsServices,
            dialogs: WindowsConfirmDialog,
            dll: WindowsDllRegistration,
        }
    }
}

impl Default for WindowsBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl PlatformBackend for WindowsBackend {
    fn platform(&self) -> rsis_ir::Platform {
        rsis_ir::Platform::Windows
    }

    fn fs(&self) -> &dyn rsis_platform::FileSystem {
        &self.fs
    }

    fn registry(&self) -> Option<&dyn rsis_platform::Registry> {
        Some(&self.registry)
    }

    fn shortcut(&self) -> Option<&dyn rsis_platform::ShortcutManager> {
        Some(&self.shortcut)
    }

    fn environment(&self) -> &dyn rsis_platform::Environment {
        &self.environment
    }

    fn process(&self) -> &dyn rsis_platform::ProcessManager {
        &self.process
    }

    fn file_locks(&self) -> Option<&dyn rsis_platform::FileLockManager> {
        Some(&self.locks)
    }

    fn service(&self) -> Option<&dyn rsis_platform::ServiceManager> {
        Some(&self.service)
    }

    fn confirm_dialog(&self) -> Option<&dyn rsis_platform::ConfirmDialog> {
        Some(&self.dialogs)
    }

    fn dll_registration(&self) -> Option<&dyn rsis_platform::DllRegistration> {
        Some(&self.dll)
    }

    fn known_folders(&self) -> &dyn rsis_platform::KnownFolders {
        &self.known_folders
    }

    fn create_wizard(
        &self,
        title: &str,
        subtitle: &str,
    ) -> Option<Box<dyn rsis_platform::ui::WizardSurface>> {
        Win32Wizard::create(title, subtitle)
            .ok()
            .map(|wizard| wizard as Box<dyn rsis_platform::ui::WizardSurface>)
    }

    fn hide_console(&self) {
        if !self.owns_console() {
            return;
        }
        unsafe {
            let console = windows::Win32::System::Console::GetConsoleWindow();
            if !console.is_invalid() {
                let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
                    console,
                    windows::Win32::UI::WindowsAndMessaging::SW_HIDE,
                );
            }
        }
    }

    fn owns_console(&self) -> bool {
        unsafe {
            if windows::Win32::System::Console::GetConsoleWindow().is_invalid() {
                return false;
            }
            // Shells share their console with every child; a console created for
            // this process alone lists exactly one process.
            let mut processes = [0u32; 8];
            windows::Win32::System::Console::GetConsoleProcessList(processes.as_mut_slice()) == 1
        }
    }

    fn raw_command_line(&self) -> Option<String> {
        unsafe {
            let pointer = windows::Win32::System::Environment::GetCommandLineW().0;
            if pointer.is_null() {
                return None;
            }
            let mut length = 0usize;
            while *pointer.add(length) != 0 {
                length += 1;
            }
            Some(String::from_utf16_lossy(std::slice::from_raw_parts(
                pointer, length,
            )))
        }
    }

    fn elevation(&self) -> &dyn rsis_platform::Elevation {
        &self.elevation
    }
}

#[cfg(test)]
mod tests {
    use super::WindowsBackend;
    use rsis_platform::PlatformBackend;

    #[test]
    fn raw_command_line_starts_with_the_program() {
        let raw = WindowsBackend::new().raw_command_line().unwrap();
        assert!(raw.contains("rsis_platform_windows"), "{raw}");
    }

    #[test]
    fn console_helpers_do_not_panic() {
        let backend = WindowsBackend::new();
        backend.hide_console();
        let _ = backend.owns_console();
    }
}
