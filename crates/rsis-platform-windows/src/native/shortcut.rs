use std::path::Path;

use rsis_ir::RsisError;
use rsis_platform::ShortcutData;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize, IPersistFile,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::core::Interface;

use super::wide::wide;

#[derive(Clone, Copy, Debug)]
pub struct WindowsShortcuts;

impl rsis_platform::ShortcutManager for WindowsShortcuts {
    fn create(&self, path: &Path, data: &ShortcutData) -> Result<(), RsisError> {
        unsafe {
            let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            if init.is_err() {
                return Err(RsisError::Execution(format!(
                    "CoInitializeEx failed: {init:?}"
                )));
            }
            let result = (|| -> Result<(), RsisError> {
                let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
                    .map_err(|error| {
                        RsisError::Execution(format!("CoCreateInstance failed: {error}"))
                    })?;
                link.SetPath(&windows::core::HSTRING::from(native_path(&data.target)))
                    .map_err(map_com("SetPath"))?;
                if !data.arguments.is_empty() {
                    link.SetArguments(&windows::core::HSTRING::from(data.arguments.as_str()))
                        .map_err(map_com("SetArguments"))?;
                }
                if !data.description.is_empty() {
                    link.SetDescription(&windows::core::HSTRING::from(data.description.as_str()))
                        .map_err(map_com("SetDescription"))?;
                }
                if let Some(working_dir) = &data.working_dir {
                    link.SetWorkingDirectory(&windows::core::HSTRING::from(native_path(
                        working_dir,
                    )))
                    .map_err(map_com("SetWorkingDirectory"))?;
                }
                if let Some(icon) = &data.icon {
                    let (icon_path, icon_index) = parse_icon(icon);
                    link.SetIconLocation(
                        &windows::core::HSTRING::from(native_path(Path::new(&icon_path))),
                        icon_index,
                    )
                    .map_err(map_com("SetIconLocation"))?;
                }
                let persist: IPersistFile =
                    link.cast().map_err(|error: windows::core::Error| {
                        RsisError::Execution(format!("query IPersistFile failed: {error}"))
                    })?;
                persist
                    .Save(
                        windows::core::PCWSTR(wide(&native_path(path)).as_ptr()),
                        false,
                    )
                    .map_err(map_com("Save"))
            })();
            CoUninitialize();
            result
        }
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

fn map_com(operation: &'static str) -> impl Fn(windows::core::Error) -> RsisError {
    move |error| RsisError::Execution(format!("shortcut {operation} failed: {error}"))
}

fn native_path(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\\")
}

fn parse_icon(icon: &str) -> (String, i32) {
    match icon.rsplit_once(',') {
        Some((path, index)) => (path.to_string(), index.trim().parse::<i32>().unwrap_or(0)),
        None => (icon.to_string(), 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsis_platform::ShortcutManager as _;

    #[test]
    fn normalizes_forward_slashes_for_shell_links() {
        assert_eq!(
            native_path(Path::new(r"C:/Apps/MyApp/MyApp.exe")),
            r"C:\Apps\MyApp\MyApp.exe"
        );
    }

    #[test]
    fn creates_and_deletes_shortcut() {
        let root = std::env::temp_dir().join("rsis-win-shortcut-test");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let shortcut_path = root.join("test.lnk");
        let data = ShortcutData {
            description: "RSIS test".to_string(),
            target: r"C:\Windows\System32\notepad.exe".into(),
            arguments: "".to_string(),
            working_dir: None,
            icon: Some(r"C:\Windows\System32\notepad.exe,0".to_string()),
        };
        WindowsShortcuts.create(&shortcut_path, &data).unwrap();
        assert!(shortcut_path.is_file());
        assert!(std::fs::metadata(&shortcut_path).unwrap().len() > 100);
        WindowsShortcuts.delete(&shortcut_path).unwrap();
        assert!(!shortcut_path.exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
