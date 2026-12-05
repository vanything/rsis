use std::path::PathBuf;

use rsis_ir::RsisError;
use rsis_platform::KnownFolder;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_CommonPrograms, FOLDERID_CommonStartMenu, FOLDERID_CommonStartup, FOLDERID_Desktop,
    FOLDERID_LocalAppData, FOLDERID_ProgramData, FOLDERID_ProgramFiles,
    FOLDERID_ProgramFilesCommon, FOLDERID_ProgramFilesX86, FOLDERID_Programs,
    FOLDERID_RoamingAppData, FOLDERID_StartMenu, FOLDERID_Startup, FOLDERID_System,
    FOLDERID_Windows, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
};

#[derive(Clone, Copy, Debug)]
pub struct WindowsKnownFolders;

fn known_folder_path(guid: windows::core::GUID) -> Result<PathBuf, RsisError> {
    unsafe {
        let path = SHGetKnownFolderPath(&guid, KF_FLAG_DEFAULT, None).map_err(|error| {
            RsisError::Execution(format!("SHGetKnownFolderPath failed: {error}"))
        })?;
        let text = super::wide::from_wide(path.as_wide());
        CoTaskMemFree(Some(path.as_ptr() as *const core::ffi::c_void));
        Ok(PathBuf::from(text))
    }
}

impl rsis_platform::KnownFolders for WindowsKnownFolders {
    fn path(&self, folder: KnownFolder) -> Result<PathBuf, RsisError> {
        match folder {
            KnownFolder::Home => Ok(PathBuf::from(
                std::env::var("USERPROFILE")
                    .map_err(|_| RsisError::Execution("USERPROFILE not set".to_string()))?,
            )),
            KnownFolder::LocalAppData => known_folder_path(FOLDERID_LocalAppData),
            KnownFolder::AppData => known_folder_path(FOLDERID_RoamingAppData),
            KnownFolder::ProgramFiles => known_folder_path(FOLDERID_ProgramFiles),
            KnownFolder::ProgramFilesX86 => known_folder_path(FOLDERID_ProgramFilesX86),
            KnownFolder::ProgramFilesCommon => known_folder_path(FOLDERID_ProgramFilesCommon),
            KnownFolder::CommonAppData => known_folder_path(FOLDERID_ProgramData),
            KnownFolder::Desktop => known_folder_path(FOLDERID_Desktop),
            KnownFolder::StartMenu => known_folder_path(FOLDERID_StartMenu),
            KnownFolder::CommonStartMenu => known_folder_path(FOLDERID_CommonStartMenu),
            KnownFolder::Programs => known_folder_path(FOLDERID_Programs),
            KnownFolder::CommonPrograms => known_folder_path(FOLDERID_CommonPrograms),
            KnownFolder::Startup => known_folder_path(FOLDERID_Startup),
            KnownFolder::CommonStartup => known_folder_path(FOLDERID_CommonStartup),
            KnownFolder::Windows => known_folder_path(FOLDERID_Windows),
            KnownFolder::System => known_folder_path(FOLDERID_System),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsis_platform::KnownFolders as _;

    #[test]
    fn resolves_core_folders() {
        let folders = WindowsKnownFolders;
        let local = folders.path(KnownFolder::LocalAppData).unwrap();
        assert!(local.is_dir());
        let desktop = folders.path(KnownFolder::Desktop).unwrap();
        assert!(desktop.is_dir());
        let program_files = folders.path(KnownFolder::ProgramFiles).unwrap();
        assert!(program_files.is_dir());
        let windows = folders.path(KnownFolder::Windows).unwrap();
        assert!(windows.join("System32").is_dir());
    }
}
