use std::time::Duration;

use super::wide::{wide, wide_path};
use rsis_ir::RsisError;
use rsis_platform::ProcessLaunch;
use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Console::GetConsoleCP;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetExitCodeProcess, INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::PCWSTR;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Copy, Debug)]
pub struct WindowsProcess;

impl WindowsProcess {
    fn spawn(&self, launch: &ProcessLaunch, creation_flags: u32) -> Result<i64, RsisError> {
        let mut command = std::process::Command::new(&launch.exe);
        use std::os::windows::process::CommandExt;
        command.creation_flags(creation_flags);
        if !launch.arguments.trim().is_empty() {
            command.raw_arg(launch.arguments.as_str());
        }
        if let Some(working_dir) = &launch.working_dir {
            command.current_dir(working_dir);
        }
        if !launch.wait {
            return command.spawn().map(|_| 0).map_err(|error| {
                RsisError::Execution(format!("failed to start {}: {error}", launch.exe.display()))
            });
        }
        let timeout = launch.timeout_ms.map(Duration::from_millis);
        let mut child = command.spawn().map_err(|error| {
            RsisError::Execution(format!("failed to start {}: {error}", launch.exe.display()))
        })?;
        let deadline = timeout.map(|timeout| std::time::Instant::now() + timeout);
        loop {
            match child.try_wait().map_err(|error| {
                RsisError::Execution(format!("wait for {}: {error}", launch.exe.display()))
            })? {
                Some(status) => {
                    return Ok(status.code().map(|code| code as i64).unwrap_or(-1));
                }
                None => {
                    if let Some(deadline) = deadline
                        && std::time::Instant::now() >= deadline
                    {
                        let _ = child.kill();
                        return Err(RsisError::Execution(format!(
                            "process {} timed out after {}ms",
                            launch.exe.display(),
                            timeout.map(|t| t.as_millis()).unwrap_or_default()
                        )));
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
            }
        }
    }
}

impl rsis_platform::ProcessManager for WindowsProcess {
    fn start(&self, launch: &ProcessLaunch) -> Result<i64, RsisError> {
        self.spawn(launch, CREATE_NO_WINDOW)
    }

    fn start_attached(&self, launch: &ProcessLaunch) -> Result<i64, RsisError> {
        // Share this process's console when there is one, otherwise stay windowless.
        let attached = unsafe { GetConsoleCP() != 0 };
        self.spawn(launch, if attached { 0 } else { CREATE_NO_WINDOW })
    }

    fn pids_by_image_name(&self, image_name: &str) -> Result<Vec<u32>, RsisError> {
        let mut pids = Vec::new();
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)
                .map_err(|error| RsisError::Execution(format!("snapshot failed: {error}")))?;
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut ok = Process32FirstW(snapshot, &mut entry).is_ok();
            while ok {
                let name = super::wide::from_wide(&entry.szExeFile);
                if name.eq_ignore_ascii_case(image_name) {
                    pids.push(entry.th32ProcessID);
                }
                ok = Process32NextW(snapshot, &mut entry).is_ok();
            }
            let _ = CloseHandle(snapshot);
        }
        Ok(pids)
    }

    fn stop_by_image_name(
        &self,
        image_name: &str,
        timeout_ms: u64,
        force: bool,
    ) -> Result<(), RsisError> {
        let pids = self.pids_by_image_name(image_name)?;
        if pids.is_empty() {
            return Ok(());
        }
        for pid in pids {
            unsafe {
                let access = PROCESS_TERMINATE | PROCESS_SYNCHRONIZE;
                let Some(handle) = OpenProcess(access, false, pid).ok() else {
                    continue;
                };
                if !force {
                    let wait_ms = timeout_ms.min(10_000) as u32;
                    if WaitForSingleObject(handle, wait_ms) == WAIT_OBJECT_0 {
                        let _ = CloseHandle(handle);
                        continue;
                    }
                }
                let _ = TerminateProcess(handle, 1);
                let _ = CloseHandle(handle);
            }
        }
        Ok(())
    }

    fn stop_by_pid(&self, pid: u32, timeout_ms: u64, force: bool) -> Result<(), RsisError> {
        unsafe {
            let access = PROCESS_TERMINATE | PROCESS_SYNCHRONIZE;
            let Some(handle) = OpenProcess(access, false, pid).ok() else {
                return Ok(());
            };
            if !force {
                let wait_ms = timeout_ms.min(10_000) as u32;
                if WaitForSingleObject(handle, wait_ms) == WAIT_OBJECT_0 {
                    let _ = CloseHandle(handle);
                    return Ok(());
                }
            }
            let _ = TerminateProcess(handle, 1);
            let _ = CloseHandle(handle);
        }
        Ok(())
    }

