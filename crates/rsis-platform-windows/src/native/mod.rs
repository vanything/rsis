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

    fn elevation(&self) -> &dyn rsis_platform::Elevation {
        &self.elevation
    }
}
