use std::collections::{BTreeMap, BTreeSet};

use rsis_config::model::InstallerConfig;

const RUNTIME_TEMPLATE_VARS: &[&str] = &[
    "install_dir",
    "home",
    "local_app_data",
    "app_data",
    "program_files",
    "program_files_x86",
    "program_files_common",
    "common_app_data",
    "desktop",
    "start_menu",
    "common_start_menu",
    "programs",
    "common_programs",
    "startup",
    "common_startup",
    "temp",
    "windows",
    "system",
];

const RUNTIME_EXPRESSION_VARS: &[&str] = &[
    "install_dir",
    "install_scope",
    "mode",
    "package_name",
    "package_id",
    "version",
    "old_version",
    "selected_components",
    "selected_tasks",
];

const BUILTIN_FUNCTIONS: &[&str] = &[
    "len",
    "contains",
    "file_exists",
    "dir_exists",
    "version_compare",
    "env",
    "trim",
    "lower",
    "upper",
];

pub fn build_variable_set(config: &InstallerConfig) -> BTreeSet<String> {
    let mut variables = BTreeSet::new();
    for name in RUNTIME_EXPRESSION_VARS {
        variables.insert((*name).to_string());
    }
    for component in &config.components {
        variables.insert(format!("component.{}", component.id));
    }
    for task in &config.tasks {
        variables.insert(format!("task.{}", task.id));
    }
    for action in &config.actions {
        match &action.kind {
            rsis_ir::ActionKind::VarSet { name, .. } => {
                variables.insert(format!("var.{name}"));
            }
            rsis_ir::ActionKind::RegistryRead { output_var, .. }
            | rsis_ir::ActionKind::FileHash { output_var, .. } => {
                variables.insert(format!("var.{output_var}"));
            }
            rsis_ir::ActionKind::ProcessStart {
                output_var: Some(output_var),
                ..
            } => {
                variables.insert(format!("var.{output_var}"));
            }
            _ => {}
        }
    }
    variables
}

pub fn builtin_functions() -> &'static [&'static str] {
    BUILTIN_FUNCTIONS
}

pub fn validate_path_template(
    template: &str,
    variables: &BTreeMap<String, String>,
    target: rsis_ir::Platform,
) -> Result<(), String> {
    for placeholder in extract_placeholders(template) {
        let known = RUNTIME_TEMPLATE_VARS.contains(&placeholder.as_str())
            || is_static_placeholder(&placeholder, variables);
        if !known {
            return Err(format!(
                "unknown path template variable '{{{placeholder}}}'"
            ));
        }
    }
    let _ = target;
    Ok(())
}

fn is_static_placeholder(placeholder: &str, variables: &BTreeMap<String, String>) -> bool {
    placeholder == "package_name"
        || placeholder == "package_id"
        || placeholder == "version"
        || variables.contains_key(placeholder)
}

pub fn substitute_static(
    template: &str,
    package: &rsis_ir::PackageMetadata,
    variables: &BTreeMap<String, String>,
) -> Result<String, String> {
    let mut result = String::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            return Err("unbalanced '{{' in path template".to_string());
        };
        let placeholder = &after[..end];
        if placeholder.is_empty() || placeholder.contains('{') {
            return Err(format!(
                "malformed template placeholder '{{{{{placeholder}}}}}'"
            ));
        }
        let replacement = match placeholder {
            "package_name" => Some(package.name.clone()),
            "package_id" => Some(package.id.clone()),
            "version" => Some(package.version.to_string()),
            _ => variables.get(placeholder).cloned(),
        };
        if let Some(value) = replacement {
            result.push_str(&rest[..start]);
            result.push_str(&value);
        } else {
            result.push_str(&rest[..start + end + 2]);
        }
        rest = &rest[start + 1 + end + 1..];
    }
    result.push_str(rest);
    Ok(result)
}

fn extract_placeholders(template: &str) -> Vec<String> {
    let mut placeholders = Vec::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        if let Some(end) = after.find('}') {
            let placeholder = &after[..end];
            if !placeholder.is_empty() && !placeholder.contains('{') && !placeholder.contains(' ') {
                placeholders.push(placeholder.to_string());
            }
            rest = &rest[start + 1 + end + 1..];
        } else {
            break;
        }
    }
    placeholders
}

#[cfg(test)]
mod tests {
    use super::*;

    fn variables() -> BTreeMap<String, String> {
        let mut variables = BTreeMap::new();
        variables.insert("company".to_string(), "Example".to_string());
        variables
    }

    #[test]
    fn accepts_known_runtime_and_static_placeholders() {
        assert!(
            validate_path_template(
                "{install_dir}/bin",
                &variables(),
                rsis_ir::Platform::Windows
            )
            .is_ok()
        );
        assert!(
            validate_path_template(
                "{package_name}-{version}",
                &variables(),
                rsis_ir::Platform::Windows
            )
            .is_ok()
        );
        assert!(
            validate_path_template("{company}/app", &variables(), rsis_ir::Platform::Windows)
                .is_ok()
        );
    }

    #[test]
    fn rejects_unknown_placeholder() {
        assert!(
            validate_path_template("{nope}/bin", &variables(), rsis_ir::Platform::Windows).is_err()
        );
    }

    #[test]
    fn substitutes_build_variables_only() {
        let package = rsis_ir::PackageMetadata {
            id: "com.example.ax".into(),
            name: "Ax".into(),
            version: rsis_ir::Version::new(1, 2, 3, 0),
            publisher: String::new(),
            description: String::new(),
            url: String::new(),
        };
        let result =
            substitute_static("{company}/{package_name}-{version}", &package, &variables())
                .unwrap();
        assert_eq!(result, "Example/Ax-1.2.3");
        let result = substitute_static("{install_dir}/bin", &package, &variables()).unwrap();
        assert_eq!(result, "{install_dir}/bin");
    }

    #[test]
    fn rejects_unbalanced_braces() {
        let package = test_package();
        assert!(substitute_static("{company", &package, &variables()).is_err());
    }

    #[test]
    fn leaves_plain_text_untouched() {
        let package = test_package();
        assert_eq!(
            substitute_static("C:\\Apps\\Axiom", &package, &variables()).unwrap(),
            "C:\\Apps\\Axiom"
        );
    }

    fn test_package() -> rsis_ir::PackageMetadata {
        rsis_ir::PackageMetadata {
            id: "com.example.ax".into(),
            name: "Ax".into(),
            version: rsis_ir::Version::new(1, 0, 0, 0),
            publisher: String::new(),
            description: String::new(),
            url: String::new(),
        }
    }
}
