use std::collections::BTreeMap;

use rsis_config::model::InstallerConfig;
use rsis_ir::PackageMetadata;
use rsis_ir::action::{ActionKind, ActionNode};
use rsis_ir::manifest::InstallPackage;
use rsis_ir::types::{LanguageConfig, Platform, Scope};

use crate::compile::PlanItem;
use crate::error::CompileError;
use crate::vars::substitute_static;

pub struct Emitted {
    pub package: InstallPackage,
    pub plan_items: Vec<PlanItem>,
    pub requires_elevation: bool,
}

pub fn emit(config: &InstallerConfig, target: Platform) -> Result<Emitted, CompileError> {
    let package = &config.package;
    let variables = &config.variables;
    let mut actions: Vec<ActionNode> = Vec::new();
    let mut execution: Vec<String> = Vec::new();
    let mut plan_items: Vec<PlanItem> = Vec::new();

    for action_id in &config.hooks.pre_install {
        execution.push(action_id.clone());
        plan_items.push(PlanItem {
            phase: "pre-install".to_string(),
            kind: "hook".to_string(),
            description: action_id.clone(),
            component: None,
            when: None,
        });
    }

    for (index, directory) in config.directories.iter().enumerate() {
        if !platform_matches(&directory.platform, target) {
            continue;
        }
        let id = format!("dir:{index}");
        let path = substitute(directory.path.as_str(), package, variables)?;
        actions.push(ActionNode {
            id: id.clone(),
            when: directory.when.clone(),
            on_error: Default::default(),
            retries: 0,
            retry_delay_ms: 500,
            function: false,
            platform: directory.platform.clone(),
            kind: ActionKind::CreateDirectory {
                path,
                create_all: directory.create_all,
                never_uninstall: directory.never_uninstall,
                component: directory.component.clone(),
            },
        });
        execution.push(id.clone());
        plan_items.push(PlanItem {
            phase: "directories".to_string(),
            kind: "directory.create".to_string(),
            description: directory.path.clone(),
            component: directory.component.clone(),
            when: directory.when.clone(),
        });
    }

    for (index, file) in config.files.iter().enumerate() {
        if !platform_matches(&file.platform, target) {
            continue;
        }
        let id = format!("file:{index}");
        let target_path = substitute(file.target.as_str(), package, variables)?;
        let _ = target_path;
        actions.push(ActionNode {
            id: id.clone(),
            when: file.when.clone(),
            on_error: Default::default(),
            retries: 0,
            retry_delay_ms: 500,
            function: false,
            platform: file.platform.clone(),
            kind: ActionKind::DeployFile {
                payload_id: index as u32,
            },
        });
        execution.push(id.clone());
        plan_items.push(PlanItem {
            phase: "files".to_string(),
            kind: "deploy.file".to_string(),
            description: format!("{} -> {}", file.source, file.target),
            component: file.component.clone(),
            when: file.when.clone(),
        });
    }

    for (index, shortcut) in config.shortcuts.iter().enumerate() {
        if !platform_matches(&shortcut.platform, target) {
            continue;
        }
        let id = format!("shortcut:{index}");
        actions.push(ActionNode {
            id: id.clone(),
            when: shortcut.when.clone(),
            on_error: Default::default(),
            retries: 0,
            retry_delay_ms: 500,
            function: false,
            platform: shortcut.platform.clone(),
            kind: ActionKind::CreateShortcut {
                name: shortcut.name.clone(),
                description: shortcut.description.clone(),
                target: substitute(shortcut.target.as_str(), package, variables)?,
                arguments: shortcut.arguments.clone(),
                working_dir: shortcut
                    .working_dir
                    .as_deref()
                    .map(|path| substitute(path, package, variables))
                    .transpose()?,
                icon: shortcut
                    .icon
                    .as_deref()
                    .map(|path| substitute(path, package, variables))
                    .transpose()?,
                location: shortcut.location,
                custom_location: shortcut
                    .custom_location
                    .as_deref()
                    .map(|path| substitute(path, package, variables))
                    .transpose()?,
                component: shortcut.component.clone(),
            },
        });
        execution.push(id.clone());
        plan_items.push(PlanItem {
            phase: "shortcuts".to_string(),
            kind: "shortcut.create".to_string(),
            description: shortcut.name.clone(),
            component: shortcut.component.clone(),
            when: shortcut.when.clone(),
        });
    }

    for (index, registry) in config.registry.iter().enumerate() {
        if !platform_matches(&registry.platform, target) {
            continue;
        }
        let id = format!("registry:{index}");
        let location = format!("[[registry]] #{index} value");
        let (resolved_value, resolved_type) = crate::compile::resolve_registry_value(
            &location,
            &registry.value,
            registry.value_type,
        )?;
        actions.push(ActionNode {
            id: id.clone(),
            when: registry.when.clone(),
            on_error: Default::default(),
            retries: 0,
            retry_delay_ms: 500,
            function: false,
            platform: registry.platform.clone(),
            kind: ActionKind::RegistryWrite {
                root: registry.root,
                key: registry.key.replace('/', "\\"),
                name: registry.name.clone().unwrap_or_default(),
                value: substitute(&resolved_value, package, variables)?,
                value_type: resolved_type,
                uninstall_delete: registry.uninstall_delete,
                component: registry.component.clone(),
            },
        });
        execution.push(id.clone());
        plan_items.push(PlanItem {
            phase: "registry".to_string(),
            kind: "registry.write".to_string(),
            description: format!(
                "{}\\{} = {}",
                registry.root.as_str(),
                registry.key,
                registry.value
            ),
            component: registry.component.clone(),
            when: registry.when.clone(),
        });
    }

    for (index, environment) in config.environment.iter().enumerate() {
        if !platform_matches(&environment.platform, target) {
            continue;
        }
        let id = format!("env:{index}");
        actions.push(ActionNode {
            id: id.clone(),
            when: environment.when.clone(),
            on_error: Default::default(),
            retries: 0,
            retry_delay_ms: 500,
            function: false,
            platform: environment.platform.clone(),
            kind: ActionKind::EnvironmentSet {
                name: environment.name.clone(),
                value: substitute(environment.value.as_str(), package, variables)?,
                mode: environment.mode,
                scope: environment.scope,
                component: environment.component.clone(),
            },
        });
        execution.push(id.clone());
        plan_items.push(PlanItem {
            phase: "environment".to_string(),
            kind: "environment.set".to_string(),
            description: environment.name.clone(),
            component: environment.component.clone(),
            when: environment.when.clone(),
        });
    }

    for action in &config.actions {
        if !platform_matches(&action.platform, target) {
            continue;
        }
        let kind = substitute_action_kind(&action.kind, package, variables)?;
        actions.push(ActionNode {
            id: action.id.clone(),
            when: action.when.clone(),
            on_error: action.on_error.clone(),
            retries: action.retries,
            retry_delay_ms: action.retry_delay_ms,
            function: action.function,
            platform: action.platform.clone(),
            kind,
        });
    }

    for action_id in &config.hooks.post_install {
        execution.push(action_id.clone());
        plan_items.push(PlanItem {
            phase: "post-install".to_string(),
            kind: "hook".to_string(),
            description: action_id.clone(),
            component: None,
            when: None,
        });
    }

    let requires_elevation = config.install.scope == Scope::Machine
        || config.runtime.execution_level == rsis_ir::types::ExecutionLevel::RequireAdministrator;

    let install_package = InstallPackage {
        metadata: package.clone(),
        runtime: config.runtime.clone(),
        install: config.install.clone(),
        uninstall: config.uninstall.clone(),
        upgrade: config.upgrade.clone(),
        components: config.components.clone(),
        tasks: config.tasks.clone(),
        profiles: config.profiles.clone(),
        pages: config.pages.clone(),
        actions,
        hooks: config.hooks.to_ir(),
        execution,
        language: LanguageConfig {
            default_language: config.language.default_language.clone(),
        },
    };

    Ok(Emitted {
        package: install_package,
        plan_items,
        requires_elevation,
    })
}

