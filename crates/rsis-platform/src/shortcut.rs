use std::path::Path;

use rsis_ir::RsisError;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutData {
    pub description: String,
    pub target: std::path::PathBuf,
    pub arguments: String,
    pub working_dir: Option<std::path::PathBuf>,
    pub icon: Option<String>,
}

pub trait ShortcutManager {
    fn create(&self, path: &Path, data: &ShortcutData) -> Result<(), RsisError>;

    fn delete(&self, path: &Path) -> Result<(), RsisError>;
}
