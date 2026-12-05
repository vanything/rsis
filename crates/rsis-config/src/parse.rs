use crate::error::ConfigError;
use crate::model::InstallerConfig;

pub fn parse_config(source: &str) -> Result<InstallerConfig, ConfigError> {
    let config: InstallerConfig =
        toml::from_str(source).map_err(|error| to_config_error(source, error))?;
    Ok(config)
}

fn to_config_error(source: &str, error: toml::de::Error) -> ConfigError {
    let full = error.to_string();
    let detail = full
        .lines()
        .rev()
        .find(|line| !line.contains('|') && !line.trim().is_empty())
        .map(|line| line.trim())
        .unwrap_or("invalid TOML")
        .to_string();
    let mut config_error = ConfigError::new(detail);
    if let Some(span) = error.span() {
        config_error = config_error.with_location(source, span.clone());
    }
    config_error
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Compression, FileSpec};
    use rsis_ir::action::{ActionKind, OnError};
    use rsis_ir::types::{Overwrite, Platform, Scope};

    const MINIMAL: &str = r#"
[package]
id = "com.example.min"
name = "Min"
version = "1.0.0"
"#;

    #[test]
    fn parses_minimal_config_with_defaults() {
        let config = parse_config(MINIMAL).unwrap();
        assert_eq!(config.package.id, "com.example.min");
        assert_eq!(config.package.version, rsis_ir::Version::new(1, 0, 0, 0));
        assert_eq!(config.build.compression, Compression::Zstd);
        assert_eq!(config.build.compression_level, 15);
        assert!(!config.build.sign);
        assert_eq!(config.install.scope, Scope::User);
        assert_eq!(config.install.overwrite, Overwrite::IfNewer);
        assert!(config.uninstall.enabled);
        assert!(config.actions.is_empty());
        assert!(config.hooks.phases().is_empty());
        assert_eq!(config.language.default_language, "en-US");
    }

    #[test]
    fn rejects_unknown_top_level_section() {
        let source = format!("{MINIMAL}\n[whatever]\nx = 1\n");
        let error = parse_config(&source).unwrap_err();
        assert!(error.to_string().contains("unknown field"), "{}", error);
        assert!(error.line().is_some());
    }

    #[test]
    fn rejects_unknown_package_field() {
        let source = MINIMAL.replacen("\n", "\nbogus = 1\n", 1);
        assert!(parse_config(&source).is_err());
    }

    #[test]
    fn rejects_bad_enum_value() {
        let source = format!("{MINIMAL}\n[install]\nscope = \"galaxy\"\n");
        assert!(parse_config(&source).is_err());
    }

    #[test]
    fn reports_line_and_column_on_error() {
        let source = format!("{MINIMAL}\n[install]\nscope = \"oops\"\n");
        let error = parse_config(&source).unwrap_err();
        let rendered = error.to_string();
        assert!(rendered.contains("line"), "{rendered}");
    }

    #[test]
    fn parses_files_with_gates() {
        let source = format!(
            "{MINIMAL}\n[[files]]\nsource = \"dist/**\"\ntarget = \"{{install_dir}}/app\"\noverwrite = \"if-differs\"\nplatform = [\"windows\"]\ncomponent = \"core\"\n"
        );
        let config = parse_config(&source).unwrap();
        let file: &FileSpec = &config.files[0];
        assert_eq!(file.source, "dist/**");
        assert_eq!(file.target, "{install_dir}/app");
        assert_eq!(file.overwrite, Some(Overwrite::IfDiffers));
        assert_eq!(file.platform, vec![Platform::Windows]);
        assert_eq!(file.component.as_deref(), Some("core"));
    }

    #[test]
    fn parses_actions_with_control_flow() {
        let source = format!(
            r#"{MINIMAL}
[[actions]]
id = "stop_runtime"
type = "process.stop"
image = "AxiomRuntime.exe"
timeout-ms = 10000
on-error = "continue"

[[actions]]
id = "branch"
type = "condition"
expression = "${{old_version}} != null"
then = ["stop_runtime"]
else = []

[[actions]]
id = "check"
type = "loop"
while = "${{tries}} < 3"
steps = ["stop_runtime"]
max-iterations = 10
on-error = {{ goto = "stop_runtime" }}
"#
        );
        let config = parse_config(&source).unwrap();
        assert_eq!(config.actions.len(), 3);

        match &config.actions[0].kind {
            ActionKind::ProcessStop {
                image,
                pid_var,
                timeout_ms,
                force,
            } => {
                assert_eq!(image.as_deref(), Some("AxiomRuntime.exe"));
                assert!(pid_var.is_none());
                assert_eq!(*timeout_ms, 10000);
                assert!(!force);
            }
            other => panic!("unexpected kind: {other:?}"),
        }
        assert_eq!(config.actions[0].on_error, OnError::Continue);

        match &config.actions[1].kind {
            ActionKind::Condition {
                expression,
                then_branch,
                else_branch,
            } => {
                assert_eq!(expression, "${old_version} != null");
                assert_eq!(then_branch, &vec!["stop_runtime".to_string()]);
                assert!(else_branch.is_empty());
            }
            other => panic!("unexpected kind: {other:?}"),
        }

        match &config.actions[2].kind {
            ActionKind::Loop {
                while_expr,
                steps,
                max_iterations,
            } => {
                assert_eq!(while_expr, "${tries} < 3");
                assert_eq!(steps, &vec!["stop_runtime".to_string()]);
                assert_eq!(*max_iterations, 10);
            }
            other => panic!("unexpected kind: {other:?}"),
        }
        assert_eq!(
            config.actions[2].on_error,
            OnError::Goto("stop_runtime".to_string())
        );
    }

    #[test]
    fn parses_registry_and_environment_entries() {
        let source = format!(
            r#"{MINIMAL}
[[registry]]
root = "HKCU"
key = "Software/Axiom"
name = "InstallPath"
value = "{{install_dir}}"
type = "expand-string"
uninstall-delete = "key-if-empty"

[[environment]]
name = "PATH"
value = "{{install_dir}}/bin"
mode = "prepend"
scope = "user"
"#
        );
        let config = parse_config(&source).unwrap();
        let reg = &config.registry[0];
        assert_eq!(reg.root, rsis_ir::types::RegistryRoot::Hkcu);
        assert_eq!(reg.value, toml::Value::String("{install_dir}".to_string()));
        assert_eq!(
            reg.value_type,
            Some(rsis_ir::types::RegistryValueType::ExpandStr)
        );
        assert_eq!(reg.uninstall_delete, rsis_ir::UninstallDelete::KeyIfEmpty);
        let env = &config.environment[0];
        assert_eq!(env.name, "PATH");
        assert_eq!(env.mode, rsis_ir::types::EnvMode::Prepend);
    }

    #[test]
    fn parses_native_registry_value_types() {
        let source = format!(
            r#"{MINIMAL}
[[registry]]
root = "HKCU"
key = "Software/RsisTest/Native"
name = "Flag"
value = 7

[[registry]]
root = "HKCU"
key = "Software/RsisTest/Native"
name = "Big"
value = 4294967296
type = "qword"

[[registry]]
root = "HKCU"
key = "Software/RsisTest/Native"
name = "List"
value = ["a", "b"]

[[registry]]
root = "HKCU"
key = "Software/RsisTest/Native"
name = "Path"
value = 'C:\Apps\Axiom'
type = "expand-string"
"#
        );
        let config = parse_config(&source).unwrap();
        assert_eq!(config.registry[0].value, toml::Value::Integer(7));
        assert_eq!(
            config.registry[1].value_type,
            Some(rsis_ir::types::RegistryValueType::Qword)
        );
        assert!(matches!(config.registry[2].value, toml::Value::Array(_)));
        assert_eq!(
            config.registry[3].value,
            toml::Value::String(r"C:\Apps\Axiom".to_string())
        );
    }

    #[test]
    fn parses_hooks() {
        let source = format!(
            r#"{MINIMAL}
[[actions]]
id = "noop"
type = "log.info"
message = "hi"
function = true

[hooks]
pre-install = ["noop"]
"#
        );
        let config = parse_config(&source).unwrap();
        let hooks = config.hooks.to_ir();
        assert_eq!(hooks.len(), 1);
        assert_eq!(hooks[0].phase, rsis_ir::types::HookPhase::PreInstall);
        assert_eq!(hooks[0].actions, vec!["noop".to_string()]);
        assert!(config.actions[0].function);
    }
}
