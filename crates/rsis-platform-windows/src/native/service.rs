use std::path::Path;
use std::time::{Duration, Instant};

use rsis_ir::RsisError;
use rsis_ir::types::StartMode;
use rsis_platform::{
    ServiceInstallOutcome, ServiceManager, ServiceSpec, ServiceStartOutcome, ServiceStopOutcome,
};
use windows::Win32::Foundation::{
    ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SERVICE_EXISTS,
    ERROR_SERVICE_MARKED_FOR_DELETE, ERROR_SERVICE_NOT_ACTIVE,
};
use windows::Win32::System::Services::{
    CloseServiceHandle, ControlService, CreateServiceW, DeleteService, ENUM_SERVICE_TYPE,
    OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_HANDLE, SC_MANAGER_CONNECT,
    SC_MANAGER_CREATE_SERVICE, SERVICE_ALL_ACCESS, SERVICE_AUTO_START, SERVICE_CHANGE_CONFIG,
    SERVICE_CONTROL_STOP, SERVICE_DEMAND_START, SERVICE_DISABLED, SERVICE_ERROR,
    SERVICE_ERROR_NORMAL, SERVICE_NO_CHANGE, SERVICE_QUERY_STATUS, SERVICE_START,
    SERVICE_START_TYPE, SERVICE_STATUS, SERVICE_STOP, SERVICE_STOPPED, SERVICE_WIN32_OWN_PROCESS,
    StartServiceW,
};
use windows::core::PCWSTR;

use super::wide::wide;

const DELETE_ACCESS: u32 = 0x0001_0000;

#[derive(Clone, Copy, Debug)]
pub struct WindowsServices;

impl ServiceManager for WindowsServices {
    fn install(&self, spec: &ServiceSpec) -> Result<ServiceInstallOutcome, RsisError> {
        let manager = open_manager(SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE)?;
        let name = wide(&spec.name);
        let display_name = wide(if spec.display_name.trim().is_empty() {
            &spec.name
        } else {
            &spec.display_name
        });
        let image_path = wide(&service_image_path(&spec.binary_path, &spec.arguments));
        let start_type = start_type(spec.start);

        let created = unsafe {
            CreateServiceW(
                manager.raw(),
                PCWSTR(name.as_ptr()),
                PCWSTR(display_name.as_ptr()),
                SERVICE_ALL_ACCESS,
                SERVICE_WIN32_OWN_PROCESS,
                start_type,
                SERVICE_ERROR_NORMAL,
                PCWSTR(image_path.as_ptr()),
                PCWSTR::null(),
                None,
                PCWSTR::null(),
                PCWSTR::null(),
                PCWSTR::null(),
            )
        };

        match created {
            Ok(handle) => {
                drop(ScHandle(handle));
                Ok(ServiceInstallOutcome::Created)
            }
            Err(error) if win32_code(&error) == ERROR_SERVICE_EXISTS.0 => {
                let service = ScHandle::new(
                    unsafe {
                        OpenServiceW(
                            manager.raw(),
                            PCWSTR(name.as_ptr()),
                            SERVICE_CHANGE_CONFIG | SERVICE_QUERY_STATUS,
                        )
                    }
                    .map_err(|error| service_error("open existing service", error))?,
                );
                unsafe {
                    windows::Win32::System::Services::ChangeServiceConfigW(
                        service.raw(),
                        ENUM_SERVICE_TYPE(SERVICE_NO_CHANGE),
                        start_type,
                        SERVICE_ERROR(SERVICE_NO_CHANGE),
                        PCWSTR(image_path.as_ptr()),
                        PCWSTR::null(),
                        None,
                        PCWSTR::null(),
                        PCWSTR::null(),
                        PCWSTR::null(),
                        PCWSTR(display_name.as_ptr()),
                    )
                }
                .map_err(|error| service_error("update service configuration", error))?;
                Ok(ServiceInstallOutcome::Updated)
            }
            Err(error) => Err(service_error("create service", error)),
        }
    }

    fn start(&self, name: &str) -> Result<ServiceStartOutcome, RsisError> {
        let manager = open_manager(SC_MANAGER_CONNECT)?;
        let name = wide(name);
        let service = ScHandle::new(
            unsafe {
                OpenServiceW(
                    manager.raw(),
                    PCWSTR(name.as_ptr()),
                    SERVICE_START | SERVICE_QUERY_STATUS,
                )
            }
            .map_err(|error| service_error("open service", error))?,
        );

        match unsafe { StartServiceW(service.raw(), None) } {
            Ok(()) => Ok(ServiceStartOutcome::Started),
            Err(error) if win32_code(&error) == ERROR_SERVICE_ALREADY_RUNNING.0 => {
                Ok(ServiceStartOutcome::AlreadyRunning)
            }
            Err(error) => Err(service_error("start service", error)),
        }
    }

    fn stop(&self, name: &str) -> Result<ServiceStopOutcome, RsisError> {
        let manager = open_manager(SC_MANAGER_CONNECT)?;
        let name = wide(name);
        let service = ScHandle::new(
            unsafe {
                OpenServiceW(
                    manager.raw(),
                    PCWSTR(name.as_ptr()),
                    SERVICE_STOP | SERVICE_QUERY_STATUS,
                )
            }
            .map_err(|error| service_error("open service", error))?,
        );
        stop_handle(&service)
    }

