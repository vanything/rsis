use rsis_ir::manifest::InstallPackage;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PackageManifest {
    pub format_version: u32,
    pub package: InstallPackage,
    pub files: Vec<PayloadFile>,
    #[serde(default)]
    pub resources: Vec<ResourceFile>,
    #[serde(default)]
    pub special: SpecialEntries,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PayloadFile {
    pub id: u32,
    pub name: String,
    pub target: String,
    #[serde(default)]
    pub component: Option<String>,
    pub overwrite: rsis_ir::types::Overwrite,

    #[serde(default)]
    pub restart_replace: bool,
    #[serde(default)]
    pub shared: bool,
    #[serde(default)]
    pub never_uninstall: bool,
    pub offset: u64,
    pub compressed_size: u64,
    pub uncompressed_size: u64,
    pub sha256: [u8; 32],
    #[serde(default)]
    pub timestamp: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceFile {
    pub name: String,
    pub offset: u64,
    pub compressed_size: u64,
    pub uncompressed_size: u64,
    pub sha256: [u8; 32],
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpecialEntries {
    #[serde(default)]
    pub uninstaller: Option<u32>,
}
