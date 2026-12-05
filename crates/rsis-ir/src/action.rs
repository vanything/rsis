use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::types::{
    DeleteMissing, EnvMode, MissingPolicy, Overwrite, Platform, RegistryRoot, RegistryValueType,
    Scope, ShortcutLocation, SilentBehavior, StartMode, default_true,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct ActionNode {
    pub id: String,
    #[serde(default)]
    pub when: Option<String>,
    #[serde(default)]
    pub on_error: OnError,
    #[serde(default)]
    pub retries: u32,
    #[serde(default = "default_retry_delay_ms")]
    pub retry_delay_ms: u64,
    #[serde(default)]
    pub function: bool,
    #[serde(default)]
    pub platform: Vec<Platform>,
    #[serde(flatten)]
    pub kind: ActionKind,
}

fn default_retry_delay_ms() -> u64 {
    500
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum OnError {
    #[default]
    Abort,
    Continue,
    Rollback,
    Goto(String),
}

impl OnError {
    pub fn parse(text: &str) -> Option<OnError> {
        match text.trim() {
            "abort" => Some(OnError::Abort),
            "continue" => Some(OnError::Continue),
            "rollback" => Some(OnError::Rollback),
            rest if rest.starts_with("goto:") => {
                let target = rest["goto:".len()..].trim();
                (!target.is_empty()).then(|| OnError::Goto(target.to_string()))
            }
            _ => None,
        }
    }
}

impl std::fmt::Display for OnError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OnError::Abort => write!(f, "abort"),
            OnError::Continue => write!(f, "continue"),
            OnError::Rollback => write!(f, "rollback"),
            OnError::Goto(target) => write!(f, "goto:{target}"),
        }
    }
}

impl Serialize for OnError {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for OnError {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct OnErrorVisitor;
        impl<'de> serde::de::Visitor<'de> for OnErrorVisitor {
            type Value = OnError;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(
                    f,
                    "one of \"abort\", \"continue\", \"rollback\", \"goto:<action-id>\", or a table {{ goto = \"<action-id>\" }}"
                )
            }
            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<OnError, E> {
                OnError::parse(value)
                    .ok_or_else(|| E::custom(format!("invalid on_error value '{value}'")))
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<OnError, A::Error> {
                let mut goto: Option<String> = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "goto" => {
                            let target: String = map.next_value()?;
                            if target.trim().is_empty() {
                                return Err(serde::de::Error::custom(
                                    "on-error goto target must not be empty",
                                ));
                            }
                            goto = Some(target);
                        }
                        other => {
                            return Err(serde::de::Error::custom(format!(
                                "unknown on-error key '{other}' (expected 'goto')"
                            )));
                        }
                    }
                }
                goto.map(OnError::Goto)
                    .ok_or_else(|| serde::de::Error::custom("on-error table requires a 'goto' key"))
            }
        }
        deserializer.deserialize_any(OnErrorVisitor)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all_fields = "kebab-case")]
