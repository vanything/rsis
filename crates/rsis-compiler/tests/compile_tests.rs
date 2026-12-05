use rsis_config::parse_config;
use rsis_ir::action::ActionKind;
use rsis_ir::types::{HookPhase, Platform, RegistryRoot};

const BASE: &str = r#"
[package]
id = "com.example.axiom"
name = "Axiom"
version = "1.2.3"
publisher = "Example"
"#;

const FULL: &str = r#"
[package]
id = "com.example.axiom"
name = "Axiom"
version = "1.2.3"

[variables]
company = "Example"

[[components]]
id = "core"
name = "Core"
required = true

[[components]]
id = "cli"
name = "CLI"
dependencies = ["core"]
default = true

[[tasks]]
id = "desktop_shortcut"
name = "Desktop shortcut"
default = true

[[directories]]
path = "{install_dir}/data"

[[files]]
source = "dist/**"
target = "{company}/app"
component = "core"

[[shortcuts]]
name = "Axiom"
target = "{install_dir}/Axiom.exe"
location = "desktop"
when = "${task.desktop_shortcut}"

[[registry]]
root = "HKCU"
key = "Software/Axiom"
name = "InstallPath"
value = "{install_dir}"

[[environment]]
name = "PATH"
value = "{install_dir}/bin"
mode = "prepend"

[[actions]]
id = "stop_old"
type = "process.stop"
image = "Axiom.exe"

[[actions]]
id = "greet"
type = "log.info"
message = "installing ${package_name}"

[hooks]
pre-install = ["stop_old"]
post-install = ["greet"]
"#;

#[test]
fn compiles_full_config_and_orders_execution() {
    let config = parse_config(FULL).unwrap();
    let compiled = rsis_compiler::compile(&config, Platform::Windows).unwrap();

    let ids = compiled.package.execution.clone();
    assert_eq!(ids.first().map(String::as_str), Some("stop_old"));
    assert_eq!(ids.last().map(String::as_str), Some("greet"));
    assert!(ids.contains(&"dir:0".to_string()));
    assert!(ids.contains(&"file:0".to_string()));
    assert!(ids.contains(&"shortcut:0".to_string()));
    assert!(ids.contains(&"registry:0".to_string()));
    assert!(ids.contains(&"env:0".to_string()));
    assert!(ids.windows(2).any(|pair| pair == ["dir:0", "file:0"]));
    assert!(ids.windows(2).any(|pair| pair == ["env:0", "greet"]));

    let shortcut = compiled
        .package
        .actions
        .iter()
        .find(|action| action.id == "shortcut:0")
        .unwrap();
    assert_eq!(shortcut.when.as_deref(), Some("${task.desktop_shortcut}"));
    match &shortcut.kind {
        ActionKind::CreateShortcut { location, .. } => {
            assert_eq!(*location, rsis_ir::types::ShortcutLocation::Desktop);
        }
        other => panic!("unexpected kind: {other:?}"),
    }

    let file = compiled
        .package
        .actions
        .iter()
        .find(|action| action.id == "file:0")
        .unwrap();
    match &file.kind {
        ActionKind::DeployFile { payload_id } => assert_eq!(*payload_id, 0),
        other => panic!("unexpected kind: {other:?}"),
    }
}

#[test]
fn substitutes_build_variables_into_ir() {
    let config = parse_config(FULL).unwrap();
    let compiled = rsis_compiler::compile(&config, Platform::Windows).unwrap();
    let environment = compiled
        .package
        .actions
        .iter()
        .find(|action| action.id == "env:0")
        .unwrap();
    match &environment.kind {
        ActionKind::EnvironmentSet { value, .. } => {
            assert_eq!(value, "{install_dir}/bin");
        }
        other => panic!("unexpected kind: {other:?}"),
    }
}

#[test]
fn plan_covers_all_sections() {
    let config = parse_config(FULL).unwrap();
    let compiled = rsis_compiler::compile(&config, Platform::Windows).unwrap();
    let phases: Vec<String> = compiled
        .plan
        .items
        .iter()
        .map(|item| item.phase.clone())
        .collect();
    assert!(phases.contains(&"pre-install".to_string()));
    assert!(phases.contains(&"directories".to_string()));
    assert!(phases.contains(&"files".to_string()));
    assert!(phases.contains(&"shortcuts".to_string()));
    assert!(phases.contains(&"registry".to_string()));
    assert!(phases.contains(&"environment".to_string()));
    assert!(phases.contains(&"post-install".to_string()));
}

#[test]
fn rejects_registry_on_linux() {
    let config = parse_config(BASE).unwrap();
    let config = {
        let mut config = config;
        config.registry.push(rsis_config::model::RegistrySpec {
            root: RegistryRoot::Hkcu,
            key: "Software/Axiom".to_string(),
            name: None,
            value: toml::Value::String("x".to_string()),
            value_type: None,
            uninstall_delete: rsis_ir::UninstallDelete::Value,
            component: None,
            when: None,
            platform: vec![],
        });
        config
    };
    let error = rsis_compiler::compile(&config, Platform::Linux).unwrap_err();
    assert!(error.to_string().contains("unavailable on linux"));
}

