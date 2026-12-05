use rsis_ir::RsisError;
use rsis_ir::types::{RegistryRoot, Scope};
use rsis_platform::Registry;
use rsis_platform::registry::RegistryData;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
};

use super::registry::WindowsRegistry;
use super::wide::wide;

#[derive(Clone, Copy, Debug)]
pub struct WindowsEnvironment;

const USER_ENV_KEY: &str = "Environment";
const MACHINE_ENV_KEY: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";

fn env_location(scope: Scope) -> (RegistryRoot, &'static str) {
    match scope {
        Scope::User => (RegistryRoot::Hkcu, USER_ENV_KEY),
        Scope::Machine => (RegistryRoot::Hklm, MACHINE_ENV_KEY),
    }
}

impl rsis_platform::Environment for WindowsEnvironment {
    fn read(&self, scope: Scope, name: &str) -> Result<Option<String>, RsisError> {
        let (root, key) = env_location(scope);
        let registry = WindowsRegistry::new();
        let data = registry.read(root, key, name)?;
        Ok(data.map(|data| data.as_string()))
    }

    fn write(&self, scope: Scope, name: &str, value: &str) -> Result<(), RsisError> {
        let (root, key) = env_location(scope);
        let registry = WindowsRegistry::new();
        let data = if name.eq_ignore_ascii_case("PATH") {
            RegistryData::ExpandStr(value.to_string())
        } else {
            RegistryData::Str(value.to_string())
        };
        registry.write(root, key, name, &data)
    }

    fn delete(&self, scope: Scope, name: &str) -> Result<(), RsisError> {
        let (root, key) = env_location(scope);
        let registry = WindowsRegistry::new();
        registry.delete_value(root, key, name)
    }

    fn broadcast_change(&self) -> Result<(), RsisError> {
        unsafe {
            let _ = SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                WPARAM(0),
                LPARAM(wide("Environment").as_ptr() as isize),
                SMTO_ABORTIFHUNG,
                5000,
                None,
            );
        }
        Ok(())
    }
}