    fn start_elevated(&self, launch: &ProcessLaunch) -> Result<i64, RsisError> {
        let verb = wide("runas");
        let file = wide_path(&launch.exe);
        let parameters = wide(&launch.arguments);
        let directory = launch.working_dir.as_ref().map(|path| wide_path(path));
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            lpVerb: PCWSTR(verb.as_ptr()),
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: PCWSTR(parameters.as_ptr()),
            lpDirectory: directory
                .as_ref()
                .map_or(PCWSTR::null(), |value| PCWSTR(value.as_ptr())),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        unsafe {
            ShellExecuteExW(&mut info).map_err(|error| {
                RsisError::Execution(format!(
                    "failed to start elevated {}: {error}",
                    launch.exe.display()
                ))
            })?;
        }
        if info.hProcess.0.is_null() {
            return Err(RsisError::Execution(format!(
                "elevated process {} did not return a process handle",
                launch.exe.display()
            )));
        }
        if !launch.wait {
            let _ = unsafe { CloseHandle(info.hProcess) };
            return Ok(0);
        }
        let timeout = launch
            .timeout_ms
            .map(|ms| ms.min(u32::MAX as u64) as u32)
            .unwrap_or(INFINITE);
        let wait = unsafe { WaitForSingleObject(info.hProcess, timeout) };
        if wait == WAIT_TIMEOUT {
            let _ = unsafe { TerminateProcess(info.hProcess, 1) };
            let _ = unsafe { CloseHandle(info.hProcess) };
            return Err(RsisError::Execution(format!(
                "elevated process {} timed out",
                launch.exe.display()
            )));
        }
        let mut code = 0u32;
        let _ = unsafe { GetExitCodeProcess(info.hProcess, &mut code) };
        let _ = unsafe { CloseHandle(info.hProcess) };
        Ok(code as i64)
    }
    fn wait_for_exit(&self, image_name: &str, timeout_ms: Option<u64>) -> Result<(), RsisError> {
        let pids = self.pids_by_image_name(image_name)?;
        if pids.is_empty() {
            return Ok(());
        }
        for pid in pids {
            unsafe {
                let Some(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid).ok() else {
                    continue;
                };
                let result = match timeout_ms {
                    Some(timeout) => {
                        WaitForSingleObject(handle, timeout.min(u32::MAX as u64) as u32)
                    }
                    None => WaitForSingleObject(handle, u32::MAX - 1),
                };
                let _ = CloseHandle(handle);
                if result == WAIT_TIMEOUT {
                    return Err(RsisError::Execution(format!(
                        "timed out waiting for process {image_name} (pid {pid})"
                    )));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsis_platform::ProcessManager as _;
    use std::path::PathBuf;

    #[test]
    fn starts_and_waits_for_process() {
        let launch = ProcessLaunch {
            exe: PathBuf::from(r"C:\Windows\System32\whoami.exe"),
            arguments: String::new(),
            working_dir: None,
            wait: true,
            timeout_ms: Some(10_000),
        };
        let exit_code = WindowsProcess.start(&launch).unwrap();
        assert_eq!(exit_code, 0);
    }

    #[test]
    fn stops_process_by_pid() {
        use std::process::{Command, Stdio};

        let mut child = Command::new("powershell.exe")
            .args(["-NoProfile", "-Command", "Start-Sleep -Seconds 30"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(250));
        WindowsProcess.stop_by_pid(child.id(), 200, true).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            if child.try_wait().unwrap().is_some() {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "process {} was not terminated",
                child.id()
            );
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    #[test]
    fn lists_processes_by_image_name() {
        let pids = WindowsProcess.pids_by_image_name("svchost.exe").unwrap();
        assert!(!pids.is_empty());
        let missing = WindowsProcess
            .pids_by_image_name("rsis-definitely-missing-process.exe")
            .unwrap();
        assert!(missing.is_empty());
    }

    #[test]
    fn waiting_for_missing_process_is_ok() {
        WindowsProcess
            .wait_for_exit("rsis-definitely-missing-process.exe", Some(100))
            .unwrap();
    }
}