    fn remove(&self, name: &str) -> Result<(), RsisError> {
        let manager = open_manager(SC_MANAGER_CONNECT)?;
        let name = wide(name);
        let service = match unsafe {
            OpenServiceW(
                manager.raw(),
                PCWSTR(name.as_ptr()),
                SERVICE_STOP | SERVICE_QUERY_STATUS | DELETE_ACCESS,
            )
        } {
            Ok(handle) => ScHandle::new(handle),
            Err(error)
                if matches!(
                    win32_code(&error),
                    code if code == ERROR_SERVICE_DOES_NOT_EXIST.0
                        || code == ERROR_SERVICE_MARKED_FOR_DELETE.0
                ) =>
            {
                return Ok(());
            }
            Err(error) => return Err(service_error("open service for removal", error)),
        };

        let _ = stop_handle(&service)?;
        match unsafe { DeleteService(service.raw()) } {
            Ok(()) => Ok(()),
            Err(error) if win32_code(&error) == ERROR_SERVICE_MARKED_FOR_DELETE.0 => Ok(()),
            Err(error) => Err(service_error("delete service", error)),
        }
    }
}

struct ScHandle(SC_HANDLE);

impl ScHandle {
    fn new(handle: SC_HANDLE) -> Self {
        Self(handle)
    }

    fn raw(&self) -> SC_HANDLE {
        self.0
    }
}

impl Drop for ScHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseServiceHandle(self.0);
            }
        }
    }
}

fn open_manager(access: u32) -> Result<ScHandle, RsisError> {
    unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), access) }
        .map(ScHandle::new)
        .map_err(|error| service_error("open service control manager", error))
}

fn stop_handle(service: &ScHandle) -> Result<ServiceStopOutcome, RsisError> {
    let mut status = SERVICE_STATUS::default();
    unsafe { QueryServiceStatus(service.raw(), &mut status) }
        .map_err(|error| service_error("query service status", error))?;
    if status.dwCurrentState == SERVICE_STOPPED {
        return Ok(ServiceStopOutcome::NotRunning);
    }

    let mut status = SERVICE_STATUS::default();
    match unsafe { ControlService(service.raw(), SERVICE_CONTROL_STOP, &mut status) } {
        Ok(()) => {}
        Err(error) if win32_code(&error) == ERROR_SERVICE_NOT_ACTIVE.0 => {
            return Ok(ServiceStopOutcome::NotRunning);
        }
        Err(error) => return Err(service_error("stop service", error)),
    }

    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let mut status = SERVICE_STATUS::default();
        unsafe { QueryServiceStatus(service.raw(), &mut status) }
            .map_err(|error| service_error("query service status", error))?;
        if status.dwCurrentState == SERVICE_STOPPED {
            return Ok(ServiceStopOutcome::Stopped);
        }
        if Instant::now() >= deadline {
            return Err(RsisError::Execution(
                "timed out waiting for service to stop".to_string(),
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn start_type(mode: StartMode) -> SERVICE_START_TYPE {
    match mode {
        StartMode::Demand => SERVICE_DEMAND_START,
        StartMode::Auto => SERVICE_AUTO_START,
        StartMode::Disabled => SERVICE_DISABLED,
    }
}

fn service_image_path(executable: &Path, arguments: &str) -> String {
    let executable = executable.to_string_lossy();
    let arguments = arguments.trim();
    if arguments.is_empty() {
        format!("\"{executable}\"")
    } else {
        format!("\"{executable}\" {arguments}")
    }
}

fn win32_code(error: &windows::core::Error) -> u32 {
    (error.code().0 as u32) & 0xFFFF
}

fn service_error(context: &str, error: windows::core::Error) -> RsisError {
    let code = win32_code(&error);
    let os_error = std::io::Error::from_raw_os_error(code as i32);
    RsisError::Execution(format!("{context}: {os_error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_path_quotes_executable() {
        let path = Path::new(r"C:\Program Files\Rsis\svc.exe");
        assert_eq!(
            service_image_path(path, ""),
            "\"C:\\Program Files\\Rsis\\svc.exe\""
        );
        assert_eq!(
            service_image_path(path, "--run"),
            "\"C:\\Program Files\\Rsis\\svc.exe\" --run"
        );
    }

    #[test]
    fn start_modes_map_to_scm_values() {
        assert_eq!(start_type(StartMode::Auto), SERVICE_AUTO_START);
        assert_eq!(start_type(StartMode::Demand), SERVICE_DEMAND_START);
        assert_eq!(start_type(StartMode::Disabled), SERVICE_DISABLED);
    }

    #[test]
    fn missing_service_operations_are_clean() {
        let name = format!("RsisMissingService{}", std::process::id());
        assert!(WindowsServices.remove(&name).is_ok());
        assert!(WindowsServices.start(&name).is_err());
        assert!(WindowsServices.stop(&name).is_err());
    }
}
