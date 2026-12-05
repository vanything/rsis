use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use rsis_ir::RsisError;
use rsis_platform::DllRegistration;

const IMAGE_FILE_MACHINE_I386: u16 = 0x014c;
const IMAGE_FILE_MACHINE_AMD64: u16 = 0x8664;
const IMAGE_FILE_MACHINE_ARM64: u16 = 0xaa64;

#[derive(Clone, Copy, Debug)]
pub struct WindowsDllRegistration;

impl DllRegistration for WindowsDllRegistration {
    fn register(&self, path: &Path) -> Result<(), RsisError> {
        run_regsvr32(path, false)
    }

    fn unregister(&self, path: &Path) -> Result<(), RsisError> {
        run_regsvr32(path, true)
    }
}

fn run_regsvr32(path: &Path, unregister: bool) -> Result<(), RsisError> {
    let machine = pe_machine(path)?;
    let regsvr32 = regsvr32_path(machine)?;
    let mut command = Command::new(&regsvr32);
    command.arg("/s");
    if unregister {
        command.arg("/u");
    }
    command.arg(path);
    let mut child = command.spawn().map_err(|error| {
        RsisError::Execution(format!("failed to start '{}': {error}", regsvr32.display()))
    })?;
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => {
                return Err(RsisError::Execution(format!(
                    "regsvr32 {} '{}' exited with {status}",
                    if unregister { "unregister" } else { "register" },
                    path.display()
                )));
            }
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(RsisError::Execution(format!(
                    "regsvr32 timed out for '{}'",
                    path.display()
                )));
            }
            Err(error) => {
                return Err(RsisError::Execution(format!(
                    "waiting for regsvr32 failed: {error}"
                )));
            }
        }
    }
}

fn regsvr32_path(machine: u16) -> Result<PathBuf, RsisError> {
    let root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let directory = match machine {
        IMAGE_FILE_MACHINE_I386 => {
            let wow64 = root.join("SysWOW64");
            if wow64.is_dir() {
                wow64
            } else {
                root.join("System32")
            }
        }
        IMAGE_FILE_MACHINE_AMD64 | IMAGE_FILE_MACHINE_ARM64 => root.join("System32"),
        other => {
            return Err(RsisError::Execution(format!(
                "unsupported DLL machine type 0x{other:04x}"
            )));
        }
    };
    let regsvr32 = directory.join("regsvr32.exe");
    if !regsvr32.is_file() {
        return Err(RsisError::Execution(format!(
            "regsvr32 not found at '{}'",
            regsvr32.display()
        )));
    }
    Ok(regsvr32)
}

fn pe_machine(path: &Path) -> Result<u16, RsisError> {
    let mut file = File::open(path).map_err(|error| {
        RsisError::Execution(format!("cannot open DLL '{}': {error}", path.display()))
    })?;
    let mut dos_header = [0u8; 64];
    file.read_exact(&mut dos_header)
        .map_err(|error| RsisError::Execution(format!("invalid DLL header: {error}")))?;
    if &dos_header[0..2] != b"MZ" {
        return Err(RsisError::Execution(format!(
            "'{}' is not a PE file",
            path.display()
        )));
    }
    let pe_offset = u32::from_le_bytes([
        dos_header[0x3c],
        dos_header[0x3d],
        dos_header[0x3e],
        dos_header[0x3f],
    ]) as u64;
    file.seek(SeekFrom::Start(pe_offset))?;
    let mut pe_header = [0u8; 6];
    file.read_exact(&mut pe_header)
        .map_err(|error| RsisError::Execution(format!("invalid PE header: {error}")))?;
    if &pe_header[0..4] != b"PE\0\0" {
        return Err(RsisError::Execution(format!(
            "'{}' is not a PE file",
            path.display()
        )));
    }
    Ok(u16::from_le_bytes([pe_header[4], pe_header[5]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_executable_has_a_known_machine_type() {
        let path = std::env::current_exe().unwrap();
        let machine = pe_machine(&path).unwrap();
        assert!(matches!(
            machine,
            IMAGE_FILE_MACHINE_I386 | IMAGE_FILE_MACHINE_AMD64 | IMAGE_FILE_MACHINE_ARM64
        ));
    }

    #[test]
    fn rejects_non_pe_input() {
        let path = std::env::temp_dir().join(format!("rsis-not-pe-{}.bin", std::process::id()));
        std::fs::write(&path, b"not a pe file").unwrap();
        assert!(pe_machine(&path).is_err());
        let _ = std::fs::remove_file(path);
    }
}
