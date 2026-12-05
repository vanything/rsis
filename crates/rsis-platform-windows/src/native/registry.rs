use std::sync::atomic::{AtomicU8, Ordering};

use rsis_ir::RsisError;
use rsis_ir::types::{RegistryRoot, RegistryView};
use rsis_platform::registry::RegistryData;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_CONFIG, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
    HKEY_USERS, KEY_ENUMERATE_SUB_KEYS, KEY_QUERY_VALUE, KEY_READ, KEY_SET_VALUE, KEY_WRITE,
    REG_DWORD, REG_EXPAND_SZ, REG_MULTI_SZ, REG_OPTION_NON_VOLATILE, REG_QWORD, REG_SAM_FLAGS,
    REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteKeyExW, RegDeleteValueW,
    RegEnumKeyExW, RegOpenKeyExW, RegQueryInfoKeyW, RegQueryValueExW, RegSetValueExW,
};

use windows::Win32::System::Registry::{KEY_WOW64_32KEY, KEY_WOW64_64KEY};

use super::wide::{from_wide, wide};

#[derive(Debug)]
pub struct WindowsRegistry {
    view: AtomicU8,
}

impl WindowsRegistry {
    pub const fn new() -> Self {
        Self {
            view: AtomicU8::new(0),
        }
    }

    fn view(&self) -> RegistryView {
        match self.view.load(Ordering::Relaxed) {
            1 => RegistryView::X86,
            2 => RegistryView::X64,
            _ => RegistryView::Native,
        }
    }
}

impl Default for WindowsRegistry {
    fn default() -> Self {
        Self::new()
    }
}

fn view_bits(view: RegistryView) -> u32 {
    match view {
        RegistryView::Native => 0,
        RegistryView::X86 => KEY_WOW64_32KEY.0,
        RegistryView::X64 => KEY_WOW64_64KEY.0,
    }
}

const ERROR_SUCCESS_CODE: u32 = 0;

fn root_handle(root: RegistryRoot) -> HKEY {
    match root {
        RegistryRoot::Hkcu => HKEY_CURRENT_USER,
        RegistryRoot::Hklm => HKEY_LOCAL_MACHINE,
        RegistryRoot::Hkcr => HKEY_CLASSES_ROOT,
        RegistryRoot::Hku => HKEY_USERS,
        RegistryRoot::Hkcc => HKEY_CURRENT_CONFIG,
    }
}

fn error(context: &str, code: u32) -> RsisError {
    let error = std::io::Error::from_raw_os_error(code as i32);
    RsisError::Execution(format!("{context}: {error}"))
}

struct KeyHandle(HKEY);

impl KeyHandle {
    fn open(
        root: RegistryRoot,
        key: &str,
        access: REG_SAM_FLAGS,
        view: RegistryView,
    ) -> Result<KeyHandle, RsisError> {
        let context = format!("open registry {}\\{}", root.as_str(), key);
        unsafe {
            let mut handle = HKEY::default();
            let result = RegOpenKeyExW(
                root_handle(root),
                windows::core::PCWSTR(wide(&key.replace('/', "\\")).as_ptr()),
                None,
                REG_SAM_FLAGS(access.0 | view_bits(view)),
                &mut handle,
            );
            if result.0 == ERROR_SUCCESS_CODE {
                Ok(KeyHandle(handle))
            } else if result.0 == ERROR_FILE_NOT_FOUND.0 {
                Err(RsisError::Execution(format!("{context}: key not found")))
            } else {
                Err(error(&context, result.0))
            }
        }
    }

    fn create(root: RegistryRoot, key: &str, view: RegistryView) -> Result<KeyHandle, RsisError> {
        let context = format!("create registry {}\\{}", root.as_str(), key);
        unsafe {
            let mut handle = HKEY::default();
            let result = RegCreateKeyExW(
                root_handle(root),
                windows::core::PCWSTR(wide(&key.replace('/', "\\")).as_ptr()),
                None,
                None,
                REG_OPTION_NON_VOLATILE,
                REG_SAM_FLAGS((KEY_WRITE | KEY_QUERY_VALUE).0 | view_bits(view)),
                None,
                &mut handle,
                None,
            );
            if result.0 == ERROR_SUCCESS_CODE {
                Ok(KeyHandle(handle))
            } else {
                Err(error(&context, result.0))
            }
        }
    }
}

impl Drop for KeyHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

impl rsis_platform::Registry for WindowsRegistry {
    fn key_exists(&self, root: RegistryRoot, key: &str) -> Result<bool, RsisError> {
        Ok(KeyHandle::open(root, key, KEY_READ, self.view()).is_ok())
    }

