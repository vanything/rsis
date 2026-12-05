use std::path::Path;

use rsis_ir::RsisError;

#[derive(Clone, Debug)]
pub struct BrandingInfo<'a> {
    pub product_name: &'a str,
    pub version: [u16; 4],
    pub publisher: &'a str,
    pub description: &'a str,
    pub original_filename: &'a str,
    pub icon: Option<&'a Path>,
}

pub fn apply_to_executable(path: &Path, info: &BrandingInfo<'_>) -> Result<(), RsisError> {
    #[cfg(target_os = "windows")]
    {
        crate::native::branding::apply(path, info)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (path, info);
        Err(RsisError::UnsupportedPlatform(
            "per-package PE branding is only available on Windows".to_string(),
        ))
    }
}
