use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use rsis_ir::RsisError;
use rsis_ir::manifest::InstallPackage;

use crate::format::{
    FOOTER_MAGIC, FOOTER_SIZE, FORMAT_VERSION, HEADER_MAGIC, HEADER_SIZE, package_error, seek_abs,
    sha256, write_u32, write_u64,
};
use crate::manifest::{PackageManifest, PayloadFile, ResourceFile, SpecialEntries};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compression {
    None,
    Zstd(i32),
}

impl Compression {
    fn method(self) -> u32 {
        match self {
            Compression::None => 0,
            Compression::Zstd(_) => 1,
        }
    }

    fn compress(self, data: &[u8]) -> Result<Vec<u8>, RsisError> {
        match self {
            Compression::None => Ok(data.to_vec()),
            Compression::Zstd(level) => zstd::bulk::compress(data, level)
                .map_err(|error| package_error(format!("zstd compression failed: {error}"))),
        }
    }
}

pub struct PackageWriter {
    file: File,
    path: PathBuf,
    compression: Compression,
    files: Vec<PayloadFile>,
    resources: Vec<ResourceFile>,
    data_start: u64,
    payload_start: u64,
    next_file_id: u32,
    finished: bool,
}

impl PackageWriter {
    pub fn create(path: &Path, compression: Compression) -> Result<PackageWriter, RsisError> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let file = File::create(path)?;
        Ok(PackageWriter {
            file,
            path: path.to_path_buf(),
            compression,
            files: Vec::new(),
            resources: Vec::new(),
            data_start: 0,
            payload_start: 0,
            next_file_id: 1,
            finished: false,
        })
    }

    pub fn write_stub(&mut self, stub: &[u8]) -> Result<(), RsisError> {
        self.file.write_all(stub)?;
        self.data_start = stub.len() as u64;
        self.file.write_all(&[0u8; HEADER_SIZE as usize])?;
        self.payload_start = self.data_start + HEADER_SIZE;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_file(
        &mut self,
        name: &str,
        target: &str,
        component: Option<String>,
        overwrite: rsis_ir::types::Overwrite,
        restart_replace: bool,
        shared: bool,
        never_uninstall: bool,
        timestamp: u64,
        data: &[u8],
    ) -> Result<u32, RsisError> {
        let compressed = self.compression.compress(data)?;
        let offset = self.current_offset();
        write_u32(&mut self.file, self.compression.method())?;
        self.file.write_all(&compressed)?;
        let id = self.next_file_id;
        self.next_file_id += 1;
        self.files.push(PayloadFile {
            id,
            name: name.to_string(),
            target: target.to_string(),
            component,
            overwrite,
            restart_replace,
            shared,
            never_uninstall,
            offset,
            compressed_size: compressed.len() as u64,
            uncompressed_size: data.len() as u64,
            sha256: sha256(data),
            timestamp,
        });
        Ok(id)
    }

    pub fn add_resource(&mut self, name: &str, data: &[u8]) -> Result<(), RsisError> {
        let compressed = self.compression.compress(data)?;
        let offset = self.current_offset();
        write_u32(&mut self.file, self.compression.method())?;
        self.file.write_all(&compressed)?;
        self.resources.push(ResourceFile {
            name: name.to_string(),
            offset,
            compressed_size: compressed.len() as u64,
            uncompressed_size: data.len() as u64,
            sha256: sha256(data),
        });
        Ok(())
    }

    pub fn set_uninstaller(&mut self, payload_id: u32) {
        let _ = payload_id;
    }

    pub fn finish(
        mut self,
        package: InstallPackage,
        special: SpecialEntries,
    ) -> Result<PathBuf, RsisError> {
        let manifest = PackageManifest {
            format_version: FORMAT_VERSION,
            package,
            files: self.files.clone(),
            resources: self.resources.clone(),
            special,
        };
        let manifest_offset = self.current_offset();
        let mut manifest_bytes = Vec::new();
        ciborium::ser::into_writer(&manifest, &mut manifest_bytes)
            .map_err(|error| package_error(format!("manifest serialization failed: {error}")))?;
        let manifest_len = manifest_bytes.len() as u64;
        self.file.write_all(&manifest_bytes)?;
        let manifest_hash = sha256(&manifest_bytes);

        let payload_len = manifest_offset - self.payload_start;

        seek_abs(&mut self.file, self.data_start)?;
        self.file.write_all(HEADER_MAGIC)?;
        write_u32(&mut self.file, FORMAT_VERSION)?;
        write_u64(&mut self.file, manifest_offset)?;
        write_u64(&mut self.file, manifest_len)?;
        write_u64(&mut self.file, self.payload_start)?;
        write_u64(&mut self.file, payload_len)?;
        write_u32(&mut self.file, 0)?;

        self.file.seek(SeekFrom::End(0))?;
        self.file.write_all(FOOTER_MAGIC)?;
        write_u32(&mut self.file, FORMAT_VERSION)?;
        write_u64(&mut self.file, self.data_start)?;
        self.file.write_all(&manifest_hash)?;
        write_u32(&mut self.file, self.compression.method())?;
        write_u64(&mut self.file, 0)?;
        self.file.sync_all()?;

        debug_assert_eq!(
            self.current_offset(),
            self.data_start + HEADER_SIZE + payload_len + manifest_len + FOOTER_SIZE
        );
        self.finished = true;
        Ok(self.path.clone())
    }

    fn current_offset(&mut self) -> u64 {
        self.file.stream_position().unwrap_or(0)
    }
}

impl Drop for PackageWriter {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.file.sync_all();
        }
    }
}
