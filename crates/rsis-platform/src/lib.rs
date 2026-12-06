pub mod command_line;
pub mod dll;
pub mod elevation;
pub mod environment;
pub mod fs;
pub mod known_folders;
pub mod locks;
pub mod process;
pub mod registry;
pub mod service;
pub mod shared;
pub mod shortcut;
pub mod std_fs;
pub mod ui;

pub use command_line::canonical_switches;
pub use dll::DllRegistration;
pub use elevation::Elevation;
pub use environment::Environment;
pub use fs::{FileSystem, FsMetadata};
pub use known_folders::{KnownFolder, KnownFolders};
pub use locks::{FileLockManager, FileLockSession};
pub use process::{ProcessLaunch, ProcessManager};
pub use registry::{Registry, RegistryData};
pub use service::{
    ServiceInstallOutcome, ServiceManager, ServiceSpec, ServiceStartOutcome, ServiceStopOutcome,
};
pub use shortcut::{ShortcutData, ShortcutManager};
pub use std_fs::StdFileSystem;
pub use ui::{
    CheckItem, ConfirmChoice, ConfirmDialog, MessageKind, WizardCommand, WizardEvent, WizardPage,
    WizardSurface,
};

use rsis_ir::types::Platform;

pub trait PlatformBackend {
    fn platform(&self) -> Platform;

    fn fs(&self) -> &dyn FileSystem;

    fn registry(&self) -> Option<&dyn Registry>;

    fn shortcut(&self) -> Option<&dyn ShortcutManager>;

    fn environment(&self) -> &dyn Environment;

    fn process(&self) -> &dyn ProcessManager;

    fn file_locks(&self) -> Option<&dyn FileLockManager> {
        None
    }

    fn service(&self) -> Option<&dyn ServiceManager> {
        None
    }

    fn confirm_dialog(&self) -> Option<&dyn ConfirmDialog> {
        None
    }

    fn dll_registration(&self) -> Option<&dyn DllRegistration> {
        None
    }

    fn known_folders(&self) -> &dyn KnownFolders;

    fn elevation(&self) -> &dyn Elevation;

    fn create_wizard(&self, _title: &str, _subtitle: &str) -> Option<Box<dyn WizardSurface>> {
        None
    }

    /// Hides the console window when this process is the only one using it
    /// (started from Explorer). A console shared with a shell is left alone.
    fn hide_console(&self) {}

    /// Whether this process has a console that no other process shares.
    fn owns_console(&self) -> bool {
        false
    }

    /// The command line exactly as this process received it, before argument
    /// splitting. Needed for the NSIS form `/D=<path>`; `None` where the
    /// platform does not expose it.
    fn raw_command_line(&self) -> Option<String> {
        None
    }
}