#[test]
fn rejects_hklm_with_user_scope() {
    let source = format!(
        "{BASE}\n[install]\nscope = \"user\"\n\n[[registry]]\nroot = \"HKLM\"\nkey = \"Software/Axiom\"\nvalue = \"x\"\n"
    );
    let config = parse_config(&source).unwrap();
    let error = rsis_compiler::compile(&config, Platform::Windows).unwrap_err();
    assert!(error.to_string().contains("machine"));
}

#[test]
fn rejects_machine_scope_without_elevation() {
    let source = format!("{BASE}\n[install]\nscope = \"machine\"\n");
    let config = parse_config(&source).unwrap();
    let error = rsis_compiler::compile(&config, Platform::Windows).unwrap_err();
    assert!(error.to_string().contains("execution-level"));
}

#[test]
fn rejects_component_dependency_cycle() {
    let source = format!(
        "{BASE}\n[[components]]\nid = \"a\"\nname = \"A\"\ndependencies = [\"b\"]\n\n[[components]]\nid = \"b\"\nname = \"B\"\ndependencies = [\"a\"]\n"
    );
    let config = parse_config(&source).unwrap();
    let error = rsis_compiler::compile(&config, Platform::Windows).unwrap_err();
    assert!(error.to_string().contains("cycle"));
}

#[test]
fn rejects_asymmetric_conflict() {
    let source = format!(
        "{BASE}\n[[components]]\nid = \"a\"\nname = \"A\"\nconflicts = [\"b\"]\n\n[[components]]\nid = \"b\"\nname = \"B\"\n"
    );
    let config = parse_config(&source).unwrap();
    let error = rsis_compiler::compile(&config, Platform::Windows).unwrap_err();
    assert!(error.to_string().contains("both sides"));
}

#[test]
fn rejects_unknown_expression_variable() {
    let source = format!(
        "{BASE}\n[[actions]]\nid = \"bad\"\ntype = \"assert\"\nexpression = \"${{missing}} == 1\"\nmessage = \"no\"\n"
    );
    let config = parse_config(&source).unwrap();
    let error = rsis_compiler::compile(&config, Platform::Windows).unwrap_err();
    assert!(error.to_string().contains("unknown variable"));
}

#[test]
fn rejects_unknown_expression_function() {
    let source = format!(
        "{BASE}\n[[actions]]\nid = \"bad\"\ntype = \"assert\"\nexpression = \"bogus(1)\"\n"
    );
    let config = parse_config(&source).unwrap();
    let error = rsis_compiler::compile(&config, Platform::Windows).unwrap_err();
    assert!(error.to_string().contains("unknown function"));
}

#[test]
fn rejects_duplicate_action_ids() {
    let source = format!(
        "{BASE}\n[[actions]]\nid = \"same\"\ntype = \"log.info\"\nmessage = \"a\"\n\n[[actions]]\nid = \"same\"\ntype = \"log.warning\"\nmessage = \"b\"\n"
    );
    let config = parse_config(&source).unwrap();
    assert!(rsis_compiler::compile(&config, Platform::Windows).is_err());
}

#[test]
fn rejects_invalid_dword_value() {
    let source = format!(
        "{BASE}\n[[registry]]\nroot = \"HKCU\"\nkey = \"Software/Axiom\"\nvalue = \"not-a-number\"\ntype = \"dword\"\n"
    );
    let config = parse_config(&source).unwrap();
    let error = rsis_compiler::compile(&config, Platform::Windows).unwrap_err();
    assert!(error.to_string().contains("dword"));
}

#[test]
fn rejects_signing_in_m1() {
    let source = format!("{BASE}\n[build]\nsign = true\n");
    let config = parse_config(&source).unwrap();
    let error = rsis_compiler::compile(&config, Platform::Windows).unwrap_err();
    assert!(error.to_string().contains("sign"));
}

#[test]
fn rejects_unknown_path_placeholder() {
    let source =
        format!("{BASE}\n[[files]]\nsource = \"dist/**\"\ntarget = \"{{bogus_var}}/app\"\n");
    let config = parse_config(&source).unwrap();
    let error = rsis_compiler::compile(&config, Platform::Windows).unwrap_err();
    assert!(error.to_string().contains("unknown path template"));
}

#[test]
fn service_actions_are_windows_only() {
    let source = format!(
        "{BASE}\n[[actions]]\nid = \"svc\"\ntype = \"service.start\"\nname = \"AxiomService\"\n"
    );
    let config = parse_config(&source).unwrap();
    let compiled = rsis_compiler::compile(&config, Platform::Windows).unwrap();
    assert!(compiled.warnings.is_empty());
    let error = rsis_compiler::compile(&config, Platform::Linux).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("service actions are unavailable")
    );
}

#[test]
fn shared_files_and_dll_registration_are_windows_only() {
    let source = format!(
        "{BASE}\n[[files]]\nsource = \"dist/**\"\nshared = true\n\n[[actions]]\nid = \"reg\"\ntype = \"dll.register\"\npath = \"{{install_dir}}/lib.dll\"\n"
    );
    let config = parse_config(&source).unwrap();
    assert!(rsis_compiler::compile(&config, Platform::Windows).is_ok());
    let error = rsis_compiler::compile(&config, Platform::Linux).unwrap_err();
    assert!(error.to_string().contains("shared is unavailable"));
}

