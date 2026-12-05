use std::path::Path;

use rsis_ir::RsisError;
use rsis_platform::FileSystem;
use rsis_platform::std_fs::StdFileSystem;
use windows::Win32::Foundation::{CloseHandle, FILETIME};
use windows::Win32::Storage::FileSystem::{
    CopyFileW, CreateFileW, DeleteFileW, FILE_ATTRIBUTE_ARCHIVE, FILE_ATTRIBUTE_NORMAL,
    FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAGS_AND_ATTRIBUTES,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_WRITE_ATTRIBUTES,
    GetFileAttributesW, INVALID_FILE_ATTRIBUTES, MOVEFILE_COPY_ALLOWED,
    MOVEFILE_DELAY_UNTIL_REBOOT, MOVEFILE_REPLACE_EXISTING, MoveFileExW, OPEN_EXISTING,
    SetFileAttributesW, SetFileTime,
};

use super::wide::{wide, wide_path};

#[derive(Clone, Copy, Debug)]
pub struct WindowsFs;

impl WindowsFs {
    fn win32(path: &Path, error: windows::core::Error) -> RsisError {
        RsisError::Execution(format!("{}: {error}", path.display()))
    }
}

impl FileSystem for WindowsFs {
    fn file_exists(&self, path: &Path) -> bool {
        StdFileSystem.file_exists(path)
    }

    fn dir_exists(&self, path: &Path) -> bool {
        StdFileSystem.dir_exists(path)
    }

    fn metadata(&self, path: &Path) -> Result<rsis_platform::FsMetadata, RsisError> {
        StdFileSystem.metadata(path)
    }

    fn create_dir(&self, path: &Path) -> Result<(), RsisError> {
        StdFileSystem.create_dir(path)
    }

    fn create_dir_all(&self, path: &Path) -> Result<(), RsisError> {
        StdFileSystem.create_dir_all(path)
    }

    fn remove_dir(&self, path: &Path) -> Result<(), RsisError> {
        StdFileSystem.remove_dir(path)
    }

    fn remove_dir_all(&self, path: &Path) -> Result<(), RsisError> {
        StdFileSystem.remove_dir_all(path)
    }

    fn read_dir(&self, path: &Path) -> Result<Vec<std::path::PathBuf>, RsisError> {
        StdFileSystem.read_dir(path)
    }

    fn copy_file(&self, source: &Path, target: &Path) -> Result<(), RsisError> {
        unsafe {
            CopyFileW(
                windows::core::PCWSTR(wide_path(source).as_ptr()),
                windows::core::PCWSTR(wide_path(target).as_ptr()),
                false,
            )
            .map_err(|error| Self::win32(source, error))
        }
    }

    fn move_file(&self, source: &Path, target: &Path) -> Result<(), RsisError> {
        clear_readonly(target);
        unsafe {
            MoveFileExW(
                windows::core::PCWSTR(wide_path(source).as_ptr()),
                windows::core::PCWSTR(wide_path(target).as_ptr()),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_COPY_ALLOWED,
            )
            .map_err(|error| Self::win32(source, error))
        }
    }

    fn delete_file(&self, path: &Path) -> Result<(), RsisError> {
        clear_readonly(path);
        unsafe {
            DeleteFileW(windows::core::PCWSTR(wide_path(path).as_ptr()))
                .map_err(|error| Self::win32(path, error))
        }
    }

    fn is_reparse_point(&self, path: &Path) -> Result<bool, RsisError> {
        unsafe {
            let attributes = GetFileAttributesW(windows::core::PCWSTR(
                wide(&path.to_string_lossy()).as_ptr(),
            ));
            if attributes == INVALID_FILE_ATTRIBUTES {
                return Ok(false);
            }
            Ok((attributes & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0)
        }
    }

    fn schedule_reboot_delete(&self, path: &Path) -> Result<(), RsisError> {
        unsafe {
            MoveFileExW(
                windows::core::PCWSTR(wide_path(path).as_ptr()),
                windows::core::PCWSTR::null(),
                MOVEFILE_DELAY_UNTIL_REBOOT,
            )
            .map_err(|error| Self::win32(path, error))
        }
    }

    fn set_file_timestamp(&self, path: &Path, modified_unix: u64) -> Result<(), RsisError> {
        let filetime = unix_to_filetime(modified_unix);
        let handle = unsafe {
            CreateFileW(
                windows::core::PCWSTR(wide_path(path).as_ptr()),
                FILE_WRITE_ATTRIBUTES.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
        }
        .map_err(|error| Self::win32(path, error))?;
        let result = unsafe { SetFileTime(handle, None, None, Some(&filetime)) };
        unsafe {
            let _ = CloseHandle(handle);
        }
        result.map_err(|error| Self::win32(path, error))
    }

    fn schedule_reboot_replace(&self, source: &Path, target: &Path) -> Result<(), RsisError> {
        unsafe {
            MoveFileExW(
                windows::core::PCWSTR(wide_path(source).as_ptr()),
                windows::core::PCWSTR(wide_path(target).as_ptr()),
                MOVEFILE_DELAY_UNTIL_REBOOT | MOVEFILE_REPLACE_EXISTING,
            )
            .map_err(|error| Self::win32(source, error))
        }
    }
}

fn clear_readonly(path: &Path) {
    unsafe {
        let attributes = GetFileAttributesW(windows::core::PCWSTR(
            wide(&path.to_string_lossy()).as_ptr(),
        ));
        if attributes != INVALID_FILE_ATTRIBUTES && (attributes & FILE_ATTRIBUTE_READONLY.0) != 0 {
            let writable = attributes & !FILE_ATTRIBUTE_READONLY.0;
            let writable = if writable == 0 {
                FILE_ATTRIBUTE_NORMAL.0 | FILE_ATTRIBUTE_ARCHIVE.0
            } else {
                writable
            };
            let _ = SetFileAttributesW(
                windows::core::PCWSTR(wide(&path.to_string_lossy()).as_ptr()),
                FILE_FLAGS_AND_ATTRIBUTES(writable),
            );
        }
    }
}

fn unix_to_filetime(modified_unix: u64) -> FILETIME {
    const WINDOWS_EPOCH_OFFSET_SECS: u64 = 11_644_473_600;
    let hundred_nanos = (modified_unix + WINDOWS_EPOCH_OFFSET_SECS).saturating_mul(10_000_000);
    FILETIME {
        dwLowDateTime: (hundred_nanos & 0xFFFF_FFFF) as u32,
        dwHighDateTime: (hundred_nanos >> 32) as u32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_files_preserving_metadata() {
        let root = std::env::temp_dir().join("rsis-win-fs-test");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let source = root.join("a.txt");
        std::fs::write(&source, "content").unwrap();
        let target = root.join("b.txt");
        let fs = WindowsFs;
        fs.copy_file(&source, &target).unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "content");
        let moved = root.join("c.txt");
        fs.move_file(&target, &moved).unwrap();
        assert!(!target.exists());
        assert!(moved.exists());
        fs.delete_file(&moved).unwrap();
        assert!(!moved.exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
