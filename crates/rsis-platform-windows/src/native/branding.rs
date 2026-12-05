use std::ffi::c_void;
use std::path::Path;

use rsis_ir::RsisError;

use crate::branding::BrandingInfo;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::LibraryLoader::{
    BeginUpdateResourceW, EndUpdateResourceW, UpdateResourceW,
};
use windows::core::PCWSTR;

use super::wide::wide_path;

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
const LANGUAGE: u16 = 0x0409;
const VERSION_VALUE_LENGTH: u16 = 52;
const VS_FFI_SIGNATURE: u32 = 0xFEEF_04BD;
const VS_FFI_STRUCVERSION: u32 = 0x0001_0000;
const VS_FFI_FILEFLAGSMASK: u32 = 0x3F;
const VOS_NT_WINDOWS32: u32 = 0x0004_0004;
const VFT_APP: u32 = 0x0000_0001;

pub fn apply(path: &Path, info: &BrandingInfo<'_>) -> Result<(), RsisError> {
    let path = wide_path(path);
    let handle = unsafe { BeginUpdateResourceW(PCWSTR(path.as_ptr()), false) }
        .map_err(|error| RsisError::Execution(format!("open PE resources: {error}")))?;
    let result = update_all(handle, info);
    match result {
        Ok(()) => unsafe { EndUpdateResourceW(handle, false) }
            .map_err(|error| RsisError::Execution(format!("commit PE resources: {error}"))),
        Err(error) => {
            unsafe {
                let _ = EndUpdateResourceW(handle, true);
            }
            Err(error)
        }
    }
}

fn update_all(handle: HANDLE, info: &BrandingInfo<'_>) -> Result<(), RsisError> {
    let version = version_resource(info);
    update(handle, RT_VERSION, 1, &version)?;
    if let Some(icon) = info.icon {
        update_icon(handle, icon)?;
    }
    Ok(())
}

fn update_icon(handle: HANDLE, path: &Path) -> Result<(), RsisError> {
    let data = std::fs::read(path).map_err(|error| {
        RsisError::Execution(format!("read icon '{}': {error}", path.display()))
    })?;
    if data.len() < 6 || data[0..2] != [0, 0] || data[2..4] != [1, 0] {
        return Err(RsisError::Execution(format!(
            "'{}' is not a Windows icon file",
            path.display()
        )));
    }
    let count = u16::from_le_bytes([data[4], data[5]]) as usize;
    let directory_len = 6usize
        .checked_add(count.saturating_mul(16))
        .ok_or_else(|| RsisError::Execution("icon directory is too large".to_string()))?;
    if data.len() < directory_len {
        return Err(RsisError::Execution("truncated icon directory".to_string()));
    }

    let mut entries = Vec::with_capacity(count);
    for index in 0..count {
        let offset = 6 + index * 16;
        let entry = &data[offset..offset + 16];
        let length = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let image_offset =
            u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
        let end = image_offset
            .checked_add(length)
            .ok_or_else(|| RsisError::Execution("icon image range overflow".to_string()))?;
        if end > data.len() {
            return Err(RsisError::Execution("truncated icon image".to_string()));
        }
        let id = u16::try_from(index + 1)
            .map_err(|_| RsisError::Execution("too many icon images".to_string()))?;
        entries.push((entry.to_vec(), image_offset, length, id));
    }

    let mut group = Vec::with_capacity(6 + count * 14);
    group.extend_from_slice(&[0, 0, 1, 0]);
    group.extend_from_slice(&(count as u16).to_le_bytes());
    for (entry, image_offset, length, id) in &entries {
        update(
            handle,
            RT_ICON,
            *id,
            &data[*image_offset..*image_offset + *length],
        )?;
        group.extend_from_slice(&entry[0..8]);
        group.extend_from_slice(&(*length as u32).to_le_bytes());
        group.extend_from_slice(&id.to_le_bytes());
    }
    update(handle, RT_GROUP_ICON, 1, &group)
}

fn update(
    handle: HANDLE,
    resource_type: u16,
    resource_name: u16,
    data: &[u8],
) -> Result<(), RsisError> {
    unsafe {
        UpdateResourceW(
            handle,
            PCWSTR(resource_type as usize as *const u16),
            PCWSTR(resource_name as usize as *const u16),
            LANGUAGE,
            Some(data.as_ptr() as *const c_void),
            data.len() as u32,
        )
    }
    .map_err(|error| {
        RsisError::Execution(format!(
            "update PE resource {resource_type}/{resource_name}: {error}"
        ))
    })
}

