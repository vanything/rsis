use std::io::{Read, Seek, SeekFrom, Write};

use rsis_ir::RsisError;
use sha2::{Digest, Sha256};

pub const FORMAT_VERSION: u32 = 7;
pub const HEADER_MAGIC: &[u8; 8] = b"RSISPKG1";
pub const FOOTER_MAGIC: &[u8; 8] = b"RSISFTR1";
pub const HEADER_SIZE: u64 = 48;
pub const FOOTER_SIZE: u64 = 64;

pub fn sha256(data: &[u8]) -> [u8; 32] {
    let digest = Sha256::digest(data);
    let mut bytes = [0u8; 32];
    bytes.copy_from_slice(&digest);
    bytes
}

pub fn sha256_hex(bytes: &[u8; 32]) -> String {
    let mut text = String::with_capacity(64);
    for byte in bytes {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

pub fn write_u32<W: Write>(writer: &mut W, value: u32) -> Result<(), RsisError> {
    writer.write_all(&value.to_le_bytes())?;
    Ok(())
}

pub fn write_u64<W: Write>(writer: &mut W, value: u64) -> Result<(), RsisError> {
    writer.write_all(&value.to_le_bytes())?;
    Ok(())
}

pub fn read_u32<R: Read>(reader: &mut R) -> Result<u32, RsisError> {
    let mut buffer = [0u8; 4];
    reader.read_exact(&mut buffer)?;
    Ok(u32::from_le_bytes(buffer))
}

pub fn read_u64<R: Read>(reader: &mut R) -> Result<u64, RsisError> {
    let mut buffer = [0u8; 8];
    reader.read_exact(&mut buffer)?;
    Ok(u64::from_le_bytes(buffer))
}

pub fn seek_abs<R: Seek>(reader: &mut R, offset: u64) -> Result<(), RsisError> {
    if reader.seek(SeekFrom::Start(offset)).is_err() {
        return Err(RsisError::Package(format!(
            "cannot seek to offset {offset}"
        )));
    }
    Ok(())
}

pub fn package_error(message: impl Into<String>) -> RsisError {
    RsisError::Package(message.into())
}

/// Name of a payload compression method as stored in the package footer.
pub fn compression_name(method: u32) -> &'static str {
    match method {
        0 => "none",
        1 => "zstd",
        _ => "unknown",
    }
}

#[cfg(test)]
mod tests {
    use super::compression_name;

    #[test]
    fn names_the_stored_compression_methods() {
        assert_eq!(compression_name(0), "none");
        assert_eq!(compression_name(1), "zstd");
        assert_eq!(compression_name(99), "unknown");
    }
}
