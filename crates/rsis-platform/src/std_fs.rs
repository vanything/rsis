use std::path::{Path, PathBuf};

use rsis_ir::RsisError;

use crate::fs::{FileSystem, FsMetadata};

#[derive(Clone, Copy, Debug, Default)]
pub struct StdFileSystem;

impl StdFileSystem {
    fn io(path: &Path, error: std::io::Error) -> RsisError {
        RsisError::Io(std::io::Error::new(
            error.kind(),
            format!("{}: {error}", path.display()),
        ))
    }
}

impl FileSystem for StdFileSystem {
    fn file_exists(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn dir_exists(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn metadata(&self, path: &Path) -> Result<FsMetadata, RsisError> {
        let metadata = std::fs::metadata(path).map_err(|error| Self::io(path, error))?;
        let modified = metadata
            .modified()
            .map_err(|error| Self::io(path, error))?
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        Ok(FsMetadata {
            size: metadata.len(),
            modified_unix: modified,
        })
    }

    fn create_dir(&self, path: &Path) -> Result<(), RsisError> {
        std::fs::create_dir(path).map_err(|error| Self::io(path, error))
    }

    fn create_dir_all(&self, path: &Path) -> Result<(), RsisError> {
        std::fs::create_dir_all(path).map_err(|error| Self::io(path, error))
    }

    fn remove_dir(&self, path: &Path) -> Result<(), RsisError> {
        std::fs::remove_dir(path).map_err(|error| Self::io(path, error))
    }

    fn remove_dir_all(&self, path: &Path) -> Result<(), RsisError> {
        std::fs::remove_dir_all(path).map_err(|error| Self::io(path, error))
    }

    fn read_dir(&self, path: &Path) -> Result<Vec<PathBuf>, RsisError> {
        let mut entries = Vec::new();
        for entry in std::fs::read_dir(path).map_err(|error| Self::io(path, error))? {
            let entry = entry.map_err(|error| Self::io(path, error))?;
            entries.push(entry.path());
        }
        Ok(entries)
    }

    fn copy_file(&self, source: &Path, target: &Path) -> Result<(), RsisError> {
        std::fs::copy(source, target)
            .map(|_| ())
            .map_err(|error| Self::io(source, error))
    }

    fn move_file(&self, source: &Path, target: &Path) -> Result<(), RsisError> {
        std::fs::rename(source, target).map_err(|error| Self::io(source, error))
    }

    fn delete_file(&self, path: &Path) -> Result<(), RsisError> {
        std::fs::remove_file(path).map_err(|error| Self::io(path, error))
    }

    fn is_reparse_point(&self, path: &Path) -> Result<bool, RsisError> {
        let metadata = std::fs::symlink_metadata(path).map_err(|error| Self::io(path, error))?;
        Ok(metadata.file_type().is_symlink())
    }

    fn schedule_reboot_delete(&self, _path: &Path) -> Result<(), RsisError> {
        Err(RsisError::UnsupportedPlatform(
            "reboot file scheduling is not available on this platform".to_string(),
        ))
    }

    fn schedule_reboot_replace(&self, _source: &Path, _target: &Path) -> Result<(), RsisError> {
        Err(RsisError::UnsupportedPlatform(
            "reboot file scheduling is not available on this platform".to_string(),
        ))
    }

    fn set_file_timestamp(&self, path: &Path, modified_unix: u64) -> Result<(), RsisError> {
        let modified = std::time::UNIX_EPOCH + std::time::Duration::from_secs(modified_unix);
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .map_err(|error| Self::io(path, error))?;
        file.set_times(std::fs::FileTimes::new().set_modified(modified))
            .map_err(|error| Self::io(path, error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manages_directories_and_files() {
        let root = std::env::temp_dir().join("rsis-platform-stdfs-test");
        let _ = std::fs::remove_dir_all(&root);
        let fs = StdFileSystem;
        fs.create_dir_all(&root).unwrap();
        assert!(fs.dir_exists(&root));
        let file = root.join("a.txt");
        std::fs::write(&file, "hello").unwrap();
        assert!(fs.file_exists(&file));
        let metadata = fs.metadata(&file).unwrap();
        assert_eq!(metadata.size, 5);
        let copy = root.join("b.txt");
        fs.copy_file(&file, &copy).unwrap();
        assert!(fs.file_exists(&copy));
        fs.delete_file(&copy).unwrap();
        assert!(!fs.file_exists(&copy));
        fs.remove_dir_all(&root).unwrap();
        assert!(!fs.dir_exists(&root));
    }
}