fn version_resource(info: &BrandingInfo<'_>) -> Vec<u8> {
    let version = format!(
        "{}.{}.{}.{}",
        info.version[0], info.version[1], info.version[2], info.version[3]
    );
    let description = if info.description.trim().is_empty() {
        info.product_name
    } else {
        info.description
    };
    let mut strings = Vec::new();
    for (key, value) in [
        ("CompanyName", info.publisher),
        ("FileDescription", description),
        ("FileVersion", version.as_str()),
        ("OriginalFilename", info.original_filename),
        ("ProductName", info.product_name),
        ("ProductVersion", version.as_str()),
    ] {
        if !value.trim().is_empty() {
            strings.extend(string_block(key, value));
        }
    }

    let mut table_children = Vec::new();
    table_children.extend(strings);
    let table = block("040904B0", 0, 1, &[], &table_children);
    let mut string_file_info = Vec::new();
    string_file_info.extend(table);
    let string_file_info = block("StringFileInfo", 0, 1, &[], &string_file_info);

    let translation = [0x09, 0x04, 0xB0, 0x04];
    let var = block("Translation", 4, 0, &translation, &[]);
    let var_file_info = block("VarFileInfo", 0, 1, &[], &var);

    let fixed = fixed_file_info(info.version);
    let mut root_children = Vec::new();
    root_children.extend(string_file_info);
    root_children.extend(var_file_info);
    block(
        "VS_VERSION_INFO",
        VERSION_VALUE_LENGTH,
        0,
        &fixed,
        &root_children,
    )
}

fn string_block(key: &str, value: &str) -> Vec<u8> {
    let mut value_bytes = Vec::new();
    push_wide(&mut value_bytes, value);
    let value_words = u16::try_from(value_bytes.len() / 2).unwrap_or(u16::MAX);
    block(key, value_words, 1, &value_bytes, &[])
}

fn fixed_file_info(version: [u16; 4]) -> Vec<u8> {
    let mut fixed = Vec::with_capacity(VERSION_VALUE_LENGTH as usize);
    let file_ms = ((version[0] as u32) << 16) | version[1] as u32;
    let file_ls = ((version[2] as u32) << 16) | version[3] as u32;
    for value in [
        VS_FFI_SIGNATURE,
        VS_FFI_STRUCVERSION,
        file_ms,
        file_ls,
        file_ms,
        file_ls,
        VS_FFI_FILEFLAGSMASK,
        0,
        VOS_NT_WINDOWS32,
        VFT_APP,
        0,
        0,
        0,
    ] {
        fixed.extend_from_slice(&value.to_le_bytes());
    }
    fixed
}

fn block(key: &str, value_length: u16, value_type: u16, value: &[u8], children: &[u8]) -> Vec<u8> {
    let mut data = Vec::new();
    data.extend_from_slice(&[0, 0]);
    data.extend_from_slice(&value_length.to_le_bytes());
    data.extend_from_slice(&value_type.to_le_bytes());
    push_wide(&mut data, key);
    align4(&mut data);
    data.extend_from_slice(value);
    if !children.is_empty() {
        align4(&mut data);
        data.extend_from_slice(children);
    }
    let length = u16::try_from(data.len()).unwrap_or(u16::MAX);
    data[0..2].copy_from_slice(&length.to_le_bytes());
    align4(&mut data);
    data
}

fn push_wide(data: &mut Vec<u8>, text: &str) {
    for unit in text.encode_utf16().chain(std::iter::once(0)) {
        data.extend_from_slice(&unit.to_le_bytes());
    }
}

fn align4(data: &mut Vec<u8>) {
    while data.len() & 3 != 0 {
        data.push(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn version_block_has_expected_header() {
        let info = BrandingInfo {
            product_name: "Standalone Brand",
            version: [4, 5, 6, 7],
            publisher: "Standalone Co",
            description: "Standalone branded description",
            original_filename: "setup.exe",
            icon: None::<&Path>,
        };
        let data = version_resource(&info);
        assert!(data.len() > 100);
        assert_eq!(&data[0..2], &(data.len() as u16).to_le_bytes());
        assert_eq!(u16::from_le_bytes([data[4], data[5]]), 0);
        println!("version resource length = {}", data.len());
    }
}
