use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
pub use toml::Value;

use rsis_ir::action::ActionNode;
use rsis_ir::types::{
    Component, EnvMode, HookPhase, InstallConfig, InstallerPage, Overwrite, PackageMetadata,
    Platform, Profile, RegistryRoot, RegistryValueType, RuntimeConfig, Scope, ShortcutLocation,
    Task, UninstallConfig, UpgradeConfig,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct InstallerConfig {
    pub package: PackageMetadata,
    #[serde(default)]
    pub build: BuildSpec,
    #[serde(default)]
    pub runtime: RuntimeConfig,
    #[serde(default)]
    pub install: InstallConfig,
    #[serde(default)]
    pub uninstall: UninstallConfig,
    #[serde(default)]
    pub upgrade: UpgradeConfig,
    #[serde(default)]
    pub language: LanguageSpec,
    #[serde(default)]
    pub variables: BTreeMap<String, String>,
    #[serde(default)]
    pub profiles: Vec<Profile>,
    #[serde(default)]
    pub components: Vec<Component>,
    #[serde(default)]
    pub tasks: Vec<Task>,
    #[serde(default)]
    pub pages: Vec<InstallerPage>,
    #[serde(default)]
    pub directories: Vec<DirectorySpec>,
    #[serde(default)]
    pub files: Vec<FileSpec>,
    #[serde(default)]
    pub shortcuts: Vec<ShortcutSpec>,
    #[serde(default)]
    pub registry: Vec<RegistrySpec>,
    #[serde(default)]
    pub environment: Vec<EnvironmentSpec>,
    #[serde(default)]
    pub actions: Vec<ActionNode>,
    #[serde(default)]
    pub hooks: HooksSpec,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default, rename_all = "kebab-case")]
pub struct HooksSpec {
    #[serde(default)]
    pub pre_install: Vec<String>,
    #[serde(default)]
    pub post_install: Vec<String>,
    #[serde(default)]
    pub pre_uninstall: Vec<String>,
    #[serde(default)]
    pub post_uninstall: Vec<String>,
    #[serde(default)]
    pub on_upgrade: Vec<String>,
    #[serde(default)]
    pub on_error: Vec<String>,
    #[serde(default)]
    pub on_success: Vec<String>,
}

impl HooksSpec {
    pub fn phases(&self) -> Vec<(HookPhase, &[String])> {
        let mut phases: Vec<(HookPhase, &[String])> = Vec::new();
        if !self.pre_install.is_empty() {
            phases.push((HookPhase::PreInstall, self.pre_install.as_slice()));
        }
        if !self.post_install.is_empty() {
            phases.push((HookPhase::PostInstall, self.post_install.as_slice()));
        }
        if !self.pre_uninstall.is_empty() {
            phases.push((HookPhase::PreUninstall, self.pre_uninstall.as_slice()));
        }
        if !self.post_uninstall.is_empty() {
            phases.push((HookPhase::PostUninstall, self.post_uninstall.as_slice()));
        }
        if !self.on_upgrade.is_empty() {
            phases.push((HookPhase::OnUpgrade, self.on_upgrade.as_slice()));
        }
        if !self.on_error.is_empty() {
            phases.push((HookPhase::OnError, self.on_error.as_slice()));
        }
        if !self.on_success.is_empty() {
            phases.push((HookPhase::OnSuccess, self.on_success.as_slice()));
        }
        phases
    }

    pub fn to_ir(&self) -> Vec<rsis_ir::manifest::HookSpec> {
        self.phases()
            .into_iter()
            .map(|(phase, actions)| rsis_ir::manifest::HookSpec {
                phase,
                actions: actions.to_vec(),
            })
            .collect()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Compression {
    None,
    #[default]
    Zstd,
}

fn default_compression_level() -> u32 {
    15
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct BuildSpec {
    #[serde(default)]
    pub output: Option<String>,
    #[serde(default)]
    pub compression: Compression,
    #[serde(default = "default_compression_level")]
    pub compression_level: u32,
    #[serde(default)]
    pub icon: Option<String>,

    #[serde(default)]
    pub sign: bool,
}

impl Default for BuildSpec {
    fn default() -> Self {
        Self {
            output: None,
            compression: Compression::Zstd,
            compression_level: default_compression_level(),
            icon: None,

            sign: false,
        }
    }
}

fn default_language() -> String {
    "en-US".to_string()
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct LanguageSpec {
    #[serde(default = "default_language", rename = "default")]
    pub default_language: String,
    #[serde(default)]
    pub files: BTreeMap<String, String>,
}

impl Default for LanguageSpec {
    fn default() -> Self {
        Self {
            default_language: default_language(),
            files: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct DirectorySpec {
    pub path: String,
    #[serde(default = "rsis_ir::types::default_true")]
    pub create_all: bool,
    #[serde(default)]
    pub never_uninstall: bool,
    #[serde(default)]
    pub component: Option<String>,
    #[serde(default)]
    pub when: Option<String>,
    #[serde(default)]
    pub platform: Vec<Platform>,
}

fn default_file_target() -> String {
    "{install_dir}".to_string()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct FileSpec {
    pub source: String,
    #[serde(default = "default_file_target")]
    pub target: String,
    #[serde(default)]
    pub overwrite: Option<Overwrite>,

    #[serde(default)]
    pub restart_replace: bool,
    #[serde(default)]
    pub shared: bool,
    #[serde(default)]
    pub never_uninstall: bool,
    #[serde(default)]
    pub component: Option<String>,
    #[serde(default)]
    pub exclude: Vec<String>,
    #[serde(default)]
    pub when: Option<String>,
    #[serde(default)]
    pub platform: Vec<Platform>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct ShortcutSpec {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub target: String,
    #[serde(default)]
    pub arguments: String,
    #[serde(default)]
    pub working_dir: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub location: ShortcutLocation,
    #[serde(default)]
    pub custom_location: Option<String>,
    #[serde(default)]
    pub component: Option<String>,
    #[serde(default)]
    pub when: Option<String>,
    #[serde(default)]
    pub platform: Vec<Platform>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct RegistrySpec {
    pub root: RegistryRoot,
    pub key: String,
    #[serde(default)]
    pub name: Option<String>,
    pub value: toml::Value,
    #[serde(default, rename = "type")]
    pub value_type: Option<RegistryValueType>,
    #[serde(default)]
    pub uninstall_delete: rsis_ir::UninstallDelete,
    #[serde(default)]
    pub component: Option<String>,
    #[serde(default)]
    pub when: Option<String>,
    #[serde(default)]
    pub platform: Vec<Platform>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct EnvironmentSpec {
    pub name: String,
    pub value: String,
    #[serde(default)]
    pub mode: EnvMode,
    #[serde(default)]
    pub scope: Scope,
    #[serde(default)]
    pub component: Option<String>,
    #[serde(default)]
    pub when: Option<String>,
    #[serde(default)]
    pub platform: Vec<Platform>,
}
