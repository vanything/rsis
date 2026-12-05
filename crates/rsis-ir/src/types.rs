use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::version::Version;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    #[default]
    Windows,
    Macos,
    Linux,
}

impl Platform {
    pub fn current() -> Platform {
        #[cfg(target_os = "windows")]
        {
            Platform::Windows
        }
        #[cfg(target_os = "macos")]
        {
            Platform::Macos
        }
        #[cfg(target_os = "linux")]
        {
            Platform::Linux
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
        {
            Platform::Windows
        }
    }

    pub fn parse(text: &str) -> Option<Platform> {
        match text {
            "windows" => Some(Platform::Windows),
            "macos" => Some(Platform::Macos),
            "linux" => Some(Platform::Linux),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Platform::Windows => "windows",
            Platform::Macos => "macos",
            Platform::Linux => "linux",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct PackageMetadata {
    pub id: String,
    pub name: String,
    pub version: Version,
    #[serde(default)]
    pub publisher: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub url: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ExecutionLevel {
    #[default]
    AsInvoker,
    HighestAvailable,
    RequireAdministrator,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InstallMode {
    #[default]
    Silent,
    Passive,
    Gui,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    #[default]
    User,
    Machine,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RegistryView {
    #[default]
    Native,
    X86,
    X64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Overwrite {
    Always,
    Never,
    #[default]
    IfNewer,
    IfDiffers,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default, rename_all = "kebab-case")]
pub struct RuntimeConfig {
    #[serde(default)]
    pub execution_level: ExecutionLevel,
    #[serde(default)]
    pub default_mode: InstallMode,
    #[serde(default = "default_true")]
    pub allow_silent: bool,
    #[serde(default = "default_true")]
    pub allow_passive: bool,
    #[serde(default = "default_true")]
    pub allow_extract: bool,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            execution_level: ExecutionLevel::default(),
            default_mode: InstallMode::default(),
            allow_silent: true,
            allow_passive: true,
            allow_extract: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default, rename_all = "kebab-case")]
pub struct InstallConfig {
    #[serde(default)]
    pub scope: Scope,
    #[serde(default)]
    pub default_directory: Option<String>,
    #[serde(default)]
    pub paths: BTreeMap<String, String>,
    #[serde(default = "default_true")]
    pub allow_directory_override: bool,
    #[serde(default)]
    pub overwrite: Overwrite,
    #[serde(default)]
    pub registry_view: RegistryView,
    #[serde(default)]
    pub close_processes: Vec<String>,
}

impl Default for InstallConfig {
    fn default() -> Self {
        Self {
            scope: Scope::User,
            default_directory: None,
            paths: BTreeMap::new(),
            allow_directory_override: true,
            overwrite: Overwrite::IfNewer,
            registry_view: RegistryView::Native,
            close_processes: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default, rename_all = "kebab-case")]
pub struct UninstallConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub preserve_user_data: bool,
    #[serde(default)]
    pub preserve: Vec<String>,
    #[serde(default = "default_true")]
    pub remove_shortcuts: bool,
    #[serde(default = "default_true")]
    pub remove_registry: bool,
    #[serde(default = "default_true")]
    pub remove_environment: bool,
    #[serde(default)]
    pub close_processes: Vec<String>,
}

impl Default for UninstallConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            preserve_user_data: true,
            preserve: Vec::new(),
            remove_shortcuts: true,
            remove_registry: true,
            remove_environment: true,
            close_processes: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UpgradeMode {
    #[default]
    InPlace,
    SideBySide,
    Abort,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SameVersionPolicy {
    #[default]
    Repair,
    Skip,
    Fail,
    Reinstall,
    Prompt,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default, rename_all = "kebab-case")]
pub struct UpgradeConfig {
    #[serde(default)]
    pub mode: UpgradeMode,
    #[serde(default)]
    pub allow_downgrade: bool,
    #[serde(default)]
    pub same_version: SameVersionPolicy,
    #[serde(default = "default_true")]
    pub preserve_user_data: bool,
}

impl Default for UpgradeConfig {
    fn default() -> Self {
        Self {
            mode: UpgradeMode::InPlace,
            allow_downgrade: false,
            same_version: SameVersionPolicy::Repair,
            preserve_user_data: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Component {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default, rename = "default")]
    pub default_selected: bool,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub dependencies: Vec<String>,
    #[serde(default)]
    pub conflicts: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Task {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, rename = "default")]
    pub default_selected: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Profile {
    pub id: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub mode: InstallMode,
    #[serde(default)]
    pub scope: Option<Scope>,
    #[serde(default)]
    pub components: Vec<String>,
    #[serde(default)]
    pub tasks: Vec<String>,
    #[serde(default)]
    pub directory: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PageType {
    Welcome,
    License,
    Components,
    Tasks,
    Directory,
    Summary,
    Progress,
    Finish,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct InstallerPage {
    pub id: String,
    #[serde(rename = "type")]
    pub page_type: PageType,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default = "default_true")]
    pub required_acceptance: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ShortcutLocation {
    Desktop,
    StartMenu,
    #[default]
    Programs,
    Startup,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RegistryRoot {
    #[serde(rename = "HKCU")]
    Hkcu,
    #[serde(rename = "HKLM")]
    Hklm,
    #[serde(rename = "HKCR")]
    Hkcr,
    #[serde(rename = "HKU")]
    Hku,
    #[serde(rename = "HKCC")]
    Hkcc,
}

impl RegistryRoot {
    pub fn as_str(self) -> &'static str {
        match self {
            RegistryRoot::Hkcu => "HKCU",
            RegistryRoot::Hklm => "HKLM",
            RegistryRoot::Hkcr => "HKCR",
            RegistryRoot::Hku => "HKU",
            RegistryRoot::Hkcc => "HKCC",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RegistryValueType {
    #[default]
    #[serde(rename = "string")]
    Str,
    #[serde(rename = "expand-string")]
    ExpandStr,
    #[serde(rename = "dword")]
    Dword,
    #[serde(rename = "qword")]
    Qword,
    #[serde(rename = "multi-string")]
    MultiStr,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MissingPolicy {
    #[default]
    Ignore,
    #[serde(rename = "fail")]
    Fail,
    #[serde(rename = "null")]
    Null,
    Default,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DeleteMissing {
    #[default]
    Ignore,
    #[serde(rename = "fail")]
    Fail,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EnvMode {
    Prepend,
    Append,
    #[default]
    Set,
    Remove,
}

/// Pre-install value of an environment variable, persisted in `state.json`
/// so uninstall can restore exactly what the product changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvironmentSnapshot {
    pub scope: Scope,
    pub name: String,
    #[serde(default)]
    pub value: Option<String>,
}

impl EnvironmentSnapshot {
    pub fn matches(&self, scope: Scope, name: &str) -> bool {
        self.scope == scope && self.name.eq_ignore_ascii_case(name)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SilentBehavior {
    #[default]
    Fail,
    Default,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StartMode {
    #[default]
    Demand,
    Auto,
    Disabled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HookPhase {
    PreInstall,
    PostInstall,
    PreUninstall,
    PostUninstall,
    OnUpgrade,
    OnError,
    OnSuccess,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default, rename_all = "kebab-case")]
pub struct LanguageConfig {
    #[serde(default = "default_language")]
    pub default_language: String,
}

impl Default for LanguageConfig {
    fn default() -> Self {
        Self {
            default_language: default_language(),
        }
    }
}

fn default_language() -> String {
    "en-US".to_string()
}

pub fn default_true() -> bool {
    true
}
