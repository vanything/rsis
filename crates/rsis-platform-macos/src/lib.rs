use rsis_ir::{Platform, RsisError};
use rsis_platform::PlatformBackend;

#[derive(Clone, Copy, Debug)]
pub struct MacosBackend {
    fs: rsis_platform::StdFileSystem,
    process: MacosProcess,
    known_folders: MacosKnownFolders,
}

pub static BACKEND: MacosBackend = MacosBackend {
    fs: rsis_platform::StdFileSystem,
    process: MacosProcess,
    known_folders: MacosKnownFolders,
};

impl PlatformBackend for MacosBackend {
    fn platform(&self) -> Platform {
        Platform::Macos
    }

    fn fs(&self) -> &dyn rsis_platform::FileSystem {
        &self.fs
    }

    fn registry(&self) -> Option<&dyn rsis_platform::Registry> {
        None
    }

    fn shortcut(&self) -> Option<&dyn rsis_platform::ShortcutManager> {
        None
    }

    fn environment(&self) -> &dyn rsis_platform::Environment {
        &MacosEnvironment
    }

    fn process(&self) -> &dyn rsis_platform::ProcessManager {
        &self.process
    }

    fn known_folders(&self) -> &dyn rsis_platform::KnownFolders {
        &self.known_folders
    }

    fn elevation(&self) -> &dyn rsis_platform::Elevation {
        &MacosElevation
    }
}

#[derive(Clone, Copy, Debug)]
pub struct MacosEnvironment;

impl rsis_platform::Environment for MacosEnvironment {
    fn read(
        &self,
        _scope: rsis_ir::types::Scope,
        _name: &str,
    ) -> Result<Option<String>, RsisError> {
        Err(RsisError::NotImplemented(
            "macos environment management lands in milestone 3".to_string(),
        ))
    }

    fn write(
        &self,
        _scope: rsis_ir::types::Scope,
        _name: &str,
        _value: &str,
    ) -> Result<(), RsisError> {
        Err(RsisError::NotImplemented(
            "macos environment management lands in milestone 3".to_string(),
        ))
    }

    fn delete(&self, _scope: rsis_ir::types::Scope, _name: &str) -> Result<(), RsisError> {
        Err(RsisError::NotImplemented(
            "macos environment management lands in milestone 3".to_string(),
        ))
    }

    fn broadcast_change(&self) -> Result<(), RsisError> {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct MacosProcess;

impl rsis_platform::ProcessManager for MacosProcess {
    fn start(&self, launch: &rsis_platform::ProcessLaunch) -> Result<i64, RsisError> {
        let mut command = std::process::Command::new(&launch.exe);
        if !launch.arguments.trim().is_empty() {
            command.args(launch.arguments.split_whitespace());
        }
        if let Some(working_dir) = &launch.working_dir {
            command.current_dir(working_dir);
        }
        if !launch.wait {
            return command.spawn().map(|_| 0).map_err(|error| {
                RsisError::Execution(format!("failed to start {}: {error}", launch.exe.display()))
            });
        }
        let timeout = launch.timeout_ms.map(std::time::Duration::from_millis);
        let mut child = command.spawn().map_err(|error| {
            RsisError::Execution(format!("failed to start {}: {error}", launch.exe.display()))
        })?;
        let deadline = timeout.map(|timeout| std::time::Instant::now() + timeout);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    return Ok(status.code().map(|code| code as i64).unwrap_or(-1));
                }
                Ok(None) => {
                    if let Some(deadline) = deadline
                        && std::time::Instant::now() >= deadline
                    {
                        let _ = child.kill();
                        return Err(RsisError::Execution(format!(
                            "process {} timed out",
                            launch.exe.display()
                        )));
                    }
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
                Err(error) => {
                    return Err(RsisError::Execution(format!(
                        "wait for {}: {error}",
                        launch.exe.display()
                    )));
                }
            }
        }
    }

    fn pids_by_image_name(&self, _image_name: &str) -> Result<Vec<u32>, RsisError> {
        Err(RsisError::NotImplemented(
            "macos process enumeration lands in milestone 3".to_string(),
        ))
    }

    fn stop_by_image_name(
        &self,
        _image_name: &str,
        _timeout_ms: u64,
        _force: bool,
    ) -> Result<(), RsisError> {
        Err(RsisError::NotImplemented(
            "macos process termination lands in milestone 3".to_string(),
        ))
    }

    fn wait_for_exit(&self, _image_name: &str, _timeout_ms: Option<u64>) -> Result<(), RsisError> {
        Err(RsisError::NotImplemented(
            "macos process waiting lands in milestone 3".to_string(),
        ))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct MacosKnownFolders;

impl rsis_platform::KnownFolders for MacosKnownFolders {
    fn path(&self, folder: rsis_platform::KnownFolder) -> Result<std::path::PathBuf, RsisError> {
        let home = std::env::var("HOME")
            .map(std::path::PathBuf::from)
            .map_err(|_| RsisError::Execution("HOME not set".to_string()))?;
        Ok(match folder {
            rsis_platform::KnownFolder::Home => home.clone(),
            rsis_platform::KnownFolder::LocalAppData => home.join("Library/Application Support"),
            rsis_platform::KnownFolder::AppData => home.join("Library/Application Support"),
            rsis_platform::KnownFolder::ProgramFiles => std::path::PathBuf::from("/Applications"),
            rsis_platform::KnownFolder::ProgramFilesX86 => {
                std::path::PathBuf::from("/Applications")
            }
            rsis_platform::KnownFolder::ProgramFilesCommon => {
                std::path::PathBuf::from("/Library/Application Support")
            }
            rsis_platform::KnownFolder::CommonAppData => {
                std::path::PathBuf::from("/Library/Application Support")
            }
            rsis_platform::KnownFolder::Desktop => home.join("Desktop"),
            rsis_platform::KnownFolder::StartMenu
            | rsis_platform::KnownFolder::Programs
            | rsis_platform::KnownFolder::CommonStartMenu
            | rsis_platform::KnownFolder::CommonPrograms
            | rsis_platform::KnownFolder::Startup
            | rsis_platform::KnownFolder::CommonStartup
            | rsis_platform::KnownFolder::Windows
            | rsis_platform::KnownFolder::System => {
                return Err(RsisError::UnsupportedPlatform(
                    "folder is not defined on macOS in milestone 1".to_string(),
                ));
            }
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct MacosElevation;

impl rsis_platform::Elevation for MacosElevation {
    fn is_elevated(&self) -> bool {
        false
    }

    fn self_elevate(
        &self,
        _arguments: &[std::ffi::OsString],
        _visible: bool,
    ) -> Result<i32, RsisError> {
        Err(RsisError::NotImplemented(
            "macos elevation lands in milestone 3".to_string(),
        ))
    }
}