    fn read(
        &self,
        root: RegistryRoot,
        key: &str,
        name: &str,
    ) -> Result<Option<RegistryData>, RsisError> {
        let handle = match KeyHandle::open(root, key, KEY_READ | KEY_QUERY_VALUE, self.view()) {
            Ok(handle) => handle,
            Err(error) if error.to_string().contains("key not found") => return Ok(None),
            Err(error) => return Err(error),
        };
        let context = format!("read {}\\{}\\{}", root.as_str(), key, name);
        let name_wide = wide(name);
        unsafe {
            let mut value_type = REG_VALUE_TYPE(0);
            let mut size: u32 = 16;
            let mut buffer: Vec<u8> = Vec::new();
            loop {
                buffer.resize(size as usize, 0);
                let result = RegQueryValueExW(
                    handle.0,
                    windows::core::PCWSTR(name_wide.as_ptr()),
                    None,
                    Some(&mut value_type),
                    Some(buffer.as_mut_ptr()),
                    Some(&mut size),
                );
                if result.0 == ERROR_SUCCESS_CODE {
                    break;
                }
                if result.0 == ERROR_MORE_DATA.0 {
                    size = size.max(16) + 256;
                    continue;
                }
                if result.0 == ERROR_FILE_NOT_FOUND.0 {
                    return Ok(None);
                }
                return Err(error(&context, result.0));
            }
            let used = size as usize;
            let data = convert_from_registry(value_type, &buffer[..used]);
            Ok(Some(data))
        }
    }

    fn write(
        &self,
        root: RegistryRoot,
        key: &str,
        name: &str,
        data: &RegistryData,
    ) -> Result<(), RsisError> {
        let handle = KeyHandle::create(root, key, self.view())?;
        let context = format!("write {}\\{}\\{}", root.as_str(), key, name);
        let (value_type, bytes) = convert_to_registry(data);
        unsafe {
            let result = RegSetValueExW(
                handle.0,
                windows::core::PCWSTR(wide(name).as_ptr()),
                None,
                value_type,
                Some(bytes.as_slice()),
            );
            if result.0 == ERROR_SUCCESS_CODE {
                Ok(())
            } else {
                Err(error(&context, result.0))
            }
        }
    }

    fn delete_value(&self, root: RegistryRoot, key: &str, name: &str) -> Result<(), RsisError> {
        let handle = KeyHandle::open(root, key, KEY_SET_VALUE | KEY_QUERY_VALUE, self.view())?;
        let context = format!("delete value {}\\{}\\{}", root.as_str(), key, name);
        unsafe {
            let result = RegDeleteValueW(handle.0, windows::core::PCWSTR(wide(name).as_ptr()));
            if result.0 == ERROR_SUCCESS_CODE {
                Ok(())
            } else {
                Err(error(&context, result.0))
            }
        }
    }

    fn delete_key(&self, root: RegistryRoot, key: &str) -> Result<(), RsisError> {
        let context = format!("delete key {}\\{}", root.as_str(), key);
        unsafe {
            let result = RegDeleteKeyExW(
                root_handle(root),
                windows::core::PCWSTR(wide(&key.replace('/', "\\")).as_ptr()),
                (KEY_WRITE | KEY_ENUMERATE_SUB_KEYS).0 | view_bits(self.view()),
                None,
            );
            if result.0 == ERROR_SUCCESS_CODE {
                Ok(())
            } else {
                Err(error(&context, result.0))
            }
        }
    }

    fn subkeys(&self, root: RegistryRoot, key: &str) -> Result<Vec<String>, RsisError> {
        let handle = KeyHandle::open(root, key, KEY_READ | KEY_ENUMERATE_SUB_KEYS, self.view())?;
        let mut names = Vec::new();
        unsafe {
            let mut sub_keys: u32 = 0;
            let mut max_name_len: u32 = 0;
            let result = RegQueryInfoKeyW(
                handle.0,
                None,
                None,
                None,
                Some(&mut sub_keys),
                Some(&mut max_name_len),
                None,
                None,
                None,
                None,
                None,
                None,
            );
            if result.0 != ERROR_SUCCESS_CODE {
                return Err(error("query key info", result.0));
            }
            for index in 0..sub_keys {
                let mut name_buffer = vec![0u16; max_name_len as usize + 2];
                let mut name_len = name_buffer.len() as u32;
                let result = RegEnumKeyExW(
                    handle.0,
                    index,
                    Some(windows::core::PWSTR(name_buffer.as_mut_ptr())),
                    &mut name_len,
                    None,
                    None,
                    None,
                    None,
                );
                if result.is_ok() {
                    names.push(from_wide(&name_buffer[..name_len as usize]));
                }
            }
        }
        Ok(names)
    }
}

