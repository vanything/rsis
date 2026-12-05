use serde::{Deserialize, Serialize};

use crate::action::ActionNode;
use crate::types::{
    Component, HookPhase, InstallConfig, InstallerPage, LanguageConfig, PackageMetadata, Profile,
    RuntimeConfig, Task, UninstallConfig, UpgradeConfig,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InstallPackage {
    pub metadata: PackageMetadata,
    #[serde(default)]
    pub runtime: RuntimeConfig,
    #[serde(default)]
    pub install: InstallConfig,
    #[serde(default)]
    pub uninstall: UninstallConfig,
    #[serde(default)]
    pub upgrade: UpgradeConfig,
    #[serde(default)]
    pub components: Vec<Component>,
    #[serde(default)]
    pub tasks: Vec<Task>,
    #[serde(default)]
    pub profiles: Vec<Profile>,
    #[serde(default)]
    pub pages: Vec<InstallerPage>,
    #[serde(default)]
    pub actions: Vec<ActionNode>,
    #[serde(default)]
    pub hooks: Vec<HookSpec>,
    #[serde(default)]
    pub execution: Vec<String>,
    #[serde(default)]
    pub language: LanguageConfig,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HookSpec {
    pub phase: HookPhase,
    pub actions: Vec<String>,
}

impl InstallPackage {
    pub fn component(&self, id: &str) -> Option<&Component> {
        self.components.iter().find(|c| c.id == id)
    }

    pub fn task(&self, id: &str) -> Option<&Task> {
        self.tasks.iter().find(|t| t.id == id)
    }

    pub fn profile(&self, id: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.id == id)
    }

    pub fn action(&self, id: &str) -> Option<&ActionNode> {
        self.actions.iter().find(|a| a.id == id)
    }

    pub fn hooks(&self, phase: HookPhase) -> Vec<&HookSpec> {
        self.hooks.iter().filter(|h| h.phase == phase).collect()
    }
}
