use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use rsis_ir::RsisError;
use rsis_ir::manifest::InstallPackage;
use rsis_ir::types::{EnvironmentSnapshot, Overwrite, Scope};
use rsis_platform::{FileLockSession, KnownFolder, PlatformBackend};
use rsis_workflow::{Context, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunMode {
    Install,
    Uninstall,
    Extract,
}

impl RunMode {
    pub fn as_str(self) -> &'static str {
        match self {
            RunMode::Install => "install",
            RunMode::Uninstall => "uninstall",
            RunMode::Extract => "extract",
        }
    }
}

#[derive(Clone, Debug)]
pub struct PayloadInfo {
    pub name: String,
    pub target: String,
    pub component: Option<String>,
    pub overwrite: Overwrite,

    pub restart_replace: bool,
    pub shared: bool,
    pub never_uninstall: bool,
    pub sha256: [u8; 32],
    pub uncompressed_size: u64,
    pub timestamp: u64,
}

pub trait PayloadSource {
    fn info(&self, payload_id: u32) -> Result<PayloadInfo, RsisError>;
    fn read(&self, payload_id: u32) -> Result<Vec<u8>, RsisError>;
}

pub struct InstallContext<'a> {
    pub package: &'a InstallPackage,
    pub mode: RunMode,
    pub install_dir: PathBuf,
    pub scope: Scope,
    pub variables: Context,
    pub selected_components: BTreeSet<String>,
    pub selected_tasks: BTreeSet<String>,
    pub journal_dir: PathBuf,
    pub backend: &'a dyn PlatformBackend,
    pub payload: &'a dyn PayloadSource,
    pub environment_before: RefCell<Vec<EnvironmentSnapshot>>,
    pub repair: bool,
    pub lock_sessions: RefCell<Vec<Box<dyn FileLockSession>>>,
    pub previous_shared: BTreeSet<String>,
    pub shared_added: RefCell<Vec<String>>,
}

impl<'a> InstallContext<'a> {
    pub fn record_environment_before(&self, scope: Scope, name: &str, value: Option<String>) {
        let mut snapshots = self.environment_before.borrow_mut();
        if !snapshots
            .iter()
            .any(|snapshot| snapshot.matches(scope, name))
        {
            snapshots.push(EnvironmentSnapshot {
                scope,
                name: name.to_string(),
                value,
            });
        }
    }