fn convert_to_registry(data: &RegistryData) -> (REG_VALUE_TYPE, Vec<u8>) {
    match data {
        RegistryData::Str(value) => (
            REG_SZ,
            wide(value)
                .iter()
                .flat_map(|char| char.to_le_bytes())
                .collect(),
        ),
        RegistryData::ExpandStr(value) => (
            REG_EXPAND_SZ,
            wide(value)
                .iter()
                .flat_map(|char| char.to_le_bytes())
                .collect(),
        ),
        RegistryData::Dword(value) => (REG_DWORD, value.to_le_bytes().to_vec()),
        RegistryData::Qword(value) => (REG_QWORD, value.to_le_bytes().to_vec()),
        RegistryData::MultiStr(values) => {
            let mut bytes: Vec<u8> = Vec::new();
            for value in values {
                for char in wide(value) {
                    bytes.extend(char.to_le_bytes());
                }
            }
            bytes.extend(0u16.to_le_bytes());
            (REG_MULTI_SZ, bytes)
        }
    }
}

fn convert_from_registry(value_type: REG_VALUE_TYPE, bytes: &[u8]) -> RegistryData {
    fn decode_string(bytes: &[u8]) -> String {
        let units: Vec<u16> = bytes
            .chunks(2)
            .map(|chunk| {
                u16::from_le_bytes([*chunk.first().unwrap_or(&0), *chunk.get(1).unwrap_or(&0)])
            })
            .collect();
        from_wide(&units)
    }
    match value_type {
        REG_SZ => RegistryData::Str(decode_string(bytes)),
        REG_EXPAND_SZ => RegistryData::ExpandStr(decode_string(bytes)),
        REG_DWORD => {
            RegistryData::Dword(u32::from_le_bytes(bytes.try_into().unwrap_or([0, 0, 0, 0])))
        }
        REG_QWORD => RegistryData::Qword(u64::from_le_bytes(bytes.try_into().unwrap_or([0; 8]))),
        REG_MULTI_SZ => {
            let units: Vec<u16> = bytes
                .chunks(2)
                .map(|chunk| {
                    u16::from_le_bytes([*chunk.first().unwrap_or(&0), *chunk.get(1).unwrap_or(&0)])
                })
                .collect();
            let mut values = Vec::new();
            let mut current = Vec::new();
            for unit in units {
                if unit == 0 {
                    if current.is_empty() {
                        break;
                    }
                    values.push(String::from_utf16_lossy(&current));
                    current.clear();
                } else {
                    current.push(unit);
                }
            }
            RegistryData::MultiStr(values)
        }
        _ => RegistryData::Str(String::from_utf8_lossy(bytes).to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsis_platform::Registry as _;

    const TEST_KEY: &str = r"Software\RsisTest\Registry";

    fn cleanup() {
        let registry = WindowsRegistry::new();
        let _ = registry.delete_value(RegistryRoot::Hkcu, TEST_KEY, "Str");
        let _ = registry.delete_value(RegistryRoot::Hkcu, TEST_KEY, "Dword");
        let _ = registry.delete_value(RegistryRoot::Hkcu, TEST_KEY, "Multi");
        let _ = registry.delete_key(RegistryRoot::Hkcu, TEST_KEY);
        let _ = registry.delete_key(RegistryRoot::Hkcu, r"Software\RsisTest");
    }

    #[test]
    fn round_trips_all_value_kinds() {
        cleanup();
        let registry = WindowsRegistry::new();
        registry
            .write(
                RegistryRoot::Hkcu,
                TEST_KEY,
                "Str",
                &RegistryData::Str("hello".to_string()),
            )
            .unwrap();
        registry
            .write(
                RegistryRoot::Hkcu,
                TEST_KEY,
                "Dword",
                &RegistryData::Dword(0xDEAD_BEEF),
            )
            .unwrap();
        registry
            .write(
                RegistryRoot::Hkcu,
                TEST_KEY,
                "Multi",
                &RegistryData::MultiStr(vec!["a".to_string(), "b".to_string()]),
            )
            .unwrap();

        assert_eq!(
            registry.read(RegistryRoot::Hkcu, TEST_KEY, "Str").unwrap(),
            Some(RegistryData::Str("hello".to_string()))
        );
        assert_eq!(
            registry
                .read(RegistryRoot::Hkcu, TEST_KEY, "Dword")
                .unwrap(),
            Some(RegistryData::Dword(0xDEAD_BEEF))
        );
        assert_eq!(
            registry
                .read(RegistryRoot::Hkcu, TEST_KEY, "Multi")
                .unwrap(),
            Some(RegistryData::MultiStr(vec![
                "a".to_string(),
                "b".to_string()
            ]))
        );

        registry
            .delete_value(RegistryRoot::Hkcu, TEST_KEY, "Str")
            .unwrap();
        assert_eq!(
            registry.read(RegistryRoot::Hkcu, TEST_KEY, "Str").unwrap(),
            None
        );
        registry.delete_key(RegistryRoot::Hkcu, TEST_KEY).unwrap();
        assert!(!registry.key_exists(RegistryRoot::Hkcu, TEST_KEY).unwrap());
        cleanup();
    }

    #[test]
    fn missing_reads_return_none() {
        let registry = WindowsRegistry::new();
        assert_eq!(
            registry
                .read(RegistryRoot::Hkcu, r"Software\RsisTest\Missing", "x")
                .unwrap(),
            None
        );
    }
}
