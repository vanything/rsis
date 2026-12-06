use std::path::Path;

use rsis_ir::Platform;
use rsis_ir::RsisError;
use rsis_platform::{PlatformBackend, ProcessLaunch, ShortcutData};

#[derive(Clone, Copy, Debug)]
pub struct LinuxBackend {
    fs: rsis_platform::StdFileSystem,
    shortcut: LinuxShortcuts,
    process: LinuxProcess,
    known_folders: LinuxKnownFolders,
}

pub static BACKEND: LinuxBackend = LinuxBackend {
    fs: rsis_platform::StdFileSystem,
    shortcut: LinuxShortcuts,
    process: LinuxProcess,
    known_folders: LinuxKnownFolders,
};

impl PlatformBackend for LinuxBackend {
    fn platform(&self) -> Platform {
        Platform::Linux
    }

    fn fs(&self) -> &dyn rsis_platform::FileSystem {
        &self.fs
    }

    fn registry(&self) -> Option<&dyn rsis_platform::Registry> {
        None
    }

    fn shortcut(&self) -> Option<&dyn rsis_platform::ShortcutManager> {
        Some(&self.shortcut)
    }

    fn environment(&self) -> &dyn rsis_platform::Environment {
        &LinuxEnvironment
    }

    fn process(&self) -> &dyn rsis_platform::ProcessManager {
        &self.process
    }

    fn known_folders(&self) -> &dyn rsis_platform::KnownFolders {
        &self.known_folders
    }