    pub fn release_file_locks(&self, paths: &[&Path]) -> Result<bool, RsisError> {
        let Some(manager) = self.backend.file_locks() else {
            return Ok(false);
        };
        let owned: Vec<PathBuf> = paths.iter().map(|path| path.to_path_buf()).collect();
        match manager.release(&owned) {
            Ok(Some(session)) => {
                self.lock_sessions.borrow_mut().push(session);
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    pub fn take_lock_sessions(&self) -> Vec<Box<dyn FileLockSession>> {
        std::mem::take(&mut *self.lock_sessions.borrow_mut())
    }

    pub fn record_shared_file(&self, path: String) {
        let mut added = self.shared_added.borrow_mut();
        if !added.iter().any(|existing| existing == &path) {
            added.push(path);
        }
    }

    pub fn shared_files_added(&self) -> Vec<String> {
        self.shared_added.borrow().clone()
    }

    pub fn environment_snapshots(&self) -> Vec<EnvironmentSnapshot> {
        self.environment_before.borrow().clone()
    }

    pub fn component_selected(&self, component: &Option<String>) -> bool {
        match component {
            None => true,
            Some(component) => self.selected_components.contains(component),
        }
    }

    pub fn resolve_path(&self, template: &str) -> Result<PathBuf, RsisError> {
        let resolved = self.interpolate_text(template)?;
        let path = PathBuf::from(resolved);
        for component in path.components() {
            if let std::path::Component::ParentDir = component {
                return Err(RsisError::Execution(format!(
                    "resolved path '{template}' escapes with '..'"
                )));
            }
        }
        Ok(path)
    }

    pub fn interpolate_text(&self, text: &str) -> Result<String, RsisError> {
        let mut result = String::new();
        let mut rest = text;
        while !rest.is_empty() {
            let var_pos = rest.find("${");
            let brace_pos = rest.find('{');
            let is_variable_brace = match (var_pos, brace_pos) {
                (Some(var), Some(brace)) => brace == var + 1,
                _ => false,
            };
            if is_variable_brace {
                let var = var_pos.expect("checked above");
                let after_dollar = &rest[var + 2..];
                let Some(end) = after_dollar.find('}') else {
                    result.push_str(rest);
                    break;
                };
                let name = &after_dollar[..end];
                let value = self.variables.get(name).cloned().ok_or_else(|| {
                    RsisError::Execution(format!("unknown variable '${{{name}}}'"))
                })?;
                result.push_str(&rest[..var]);
                result.push_str(&value.to_string());
                rest = &rest[var + 2 + end + 1..];
                continue;
            }
            let Some(start) = brace_pos else {
                result.push_str(rest);
                break;
            };
            let after = &rest[start + 1..];
            let Some(end) = after.find('}') else {
                result.push_str(rest);
                break;
            };
            let placeholder = &after[..end];
            if placeholder.is_empty() || placeholder.contains('{') || placeholder.contains(' ') {
                result.push_str(&rest[..start + 1]);
                rest = &rest[start + 1..];
                continue;
            }
            let replacement = match placeholder {
                "install_dir" => Some(self.install_dir.to_string_lossy().to_string()),
                "temp" => Some(std::env::temp_dir().to_string_lossy().to_string()),
                "package_name" => Some(self.package.metadata.name.clone()),
                "package_id" => Some(self.package.metadata.id.clone()),
                "version" => Some(self.package.metadata.version.to_string()),
                other => {
                    let folder = KnownFolder::from_template_name(other);
                    match folder {
                        Some(folder) => {
                            let path =
                                self.backend.known_folders().path(folder).map_err(|error| {
                                    RsisError::Execution(format!(
                                        "known folder '{other}' unavailable: {error}"
                                    ))
                                })?;
                            Some(path.to_string_lossy().to_string())
                        }
                        None => {
                            return Err(RsisError::Execution(format!(
                                "unknown template variable '{{{other}}}'"
                            )));
                        }
                    }
                }
            };
            match replacement {
                Some(value) => {
                    result.push_str(&rest[..start]);
                    result.push_str(&value);
                }
                None => result.push_str(&rest[..start + 1 + end + 1]),
            }
            rest = &rest[start + 1 + end + 1..];
        }
        Ok(result)
    }

    pub fn eval(&self, expression: &str) -> Result<Value, RsisError> {
        let host = BackendHost {
            backend: self.backend,
        };
        let expr = rsis_workflow::parse(expression)
            .map_err(|error| RsisError::Expression(format!("{error}")))?;
        rsis_workflow::eval(&expr, &self.variables, &host)
            .map_err(|error| RsisError::Expression(format!("{error}")))
    }

    pub fn set_var(&mut self, name: &str, value: Value) {
        self.variables.set(format!("var.{name}"), value);
    }
}

struct BackendHost<'a> {
    backend: &'a dyn PlatformBackend,
}

impl rsis_workflow::EvalHost for BackendHost<'_> {
    fn file_exists(&self, path: &str) -> Result<bool, rsis_workflow::ExprError> {
        Ok(self.backend.fs().file_exists(Path::new(path)))
    }

    fn dir_exists(&self, path: &str) -> Result<bool, rsis_workflow::ExprError> {
        Ok(self.backend.fs().dir_exists(Path::new(path)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend;

    fn default_package() -> InstallPackage {
        use rsis_ir::types::*;
        InstallPackage {
            metadata: PackageMetadata {
                id: "com.test.ctx".into(),
                name: "Ctx".into(),
                version: rsis_ir::Version::new(1, 0, 0, 0),
                publisher: String::new(),
                description: String::new(),
                url: String::new(),
            },
            runtime: RuntimeConfig::default(),
            install: InstallConfig::default(),
            uninstall: UninstallConfig::default(),
            upgrade: UpgradeConfig::default(),
            components: vec![],
            tasks: vec![],
            profiles: vec![],
            pages: vec![],
            actions: vec![],
            hooks: vec![],
            execution: vec![],
            language: LanguageConfig::default(),
        }
    }

    struct NoPayload;

    impl PayloadSource for NoPayload {
        fn info(&self, _payload_id: u32) -> Result<PayloadInfo, RsisError> {
            Err(RsisError::Package("no payload".to_string()))
        }

        fn read(&self, _payload_id: u32) -> Result<Vec<u8>, RsisError> {
            Err(RsisError::Package("no payload".to_string()))
        }
    }

    #[test]
    fn interpolates_templates_and_variables() {
        let package = default_package();
        let mut context = InstallContext {
            package: &package,
            mode: RunMode::Install,
            install_dir: PathBuf::from(r"C:\Apps\Ctx"),
            scope: Scope::User,
            variables: Context::new(),
            selected_components: BTreeSet::new(),
            selected_tasks: BTreeSet::new(),
            journal_dir: PathBuf::from(r"C:\Apps\Ctx\.rsis"),
            backend: backend(),
            payload: &NoPayload,
            environment_before: Default::default(),
            repair: false,
            lock_sessions: Default::default(),
            previous_shared: Default::default(),
            shared_added: Default::default(),
        };
        context.set_var("greeting", Value::Str("hello".to_string()));
        assert_eq!(
            context
                .interpolate_text("{install_dir}/bin;${var.greeting}")
                .unwrap(),
            r"C:\Apps\Ctx/bin;hello"
        );
        assert_eq!(
            context
                .interpolate_text("{package_name}-{version}")
                .unwrap(),
            "Ctx-1.0.0"
        );
    }

    #[test]
    fn rejects_unknown_template_variable() {
        let package = default_package();
        let context = InstallContext {
            package: &package,
            mode: RunMode::Install,
            install_dir: PathBuf::from(r"C:\Apps\Ctx"),
            scope: Scope::User,
            variables: Context::new(),
            selected_components: BTreeSet::new(),
            selected_tasks: BTreeSet::new(),
            journal_dir: PathBuf::from(r"C:\Apps\Ctx\.rsis"),
            backend: backend(),
            payload: &NoPayload,
            environment_before: Default::default(),
            repair: false,
            lock_sessions: Default::default(),
            previous_shared: Default::default(),
            shared_added: Default::default(),
        };
        assert!(context.interpolate_text("{bogus}").is_err());
    }

    #[test]
    fn rejects_parent_dir_escapes() {
        let package = default_package();
        let context = InstallContext {
            package: &package,
            mode: RunMode::Install,
            install_dir: PathBuf::from(r"C:\Apps\Ctx"),
            scope: Scope::User,
            variables: Context::new(),
            selected_components: BTreeSet::new(),
            selected_tasks: BTreeSet::new(),
            journal_dir: PathBuf::from(r"C:\Apps\Ctx\.rsis"),
            backend: backend(),
            payload: &NoPayload,
            environment_before: Default::default(),
            repair: false,
            lock_sessions: Default::default(),
            previous_shared: Default::default(),
            shared_added: Default::default(),
        };
        assert!(context.resolve_path(r"{install_dir}\..\evil").is_err());
        assert!(context.resolve_path(r"{install_dir}\bin").is_ok());
    }
}
