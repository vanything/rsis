use std::path::Path;

use rsis_ir::RsisError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FsMetadata {
    pub size: u64,
    pub modified_unix: u64,
}

pub trait FileSystem {
    fn file_exists(&self, path: &Path) -> bool;

    fn dir_exists(&self, path: &Path) -> bool;

    fn metadata(&self, path: &Path) -> Result<FsMetadata, RsisError>;

    fn create_dir(&self, path: &Path) -> Result<(), RsisError>;

    fn create_dir_all(&self, path: &Path) -> Result<(), RsisError>;

    fn remove_dir(&self, path: &Path) -> Result<(), RsisError>;

    fn remove_dir_all(&self, path: &Path) -> Result<(), RsisError>;

    fn read_dir(&self, path: &Path) -> Result<Vec<std::path::PathBuf>, RsisError>;

    fn copy_file(&self, source: &Path, target: &Path) -> Result<(), RsisError>;

    fn move_file(&self, source: &Path, target: &Path) -> Result<(), RsisError>;

    fn delete_file(&self, path: &Path) -> Result<(), RsisError>;

    fn is_reparse_point(&self, path: &Path) -> Result<bool, RsisError>;

    fn schedule_reboot_delete(&self, path: &Path) -> Result<(), RsisError>;

    fn schedule_reboot_replace(&self, source: &Path, target: &Path) -> Result<(), RsisError>;

    fn set_file_timestamp(&self, path: &Path, modified_unix: u64) -> Result<(), RsisError>;
}