#[test]
fn platform_filters_drop_foreign_entries() {
    let source = format!(
        "{BASE}\n[[registry]]\nroot = \"HKCU\"\nkey = \"Software/Axiom\"\nvalue = \"x\"\nplatform = [\"windows\"]\n"
    );
    let config = parse_config(&source).unwrap();
    let compiled = rsis_compiler::compile(&config, Platform::Linux).unwrap();
    assert!(
        compiled
            .package
            .actions
            .iter()
            .all(|action| action.id != "registry:0")
    );
}

#[test]
fn static_variables_resolve_in_paths() {
    let source = format!(
        "{BASE}\n[variables]\ncompany = \"Example\"\n\n[[directories]]\npath = \"{{company}}/data\"\n"
    );
    let config = parse_config(&source).unwrap();
    let compiled = rsis_compiler::compile(&config, Platform::Windows).unwrap();
    let directory = compiled
        .package
        .actions
        .iter()
        .find(|action| action.id == "dir:0")
        .unwrap();
    match &directory.kind {
        ActionKind::CreateDirectory { path, .. } => {
            assert_eq!(path, "Example/data");
        }
        other => panic!("unexpected kind: {other:?}"),
    }
}

#[test]
fn hooks_are_preserved_in_ir() {
    let config = parse_config(FULL).unwrap();
    let compiled = rsis_compiler::compile(&config, Platform::Windows).unwrap();
    assert!(
        compiled
            .package
            .hooks
            .iter()
            .any(|hook| hook.phase == HookPhase::PreInstall)
    );
    assert!(
        compiled
            .package
            .hooks
            .iter()
            .any(|hook| hook.phase == HookPhase::PostInstall)
    );
}

#[test]
fn converts_native_registry_values_to_ir() {
    let source = format!(
        r#"{BASE}
[[registry]]
root = "HKCU"
key = "Software/RsisTest/Native"
name = "Count"
value = 42

[[registry]]
root = "HKCU"
key = "Software/RsisTest/Native"
name = "List"
value = ["a", "b"]
"#
    );
    let config = parse_config(&source).unwrap();
    let compiled = rsis_compiler::compile(&config, Platform::Windows).unwrap();
    let count = compiled
        .package
        .actions
        .iter()
        .find(|action| action.id == "registry:0")
        .unwrap();
    match &count.kind {
        ActionKind::RegistryWrite {
            value, value_type, ..
        } => {
            assert_eq!(value, "42");
            assert_eq!(*value_type, rsis_ir::types::RegistryValueType::Dword);
        }
        other => panic!("unexpected kind: {other:?}"),
    }
    let list = compiled
        .package
        .actions
        .iter()
        .find(|action| action.id == "registry:1")
        .unwrap();
    match &list.kind {
        ActionKind::RegistryWrite {
            value, value_type, ..
        } => {
            assert_eq!(value, "a\u{0}b");
            assert_eq!(*value_type, rsis_ir::types::RegistryValueType::MultiStr);
        }
        other => panic!("unexpected kind: {other:?}"),
    }
}

#[test]
fn hooks_table_populates_execution_order() {
    let source = format!(
        r#"{BASE}
[[actions]]
id = "greet"
type = "log.info"
message = "hi"

[hooks]
pre-install = ["greet"]
post-install = ["greet"]
"#
    );
    let config = parse_config(&source).unwrap();
    let compiled = rsis_compiler::compile(&config, Platform::Windows).unwrap();
    let hooks = &compiled.package.hooks;
    assert_eq!(hooks.len(), 2);
    assert_eq!(
        compiled.package.execution.first().map(String::as_str),
        Some("greet")
    );
    assert_eq!(
        compiled.package.execution.last().map(String::as_str),
        Some("greet")
    );
}

#[test]
fn rejects_unknown_hook_action() {
    let source = format!(
        r#"{BASE}
[hooks]
pre-install = ["missing_action"]
"#
    );
    let config = parse_config(&source).unwrap();
    let error = rsis_compiler::compile(&config, Platform::Windows).unwrap_err();
    assert!(error.to_string().contains("unknown action"), "{error}");
}

#[test]
fn rejects_registry_value_type_mismatch() {
    let source = format!(
        r#"{BASE}
[[registry]]
root = "HKCU"
key = "Software/RsisTest/Native"
name = "Bad"
value = ["a", "b"]
type = "dword"
"#
    );
    let config = parse_config(&source).unwrap();
    assert!(rsis_compiler::compile(&config, Platform::Windows).is_err());
}

#[test]
fn rejects_license_page_without_source() {
    let source = format!(
        r#"{BASE}
[[pages]]
id = "license"
type = "license"
"#
    );
    let config = parse_config(&source).unwrap();
    let error = rsis_compiler::compile(&config, Platform::Windows).unwrap_err();
    assert!(error.to_string().contains("license"), "{error}");
}
