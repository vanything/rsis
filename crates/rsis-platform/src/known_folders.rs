use std::path::PathBuf;

use rsis_ir::RsisError;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KnownFolder {
    Home,
    LocalAppData,
    AppData,
    ProgramFiles,
    ProgramFilesX86,
    ProgramFilesCommon,
    CommonAppData,
    Desktop,
    StartMenu,
    CommonStartMenu,
    Programs,
    CommonPrograms,
    Startup,
    CommonStartup,
    Windows,
    System,
}

impl KnownFolder {
    pub fn from_template_name(name: &str) -> Option<KnownFolder> {
        Some(match name {
            "home" => KnownFolder::Home,
            "local_app_data" => KnownFolder::LocalAppData,
            "app_data" => KnownFolder::AppData,
            "program_files" => KnownFolder::ProgramFiles,
            "program_files_x86" => KnownFolder::ProgramFilesX86,
            "program_files_common" => KnownFolder::ProgramFilesCommon,
            "common_app_data" => KnownFolder::CommonAppData,
            "desktop" => KnownFolder::Desktop,
            "start_menu" => KnownFolder::StartMenu,
            "common_start_menu" => KnownFolder::CommonStartMenu,
            "programs" => KnownFolder::Programs,
            "common_programs" => KnownFolder::CommonPrograms,
            "startup" => KnownFolder::Startup,
            "common_startup" => KnownFolder::CommonStartup,
            "windows" => KnownFolder::Windows,
            "system" => KnownFolder::System,
            _ => return None,
        })
    }

    pub fn template_name(&self) -> &'static str {
        match self {
            KnownFolder::Home => "home",
            KnownFolder::LocalAppData => "local_app_data",
            KnownFolder::AppData => "app_data",
            KnownFolder::ProgramFiles => "program_files",
            KnownFolder::ProgramFilesX86 => "program_files_x86",
            KnownFolder::ProgramFilesCommon => "program_files_common",
            KnownFolder::CommonAppData => "common_app_data",
            KnownFolder::Desktop => "desktop",
            KnownFolder::StartMenu => "start_menu",
            KnownFolder::CommonStartMenu => "common_start_menu",
            KnownFolder::Programs => "programs",
            KnownFolder::CommonPrograms => "common_programs",
            KnownFolder::Startup => "startup",
            KnownFolder::CommonStartup => "common_startup",
            KnownFolder::Windows => "windows",
            KnownFolder::System => "system",
        }
    }
}

pub trait KnownFolders {
    fn path(&self, folder: KnownFolder) -> Result<PathBuf, RsisError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_template_names() {
        assert_eq!(
            KnownFolder::from_template_name("local_app_data"),
            Some(KnownFolder::LocalAppData)
        );
        assert_eq!(KnownFolder::from_template_name("install_dir"), None);
        assert_eq!(
            KnownFolder::CommonPrograms.template_name(),
            "common_programs"
        );
    }
}