pub(crate) fn platform_matches(filter: &[Platform], target: Platform) -> bool {
    filter.is_empty() || filter.contains(&target)
}

fn substitute(
    text: &str,
    package: &PackageMetadata,
    variables: &BTreeMap<String, String>,
) -> Result<String, CompileError> {
    substitute_static(text, package, variables)
        .map_err(|error| CompileError::new(format!("template substitution: {error}")))
}

fn substitute_action_kind(
    kind: &ActionKind,
    package: &PackageMetadata,
    variables: &BTreeMap<String, String>,
) -> Result<ActionKind, CompileError> {
    let subst = |text: &str| substitute(text, package, variables);
    Ok(match kind {
        ActionKind::ProcessStart {
            exe,
            arguments,
            wait,
            timeout_ms,
            elevated,
            output_var,
        } => ActionKind::ProcessStart {
            exe: subst(exe)?,
            arguments: arguments.clone(),
            wait: *wait,
            timeout_ms: *timeout_ms,
            elevated: *elevated,
            output_var: output_var.clone(),
        },
        ActionKind::FileDelete {
            path,
            missing,
            restart_replace,
        } => ActionKind::FileDelete {
            path: subst(path)?,
            missing: *missing,
            restart_replace: *restart_replace,
        },
        ActionKind::FileCopy {
            source,
            target,
            overwrite,
        } => ActionKind::FileCopy {
            source: subst(source)?,
            target: subst(target)?,
            overwrite: *overwrite,
        },
        ActionKind::FileMove {
            source,
            target,
            overwrite,
        } => ActionKind::FileMove {
            source: subst(source)?,
            target: subst(target)?,
            overwrite: *overwrite,
        },
        ActionKind::FileHash { path, output_var } => ActionKind::FileHash {
            path: subst(path)?,
            output_var: output_var.clone(),
        },
        ActionKind::RegistryWrite {
            root,
            key,
            name,
            value,
            value_type,
            uninstall_delete,
            component,
        } => ActionKind::RegistryWrite {
            root: *root,
            key: key.clone(),
            name: name.clone(),
            value: subst(value)?,
            value_type: *value_type,
            uninstall_delete: *uninstall_delete,
            component: component.clone(),
        },
        ActionKind::ServiceInstall {
            name,
            display_name,
            binary_path,
            arguments,
            start,
        } => ActionKind::ServiceInstall {
            name: name.clone(),
            display_name: display_name.clone(),
            binary_path: subst(binary_path)?,
            arguments: arguments.clone(),
            start: *start,
        },
        ActionKind::DllRegister { path, component } => ActionKind::DllRegister {
            path: subst(path)?,
            component: component.clone(),
        },
        ActionKind::DllUnregister { path, component } => ActionKind::DllUnregister {
            path: subst(path)?,
            component: component.clone(),
        },
        other => other.clone(),
    })
}