pub enum ActionKind {
    #[serde(rename = "deploy.file")]
    DeployFile { payload_id: u32 },
    #[serde(rename = "directory.create")]
    CreateDirectory {
        path: String,
        #[serde(default = "default_true")]
        create_all: bool,
        #[serde(default)]
        never_uninstall: bool,
        #[serde(default)]
        component: Option<String>,
    },
    #[serde(rename = "shortcut.create")]
    CreateShortcut {
        name: String,
        #[serde(default)]
        description: String,
        target: String,
        #[serde(default)]
        arguments: String,
        #[serde(default)]
        working_dir: Option<String>,
        #[serde(default)]
        icon: Option<String>,
        #[serde(default)]
        location: ShortcutLocation,
        #[serde(default)]
        custom_location: Option<String>,
        #[serde(default)]
        component: Option<String>,
    },
    #[serde(rename = "registry.write")]
    RegistryWrite {
        root: RegistryRoot,
        key: String,
        #[serde(default)]
        name: String,
        value: String,
        #[serde(default)]
        value_type: RegistryValueType,
        #[serde(default)]
        uninstall_delete: UninstallDelete,
        #[serde(default)]
        component: Option<String>,
    },
    #[serde(rename = "registry.read")]
    RegistryRead {
        root: RegistryRoot,
        key: String,
        #[serde(default)]
        name: String,
        output_var: String,
        #[serde(default)]
        missing: MissingPolicy,
        #[serde(default)]
        default: Option<String>,
    },
    #[serde(rename = "registry.delete")]
    RegistryDelete {
        root: RegistryRoot,
        key: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        missing: DeleteMissing,
    },
    #[serde(rename = "environment.set")]
    EnvironmentSet {
        name: String,
        value: String,
        #[serde(default)]
        mode: EnvMode,
        #[serde(default)]
        scope: Scope,
        #[serde(default)]
        component: Option<String>,
    },
    #[serde(rename = "process.start")]
    ProcessStart {
        exe: String,
        #[serde(default)]
        arguments: String,
        #[serde(default)]
        wait: bool,
        #[serde(default)]
        timeout_ms: Option<u64>,
        #[serde(default)]
        elevated: bool,
        #[serde(default)]
        output_var: Option<String>,
    },
    #[serde(rename = "process.stop")]
    ProcessStop {
        image: Option<String>,
        #[serde(default)]
        pid_var: Option<String>,
        #[serde(default = "default_stop_timeout_ms")]
        timeout_ms: u64,
        #[serde(default)]
        force: bool,
    },
    #[serde(rename = "process.wait")]
    ProcessWait {
        image: String,
        #[serde(default)]
        timeout_ms: Option<u64>,
    },
    #[serde(rename = "file.delete")]
    FileDelete {
        path: String,
        #[serde(default)]
        missing: MissingPolicy,
        #[serde(default)]
        restart_replace: bool,
    },
    #[serde(rename = "file.copy")]
    FileCopy {
        source: String,
        target: String,
        #[serde(default = "default_file_overwrite")]
        overwrite: Overwrite,
    },
    #[serde(rename = "file.move")]
    FileMove {
        source: String,
        target: String,
        #[serde(default = "default_file_overwrite")]
        overwrite: Overwrite,
    },
    #[serde(rename = "file.hash")]
    FileHash { path: String, output_var: String },
    #[serde(rename = "var.set")]
    VarSet { name: String, value: String },
    #[serde(rename = "log.info")]
    LogInfo { message: String },
    #[serde(rename = "log.warning")]
    LogWarning { message: String },
    #[serde(rename = "log.error")]
    LogError { message: String },
    #[serde(rename = "assert")]
    Assert {
        expression: String,
        #[serde(default)]
        message: String,
    },
    #[serde(rename = "sleep")]
    Sleep { ms: u64 },
    #[serde(rename = "dialog.message")]
    DialogMessage {
        message: String,
        #[serde(default)]
        title: String,
        #[serde(default)]
        silent_behavior: SilentBehavior,
    },
    #[serde(rename = "dialog.confirm")]
    DialogConfirm {
        message: String,
        #[serde(default)]
        title: String,
        #[serde(default)]
        silent_behavior: SilentBehavior,
        #[serde(default, rename = "default")]
        confirm_default: Option<bool>,
    },
    #[serde(rename = "condition")]
    Condition {
        expression: String,
        #[serde(default, rename = "then")]
        then_branch: Vec<String>,
        #[serde(default, rename = "else")]
        else_branch: Vec<String>,
    },
    #[serde(rename = "switch")]
    Switch {
        expression: String,
        #[serde(default)]
        cases: BTreeMap<String, Vec<String>>,
        #[serde(default, rename = "default")]
        default_branch: Vec<String>,
    },
    #[serde(rename = "foreach")]
    Foreach {
        items: String,
        item_var: String,
        #[serde(default)]
        steps: Vec<String>,
    },
    #[serde(rename = "loop")]
    Loop {
        #[serde(rename = "while")]
        while_expr: String,
        #[serde(default)]
        steps: Vec<String>,
        max_iterations: u32,
    },
    #[serde(rename = "call")]
    Call { function: String },
    #[serde(rename = "return")]
    Return {
        #[serde(default)]
        value: Option<String>,
    },
    #[serde(rename = "install.rollback")]
    ManualRollback {
        #[serde(default)]
        message: String,
    },
    #[serde(rename = "service.install")]
    ServiceInstall {
        name: String,
        #[serde(default)]
        display_name: String,
        binary_path: String,
        #[serde(default)]
        arguments: String,
        #[serde(default)]
        start: StartMode,
    },
    #[serde(rename = "service.start")]
    ServiceStart { name: String },
    #[serde(rename = "service.stop")]
    ServiceStop { name: String },
    #[serde(rename = "service.remove")]
    ServiceRemove { name: String },
    #[serde(rename = "dll.register")]
    DllRegister {
        path: String,
        #[serde(default)]
        component: Option<String>,
    },
    #[serde(rename = "dll.unregister")]
    DllUnregister {
        path: String,
        #[serde(default)]
        component: Option<String>,
    },
    #[serde(rename = "custom")]
    Custom {
        kind: String,
        #[serde(default)]
        args: BTreeMap<String, String>,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UninstallDelete {
    #[default]
    Value,
    Key,
    KeyIfEmpty,
    Never,
}

fn default_stop_timeout_ms() -> u64 {
    5000
}

fn default_file_overwrite() -> Overwrite {
    Overwrite::Always
}

impl ActionKind {
    pub fn type_name(&self) -> &'static str {
        match self {
            ActionKind::DeployFile { .. } => "deploy.file",
            ActionKind::CreateDirectory { .. } => "directory.create",
            ActionKind::CreateShortcut { .. } => "shortcut.create",
            ActionKind::RegistryWrite { .. } => "registry.write",
            ActionKind::RegistryRead { .. } => "registry.read",
            ActionKind::RegistryDelete { .. } => "registry.delete",
            ActionKind::EnvironmentSet { .. } => "environment.set",
            ActionKind::ProcessStart { .. } => "process.start",
            ActionKind::ProcessStop { .. } => "process.stop",
            ActionKind::ProcessWait { .. } => "process.wait",
            ActionKind::FileDelete { .. } => "file.delete",
            ActionKind::FileCopy { .. } => "file.copy",
            ActionKind::FileMove { .. } => "file.move",
            ActionKind::FileHash { .. } => "file.hash",
            ActionKind::VarSet { .. } => "var.set",
            ActionKind::LogInfo { .. } => "log.info",
            ActionKind::LogWarning { .. } => "log.warning",
            ActionKind::LogError { .. } => "log.error",
            ActionKind::Assert { .. } => "assert",
            ActionKind::Sleep { .. } => "sleep",
            ActionKind::DialogMessage { .. } => "dialog.message",
            ActionKind::DialogConfirm { .. } => "dialog.confirm",
            ActionKind::Condition { .. } => "condition",
            ActionKind::Switch { .. } => "switch",
            ActionKind::Foreach { .. } => "foreach",
            ActionKind::Loop { .. } => "loop",
            ActionKind::Call { .. } => "call",
            ActionKind::Return { .. } => "return",
            ActionKind::ManualRollback { .. } => "install.rollback",
            ActionKind::ServiceInstall { .. } => "service.install",
            ActionKind::ServiceStart { .. } => "service.start",
            ActionKind::ServiceStop { .. } => "service.stop",
            ActionKind::ServiceRemove { .. } => "service.remove",
            ActionKind::DllRegister { .. } => "dll.register",
            ActionKind::DllUnregister { .. } => "dll.unregister",
            ActionKind::Custom { .. } => "custom",
        }
    }
}