    fn elevation(&self) -> &dyn rsis_platform::Elevation {
        &LinuxElevation
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LinuxShortcuts;

impl rsis_platform::ShortcutManager for LinuxShortcuts {
    fn create(&self, path: &Path, data: &ShortcutData) -> Result<(), RsisError> {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "shortcut".to_string());
        let icon = data.icon.as_deref().unwrap_or("");
        let desktop_entry = format!(
            "[Desktop Entry]\nType=Application\nName={}\nComment={}\nExec={} {}\nIcon={}\nTerminal=false\n",
            name.trim_end_matches(".desktop"),
            data.description,
            data.target.display(),
            data.arguments,
            icon
        );
        std::fs::write(path, desktop_entry).map_err(|error| {
            RsisError::Io(std::io::Error::new(
                error.kind(),
                format!("{}: {error}", path.display()),
            ))
        })
    }

    fn delete(&self, path: &Path) -> Result<(), RsisError> {
        std::fs::remove_file(path).map_err(|error| {
            RsisError::Io(std::io::Error::new(
                error.kind(),
                format!("{}: {error}", path.display()),
            ))
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LinuxEnvironment;

impl rsis_platform::Environment for LinuxEnvironment {
    fn read(
        &self,
        _scope: rsis_ir::types::Scope,
        _name: &str,
    ) -> Result<Option<String>, RsisError> {
        Err(RsisError::NotImplemented(
            "linux environment management lands in milestone 4".to_string(),
        ))
    }

    fn write(
        &self,
        _scope: rsis_ir::types::Scope,
        _name: &str,
        _value: &str,
    ) -> Result<(), RsisError> {
        Err(RsisError::NotImplemented(
            "linux environment management lands in milestone 4".to_string(),
        ))
    }

    fn delete(&self, _scope: rsis_ir::types::Scope, _name: &str) -> Result<(), RsisError> {
        Err(RsisError::NotImplemented(
            "linux environment management lands in milestone 4".to_string(),
        ))
    }

    fn broadcast_change(&self) -> Result<(), RsisError> {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LinuxProcess;

fn push_arguments(command: &mut std::process::Command, arguments: &str) {
    command.args(arguments.split_whitespace());
}

impl rsis_platform::ProcessManager for LinuxProcess {
    fn start(&self, launch: &ProcessLaunch) -> Result<i64, RsisError> {
        let mut command = std::process::Command::new(&launch.exe);
        if !launch.arguments.trim().is_empty() {
            push_arguments(&mut command, launch.arguments.as_str());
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

    fn pids_by_image_name(&self, image_name: &str) -> Result<Vec<u32>, RsisError> {
        let mut pids = Vec::new();
        let proc_dir = std::path::Path::new("/proc");
        if !proc_dir.is_dir() {
            return Ok(pids);
        }
        if let Ok(entries) = std::fs::read_dir(proc_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                let Ok(pid) = name.parse::<u32>() else {
                    continue;
                };
                if let Ok(comm) = std::fs::read_to_string(entry.path().join("comm"))
                    && comm.trim() == image_name
                {
                    pids.push(pid);
                }
            }
        }
        Ok(pids)
    }

    fn stop_by_image_name(
        &self,
        _image_name: &str,
        _timeout_ms: u64,
        _force: bool,
    ) -> Result<(), RsisError> {
        Err(RsisError::NotImplemented(
            "linux process termination lands in milestone 4".to_string(),
        ))
    }

    fn wait_for_exit(&self, _image_name: &str, _timeout_ms: Option<u64>) -> Result<(), RsisError> {
        Err(RsisError::NotImplemented(
            "linux process waiting lands in milestone 4".to_string(),
        ))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LinuxKnownFolders;

impl rsis_platform::KnownFolders for LinuxKnownFolders {
    fn path(&self, folder: rsis_platform::KnownFolder) -> Result<std::path::PathBuf, RsisError> {
        let home = std::env::var("HOME")
            .map(std::path::PathBuf::from)
            .map_err(|_| RsisError::Execution("HOME not set".to_string()))?;
        let data_home = std::env::var("XDG_DATA_HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| home.join(".local/share"));
        let config_home = std::env::var("XDG_CONFIG_HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| home.join(".config"));
        Ok(match folder {
            rsis_platform::KnownFolder::Home => home,
            rsis_platform::KnownFolder::LocalAppData => data_home,
            rsis_platform::KnownFolder::AppData => config_home,
            rsis_platform::KnownFolder::ProgramFiles => std::path::PathBuf::from("/usr/bin"),
            rsis_platform::KnownFolder::ProgramFilesX86 => std::path::PathBuf::from("/usr/bin"),
            rsis_platform::KnownFolder::ProgramFilesCommon => {
                std::path::PathBuf::from("/usr/local/bin")
            }
            rsis_platform::KnownFolder::CommonAppData => {
                std::path::PathBuf::from("/usr/local/share")
            }
            rsis_platform::KnownFolder::Desktop => home.join("Desktop"),
            rsis_platform::KnownFolder::StartMenu => data_home.join("applications"),
            rsis_platform::KnownFolder::CommonStartMenu => {
                std::path::PathBuf::from("/usr/share/applications")
            }
            rsis_platform::KnownFolder::Programs => data_home.join("applications"),
            rsis_platform::KnownFolder::CommonPrograms => {
                std::path::PathBuf::from("/usr/share/applications")
            }
            rsis_platform::KnownFolder::Startup => config_home.join("autostart"),
            rsis_platform::KnownFolder::CommonStartup => {
                std::path::PathBuf::from("/etc/xdg/autostart")
            }
            rsis_platform::KnownFolder::Windows | rsis_platform::KnownFolder::System => {
                return Err(RsisError::UnsupportedPlatform(
                    "windows-only known folder".to_string(),
                ));
            }
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LinuxElevation;

impl rsis_platform::Elevation for LinuxElevation {
    fn is_elevated(&self) -> bool {
        false
    }

    fn self_elevate(
        &self,
        _arguments: &[std::ffi::OsString],
        _visible: bool,
    ) -> Result<i32, RsisError> {
        Err(RsisError::NotImplemented(
            "linux elevation lands in milestone 4".to_string(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsis_platform::ShortcutManager as _;

    #[test]
    fn writes_desktop_entry() {
        let root = std::env::temp_dir().join("rsis-linux-shortcut-test");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let shortcut_path = root.join("axiom.desktop");
        let data = ShortcutData {
            description: "Axiom app".to_string(),
            target: "/opt/axiom/axiom".into(),
            arguments: "--run".to_string(),
            working_dir: None,
            icon: Some("axiom".to_string()),
        };
        LinuxShortcuts.create(&shortcut_path, &data).unwrap();
        let content = std::fs::read_to_string(&shortcut_path).unwrap();
        assert!(content.contains("[Desktop Entry]"));
        assert!(content.contains("Exec=/opt/axiom/axiom --run"));
        LinuxShortcuts.delete(&shortcut_path).unwrap();
        assert!(!shortcut_path.exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
