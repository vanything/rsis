use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use rsis_ir::RsisError;

use crate::format::{
    FOOTER_MAGIC, FOOTER_SIZE, FORMAT_VERSION, HEADER_MAGIC, HEADER_SIZE, compression_name,
    package_error, read_u32, read_u64, seek_abs, sha256, sha256_hex,
};
use crate::manifest::{PackageManifest, PayloadFile};

#[derive(Clone, Debug)]
pub struct PackageSummary {
    pub format_version: u32,
    pub package_id: String,
    pub package_name: String,
    pub version: String,
    pub file_count: usize,
    pub resource_count: usize,
    pub uncompressed_bytes: u64,
    pub compression_method: u32,
}

pub struct PackageReader {
    file: File,
    path: PathBuf,
    manifest: PackageManifest,
    compression_method: u32,
}

impl PackageSummary {
    /// Name of the compression method used for the payload.
    pub fn compression_name(&self) -> &'static str {
        compression_name(self.compression_method)
    }
}

impl PackageReader {
    pub fn open(path: &Path) -> Result<PackageReader, RsisError> {
        let mut file = File::open(path).map_err(|error| {
            package_error(format!("cannot open package '{}': {error}", path.display()))
        })?;
        let file_len = file.seek(SeekFrom::End(0))?;
        if file_len < FOOTER_SIZE {
            return Err(package_error("file is too small to be an RSIS package"));
        }
        seek_abs(&mut file, file_len - FOOTER_SIZE)?;
        let mut footer_magic = [0u8; 8];
        file.read_exact(&mut footer_magic)?;
        if &footer_magic != FOOTER_MAGIC {
            return Err(package_error(
                "missing RSIS package footer (not a built setup, or truncated)",
            ));
        }
        let footer_version = read_u32(&mut file)?;
        if footer_version > FORMAT_VERSION {
            return Err(package_error(format!(
                "package format version {footer_version} is newer than supported {FORMAT_VERSION}"
            )));
        }
        let header_offset = read_u64(&mut file)?;
        let mut manifest_hash = [0u8; 32];
        file.read_exact(&mut manifest_hash)?;
        let compression_method = read_u32(&mut file)?;
        let _reserved = read_u64(&mut file)?;

        seek_abs(&mut file, header_offset)?;
        let mut header_magic = [0u8; 8];
        file.read_exact(&mut header_magic)?;
        if &header_magic != HEADER_MAGIC {
            return Err(package_error("invalid package header magic"));
        }
        let header_version = read_u32(&mut file)?;
        if header_version > FORMAT_VERSION {
            return Err(package_error(format!(
                "header format version {header_version} is newer than supported {FORMAT_VERSION}"
            )));
        }
        let manifest_offset = read_u64(&mut file)?;
        let manifest_len = read_u64(&mut file)?;
        let _payload_offset = read_u64(&mut file)?;
        let _payload_len = read_u64(&mut file)?;
        let _header_reserved = read_u32(&mut file)?;

        if manifest_offset
            .checked_add(manifest_len)
            .is_none_or(|end| end > file_len - FOOTER_SIZE)
        {
            return Err(package_error("manifest range is outside the package"));
        }
        seek_abs(&mut file, manifest_offset)?;
        let mut manifest_bytes = vec![0u8; manifest_len as usize];
        file.read_exact(&mut manifest_bytes)?;
        if sha256(&manifest_bytes) != manifest_hash {
            return Err(package_error("manifest hash mismatch (package is corrupt)"));
        }
        let manifest: PackageManifest = ciborium::de::from_reader(&manifest_bytes[..])
            .map_err(|error| package_error(format!("manifest deserialization failed: {error}")))?;
        if manifest.format_version > FORMAT_VERSION {
            return Err(package_error(format!(
                "manifest format version {} is newer than supported {FORMAT_VERSION}",
                manifest.format_version
            )));
        }
        Ok(PackageReader {
            file,
            path: path.to_path_buf(),
            manifest,
            compression_method,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn manifest(&self) -> &PackageManifest {
        &self.manifest
    }

    pub fn summary(&self) -> PackageSummary {
        PackageSummary {
            format_version: self.manifest.format_version,
            package_id: self.manifest.package.metadata.id.clone(),
            package_name: self.manifest.package.metadata.name.clone(),
            version: self.manifest.package.metadata.version.to_string(),
            file_count: self.manifest.files.len(),
            resource_count: self.manifest.resources.len(),
            uncompressed_bytes: self
                .manifest
                .files
                .iter()
                .map(|file| file.uncompressed_size)
                .sum(),
            compression_method: self.compression_method,
        }
    }

    pub fn file_entry(&self, payload_id: u32) -> Result<&PayloadFile, RsisError> {
        self.manifest
            .files
            .iter()
            .find(|file| file.id == payload_id)
            .ok_or_else(|| package_error(format!("payload id {payload_id} is not in the package")))
    }

    pub fn read_payload(&mut self, payload_id: u32) -> Result<Vec<u8>, RsisError> {
        let entry = self.file_entry(payload_id)?.clone();
        seek_abs(&mut self.file, entry.offset)?;
        let method = read_u32(&mut self.file)?;
        let mut compressed = vec![0u8; entry.compressed_size as usize];
        self.file.read_exact(&mut compressed)?;
        let data = match method {
            0 => compressed,
            1 => zstd::bulk::decompress(&compressed, entry.uncompressed_size.max(1) as usize)
                .map_err(|error| package_error(format!("zstd decompression failed: {error}")))?,
            other => {
                return Err(package_error(format!(
                    "unknown payload compression method {other}"
                )));
            }
        };
        if data.len() as u64 != entry.uncompressed_size {
            return Err(package_error(format!(
                "payload '{}' size mismatch",
                entry.name
            )));
        }
        let actual = sha256(&data);
        if actual != entry.sha256 {
            return Err(package_error(format!(
                "payload '{}' hash mismatch (expected {}, got {})",
                entry.name,
                sha256_hex(&entry.sha256),
                sha256_hex(&actual)
            )));
        }
        Ok(data)
    }

    pub fn read_resource(&mut self, name: &str) -> Result<Vec<u8>, RsisError> {
        let entry = self
            .manifest
            .resources
            .iter()
            .find(|resource| resource.name == name)
            .cloned()
            .ok_or_else(|| package_error(format!("resource '{name}' not found")))?;
        seek_abs(&mut self.file, entry.offset)?;
        let method = read_u32(&mut self.file)?;
        let mut compressed = vec![0u8; entry.compressed_size as usize];
        self.file.read_exact(&mut compressed)?;
        let data = match method {
            0 => compressed,
            1 => zstd::bulk::decompress(&compressed, entry.uncompressed_size.max(1) as usize)
                .map_err(|error| package_error(format!("zstd decompression failed: {error}")))?,
            other => {
                return Err(package_error(format!(
                    "unknown resource compression method {other}"
                )));
            }
        };
        if sha256(&data) != entry.sha256 {
            return Err(package_error(format!("resource '{name}' hash mismatch")));
        }
        Ok(data)
    }

    pub fn verify_all(&mut self) -> Result<(), RsisError> {
        let ids: Vec<u32> = self.manifest.files.iter().map(|file| file.id).collect();
        for id in ids {
            self.read_payload(id)?;
        }
        Ok(())
    }

    pub fn extract_to(&mut self, destination: &Path) -> Result<Vec<PathBuf>, RsisError> {
        std::fs::create_dir_all(destination)?;
        let base = destination
            .canonicalize()
            .map_err(|error| package_error(format!("bad destination: {error}")))?;
        let entries: Vec<PayloadFile> = self.manifest.files.clone();
        let mut written = Vec::new();
        for entry in entries {
            if entry.component.is_some() {
                continue;
            }
            let relative_target = entry
                .target
                .replace("{install_dir}", "")
                .replace("{temp}", "");
            let rel = relative_target
                .trim_start_matches(['/', '\\'])
                .replace('\\', "/");
            let mut target = base.clone();
            for part in rel.split('/').filter(|part| !part.is_empty()) {
                if part == "." || part == ".." || part.contains(':') {
                    return Err(package_error(format!(
                        "payload target '{}' escapes the destination",
                        entry.target
                    )));
                }
                target.push(part);
            }
            for part in entry.name.replace('\\', "/").split('/') {
                if part.is_empty() || part == "." || part == ".." || part.contains(':') {
                    return Err(package_error(format!(
                        "payload name '{}' is invalid",
                        entry.name
                    )));
                }
                target.push(part);
            }
            if !target.starts_with(&base) {
                return Err(package_error(format!(
                    "payload target '{}' escapes the destination",
                    entry.target
                )));
            }
            let data = self.read_payload(entry.id)?;
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&target, data)?;
            written.push(target);
        }
        Ok(written)
    }

    pub fn header_size() -> u64 {
        HEADER_SIZE
    }
}
