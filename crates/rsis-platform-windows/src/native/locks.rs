use std::path::PathBuf;

use rsis_ir::RsisError;
use rsis_platform::{FileLockManager, FileLockSession};
use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::RestartManager::{
    RM_PROCESS_INFO, RmEndSession, RmForceShutdown, RmGetList, RmRegisterResources, RmRestart,
    RmShutdown, RmStartSession,
};
use windows::core::{PCWSTR, PWSTR};

use super::wide::{from_wide, wide_path};

#[derive(Clone, Copy, Debug)]
pub struct WindowsFileLocks;

struct WindowsLockSession {
    handle: Option<u32>,
    apps: Vec<String>,
}

impl FileLockSession for WindowsLockSession {
    fn app_names(&self) -> Vec<String> {
        self.apps.clone()
    }

    fn restart(&mut self) -> Result<(), RsisError> {
        let Some(handle) = self.handle.take() else {
            return Ok(());
        };
        unsafe {
            let restart = RmRestart(handle, Some(0), None);
            let end = RmEndSession(handle);
            if restart != ERROR_SUCCESS {
                return Err(rm_error("restart applications", restart));
            }
            let _ = end;
        }
        Ok(())
    }
}

impl Drop for WindowsLockSession {
    fn drop(&mut self) {
        let Some(handle) = self.handle.take() else {
            return;
        };
        unsafe {
            let _ = RmRestart(handle, Some(0), None);
            let _ = RmEndSession(handle);
        }
    }
}

fn rm_error(operation: &str, error: WIN32_ERROR) -> RsisError {
    RsisError::Execution(format!(
        "Restart Manager: {operation} failed (error {})",
        error.0
    ))
}

impl FileLockManager for WindowsFileLocks {
    fn release(&self, paths: &[PathBuf]) -> Result<Option<Box<dyn FileLockSession>>, RsisError> {
        if paths.is_empty() {
            return Ok(None);
        }
        let mut key = [0u16; 33];
        let mut handle = 0u32;
        unsafe {
            let started = RmStartSession(&mut handle, None, PWSTR(key.as_mut_ptr()));
            if started != ERROR_SUCCESS {
                return Err(rm_error("start session", started));
            }
        }
        let result = (|| -> Result<Option<Box<dyn FileLockSession>>, RsisError> {
            let wide_paths: Vec<Vec<u16>> = paths.iter().map(|path| wide_path(path)).collect();
            let file_refs: Vec<PCWSTR> = wide_paths
                .iter()
                .map(|path| PCWSTR(path.as_ptr()))
                .collect();
            unsafe {
                let registered = RmRegisterResources(handle, Some(&file_refs), None, None);
                if registered != ERROR_SUCCESS {
                    return Err(rm_error("register resources", registered));
                }
            }

            let mut needed = 0u32;
            let mut count = 0u32;
            let mut reasons = 0u32;
            unsafe {
                let listed = RmGetList(handle, &mut needed, &mut count, None, &mut reasons);
                if listed == ERROR_SUCCESS || needed == 0 {
                    return Ok(None);
                }
                if listed != ERROR_MORE_DATA {
                    return Err(rm_error("enumerate processes", listed));
                }
                let mut infos: Vec<RM_PROCESS_INFO> = vec![std::mem::zeroed(); needed as usize];
                count = needed;
                let listed = RmGetList(
                    handle,
                    &mut needed,
                    &mut count,
                    Some(infos.as_mut_ptr()),
                    &mut reasons,
                );
                if listed != ERROR_SUCCESS {
                    return Err(rm_error("enumerate processes", listed));
                }
                let apps: Vec<String> = infos[..count as usize]
                    .iter()
                    .map(|info| from_wide(&info.strAppName))
                    .collect();
                let shutdown = RmShutdown(handle, RmForceShutdown.0 as u32, None);
                if shutdown != ERROR_SUCCESS {
                    return Err(rm_error("close applications", shutdown));
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
                Ok(Some(Box::new(WindowsLockSession {
                    handle: Some(handle),
                    apps,
                }) as Box<dyn FileLockSession>))
            }
        })();
        if result.is_err() {
            unsafe {
                let _ = RmEndSession(handle);
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn releasing_unlocked_file_is_a_noop() {
        let path = std::env::temp_dir().join(format!("rsis-lock-{}", std::process::id()));
        std::fs::write(&path, "lock test").unwrap();
        let session = WindowsFileLocks
            .release(std::slice::from_ref(&path))
            .unwrap();
        assert!(session.is_none());
        std::fs::remove_file(&path).unwrap();
    }
}
