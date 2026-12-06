use rsis_config::model::InstallerConfig;
use rsis_ir::types::Platform;

use crate::capability::CapabilityTarget;
use crate::emit::{Emitted, emit};
use crate::error::{CompileError, CompilerWarning};
use crate::expr_check::validate_expression;
use crate::vars::{build_variable_set, substitute_static, validate_path_template};

#[derive(Debug)]
pub struct Compiled {
    pub package: rsis_ir::InstallPackage,
    pub plan: ChangePlan,
    pub warnings: Vec<CompilerWarning>,
}

#[derive(Debug)]
pub struct ChangePlan {
    pub items: Vec<PlanItem>,
    pub requires_elevation: bool,
}

#[derive(Debug)]
pub struct PlanItem {
    pub phase: String,
    pub kind: String,
    pub description: String,
    pub component: Option<String>,
    pub when: Option<String>,
}

pub fn compile(config: &InstallerConfig, target: Platform) -> Result<Compiled, CompileError> {
    validate_build_config(config)?;
    validate_unique_ids(config)?;
    validate_components(config)?;
    validate_profiles(config)?;
    validate_hooks(config)?;
    validate_pages(config)?;
    validate_registry_values(config)?;

    let variables = build_variable_set(config);
    validate_expressions(config, &variables)?;
    let capability = CapabilityTarget::new(target);
    validate_capabilities(config, &capability)?;
    validate_path_templates(config, target)?;

    let Emitted {
        package,
        plan_items,
        requires_elevation,
    } = emit(config, target)?;
    let warnings = collect_warnings(config, target);

    Ok(Compiled {
        package,
        plan: ChangePlan {
            items: plan_items,
            requires_elevation,
        },
        warnings,
    })
}

fn validate_build_config(config: &InstallerConfig) -> Result<(), CompileError> {
    if config.build.sign {
        return Err(CompileError::new(
            "[build] sign = true is not supported in milestone 1 (see docs/package-format.md)",
        ));
    }
    if !(1..=22).contains(&config.build.compression_level) {
        return Err(CompileError::new(format!(
            "[build] compression-level {} out of range 1..=22",
            config.build.compression_level
        )));
    }
    if config.upgrade.mode == rsis_ir::types::UpgradeMode::SideBySide {
        return Err(CompileError::new(
            "[upgrade] mode = \"side-by-side\" is reserved for milestone 2",
        ));
    }
    Ok(())
}

fn validate_unique_ids(config: &InstallerConfig) -> Result<(), CompileError> {
    check_unique(
        "component",
        config
            .components
            .iter()
            .map(|component| component.id.as_str()),
    )?;
    check_unique("task", config.tasks.iter().map(|task| task.id.as_str()))?;
    check_unique("profile", config.profiles.iter().map(|p| p.id.as_str()))?;
    check_unique("page", config.pages.iter().map(|page| page.id.as_str()))?;
    check_unique("action", config.actions.iter().map(|a| a.id.as_str()))?;
    for (index, action) in config.actions.iter().enumerate() {
        for prefix in ["dir:", "file:", "shortcut:", "registry:", "env:"] {
            if action.id.starts_with(prefix) {
                return Err(CompileError::new(format!(
                    "[[actions]] #{index}: id '{0}' uses a reserved generated prefix",
                    action.id
                )));
            }
        }
    }
    Ok(())
}

fn check_unique<'a>(kind: &str, ids: impl Iterator<Item = &'a str>) -> Result<(), CompileError> {
    let mut seen = std::collections::BTreeSet::new();
    for id in ids {
        if !seen.insert(id.to_string()) {
            return Err(CompileError::new(format!("duplicate {kind} id '{id}'")));
        }
    }
    Ok(())
}

fn validate_components(config: &InstallerConfig) -> Result<(), CompileError> {
    let ids: std::collections::BTreeSet<String> = config
        .components
        .iter()
        .map(|component| component.id.clone())
        .collect();
    for component in &config.components {
        for dependency in &component.dependencies {
            if !ids.contains(dependency) {
                return Err(CompileError::new(format!(
                    "component '{}' depends on unknown component '{dependency}'",
                    component.id
                )));
            }
        }
        for conflict in &component.conflicts {
            if !ids.contains(conflict) {
                return Err(CompileError::new(format!(
                    "component '{}' conflicts with unknown component '{conflict}'",
                    component.id
                )));
            }
            let mirror = config.components.iter().find(|other| other.id == *conflict);
            match mirror {
                Some(mirror) => {
                    if !mirror.conflicts.contains(&component.id) {
                        return Err(CompileError::new(format!(
                            "conflict between '{}' and '{}' must be declared on both sides",
                            component.id, conflict
                        )));
                    }
                }
                None => unreachable!(),
            }
        }
    }
    detect_cycles(config)?;
    Ok(())
}

fn detect_cycles(config: &InstallerConfig) -> Result<(), CompileError> {
    for component in &config.components {
        let mut stack = vec![component.id.clone()];
        let mut visited = vec![component.id.clone()];
        while let Some(current) = stack.pop() {
            let node = config
                .components
                .iter()
                .find(|other| other.id == current)
                .expect("validated above");
            for dependency in &node.dependencies {
                if dependency == &component.id {
                    return Err(CompileError::new(format!(
                        "component dependency cycle involving '{}'",
                        component.id
                    )));
                }
                if !visited.contains(dependency) {
                    visited.push(dependency.clone());
                    stack.push(dependency.clone());
                }
            }
        }
    }
    Ok(())
}

fn validate_profiles(config: &InstallerConfig) -> Result<(), CompileError> {
    let component_ids: std::collections::BTreeSet<String> = config
        .components
        .iter()
        .map(|component| component.id.clone())
        .collect();
    let task_ids: std::collections::BTreeSet<String> =
        config.tasks.iter().map(|task| task.id.clone()).collect();
    for profile in &config.profiles {
        for component in &profile.components {
            if !component_ids.contains(component) {
                return Err(CompileError::new(format!(
                    "profile '{}' selects unknown component '{component}'",
                    profile.id
                )));
            }
        }
        for task in &profile.tasks {
            if !task_ids.contains(task) {
                return Err(CompileError::new(format!(
                    "profile '{}' selects unknown task '{task}'",
                    profile.id
                )));
            }
        }
    }
    Ok(())
}

fn validate_hooks(config: &InstallerConfig) -> Result<(), CompileError> {
    let action_ids: std::collections::BTreeSet<&str> = config
        .actions
        .iter()
        .map(|action| action.id.as_str())
        .collect();
    for (phase, actions) in config.hooks.phases() {
        let phase_name = match phase {
            rsis_ir::types::HookPhase::PreInstall => "pre-install",
            rsis_ir::types::HookPhase::PostInstall => "post-install",
            rsis_ir::types::HookPhase::PreUninstall => "pre-uninstall",
            rsis_ir::types::HookPhase::PostUninstall => "post-uninstall",
            rsis_ir::types::HookPhase::OnUpgrade => "on-upgrade",
            rsis_ir::types::HookPhase::OnError => "on-error",
            rsis_ir::types::HookPhase::OnSuccess => "on-success",
        };
        for id in actions {
            if !action_ids.contains(id.as_str()) {
                return Err(CompileError::new(format!(
                    "[hooks] {phase_name} references unknown action '{id}'"
                )));
            }
        }
    }
    Ok(())
}

fn validate_entry_components(config: &InstallerConfig) -> Result<(), CompileError> {
    let component_ids: std::collections::BTreeSet<String> = config
        .components
        .iter()
        .map(|component| component.id.clone())
        .collect();
    let check = |component: &Option<String>, location: &str| -> Result<(), CompileError> {
        if let Some(component) = component
            && !component_ids.contains(component)
        {
            return Err(CompileError::new(format!(
                "{location} references unknown component '{component}'"
            )));
        }
        Ok(())
    };
    for (index, file) in config.files.iter().enumerate() {
        check(&file.component, &format!("[[files]] #{index}"))?;
    }
    for (index, directory) in config.directories.iter().enumerate() {
        check(&directory.component, &format!("[[directories]] #{index}"))?;
    }
    for (index, shortcut) in config.shortcuts.iter().enumerate() {
        check(&shortcut.component, &format!("[[shortcuts]] #{index}"))?;
    }
    for (index, registry) in config.registry.iter().enumerate() {
        check(&registry.component, &format!("[[registry]] #{index}"))?;
    }
    for (index, environment) in config.environment.iter().enumerate() {
        check(&environment.component, &format!("[[environment]] #{index}"))?;
    }
    Ok(())
}

fn validate_pages(config: &InstallerConfig) -> Result<(), CompileError> {
    for page in &config.pages {
        if page.page_type == rsis_ir::types::PageType::License
            && page
                .source
                .as_deref()
                .is_none_or(|source| source.trim().is_empty())
        {
            return Err(CompileError::new(format!(
                "[[pages]] '{}': license pages require a source file",
                page.id
            )));
        }
    }
    Ok(())
}
fn validate_registry_values(config: &InstallerConfig) -> Result<(), CompileError> {
    for (index, entry) in config.registry.iter().enumerate() {
        let location = format!(
            "[[registry]] #{index} ({}\\{})",
            entry.root.as_str(),
            entry.key
        );
        resolve_registry_value(&location, &entry.value, entry.value_type)?;
    }
    Ok(())
}

pub(crate) fn resolve_registry_value(
    location: &str,
    value: &toml::Value,
    declared: Option<rsis_ir::types::RegistryValueType>,
) -> Result<(String, rsis_ir::types::RegistryValueType), CompileError> {
    use rsis_ir::types::RegistryValueType as ValueType;
    use toml::Value;
    match value {
        Value::String(text) => {
            let value_type = declared.unwrap_or(ValueType::Str);
            match value_type {
                ValueType::Dword => {
                    text.trim().parse::<u32>().map_err(|error| {
                        CompileError::new(format!(
                            "{location}: dword value '{text}' is not a u32 ({error})"
                        ))
                    })?;
                }
                ValueType::Qword => {
                    text.trim().parse::<u64>().map_err(|error| {
                        CompileError::new(format!(
                            "{location}: qword value '{text}' is not a u64 ({error})"
                        ))
                    })?;
                }
                ValueType::MultiStr => {
                    return Err(CompileError::new(format!(
                        "{location}: use an array of strings for type = \"multi-string\""
                    )));
                }
                _ => {}
            }
            Ok((text.clone(), value_type))
        }
        Value::Integer(number) => {
            if *number < 0 {
                return Err(CompileError::new(format!(
                    "{location}: registry integers must be non-negative"
                )));
            }
            match declared.unwrap_or(ValueType::Dword) {
                ValueType::Dword => {
                    let value = u32::try_from(*number).map_err(|_| {
                        CompileError::new(format!(
                            "{location}: {number} does not fit in a dword (use type = \"qword\")"
                        ))
                    })?;
                    Ok((value.to_string(), ValueType::Dword))
                }
                ValueType::Qword => Ok((number.to_string(), ValueType::Qword)),
                other => Err(CompileError::new(format!(
                    "{location}: integer values are not valid for type \"{other:?}\""
                ))),
            }
        }
        Value::Array(items) => {
            if !matches!(declared, None | Some(ValueType::MultiStr)) {
                return Err(CompileError::new(format!(
                    "{location}: arrays are only valid for type = \"multi-string\""
                )));
            }
            let mut parts = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    Value::String(text) => parts.push(text.clone()),
                    _ => {
                        return Err(CompileError::new(format!(
                            "{location}: multi-string arrays must contain only strings"
                        )));
                    }
                }
            }
            Ok((parts.join("\u{0}"), ValueType::MultiStr))
        }
        other => Err(CompileError::new(format!(
            "{location}: unsupported TOML value type '{}' for a registry value",
            other.type_str()
        ))),
    }
}
fn validate_expressions(
    config: &InstallerConfig,
    variables: &std::collections::BTreeSet<String>,
) -> Result<(), CompileError> {
    let mut sources: Vec<(String, String)> = Vec::new();
    for (index, file) in config.files.iter().enumerate() {
        if let Some(when) = &file.when {
            sources.push((format!("[[files]] #{index} when"), when.clone()));
        }
    }
    for (index, directory) in config.directories.iter().enumerate() {
        if let Some(when) = &directory.when {
            sources.push((format!("[[directories]] #{index} when"), when.clone()));
        }
    }
    for (index, shortcut) in config.shortcuts.iter().enumerate() {
        if let Some(when) = &shortcut.when {
            sources.push((format!("[[shortcuts]] #{index} when"), when.clone()));
        }
    }
    for (index, registry) in config.registry.iter().enumerate() {
        if let Some(when) = &registry.when {
            sources.push((format!("[[registry]] #{index} when"), when.clone()));
        }
    }
    for (index, environment) in config.environment.iter().enumerate() {
        if let Some(when) = &environment.when {
            sources.push((format!("[[environment]] #{index} when"), when.clone()));
        }
    }
    for action in &config.actions {
        if let rsis_ir::ActionKind::Loop { max_iterations, .. } = &action.kind
            && (*max_iterations == 0 || *max_iterations > 10_000)
        {
            return Err(CompileError::new(format!(
                "action '{}': loop max-iterations must be 1..=10000",
                action.id
            )));
        }
        if let Some(when) = &action.when {
            sources.push((format!("action '{}' when", action.id), when.clone()));
        }
        collect_action_expressions(&action.kind, &mut |expression| {
            sources.push((format!("action '{}'", action.id), expression.to_string()));
        });
    }
    for (context, source) in sources {
        validate_expression(&source, variables)
            .map_err(|error| CompileError::new(format!("{context}: {error}")))?;
    }
    Ok(())
}

fn collect_action_expressions(kind: &rsis_ir::ActionKind, sink: &mut dyn FnMut(&str)) {
    use rsis_ir::ActionKind::*;
    match kind {
        Condition { expression, .. } | Switch { expression, .. } | Assert { expression, .. } => {
            sink(expression)
        }
        Loop { while_expr, .. } => sink(while_expr),
        Foreach { items, .. } => sink(items),
        _ => {}
    }
}

fn validate_capabilities(
    config: &InstallerConfig,
    capability: &CapabilityTarget,
) -> Result<(), CompileError> {
    use crate::emit::platform_matches;
    validate_entry_components(config)?;
    for (index, registry) in config.registry.iter().enumerate() {
        if !platform_matches(&registry.platform, capability.platform) {
            continue;
        }
        if !capability.registry() {
            return Err(CompileError::new(format!(
                "[[registry]] #{index}: registry is unavailable on {}",
                capability.platform.as_str()
            )));
        }
        if config.install.scope == rsis_ir::types::Scope::User
            && matches!(
                registry.root,
                rsis_ir::types::RegistryRoot::Hklm
                    | rsis_ir::types::RegistryRoot::Hkcr
                    | rsis_ir::types::RegistryRoot::Hku
                    | rsis_ir::types::RegistryRoot::Hkcc
            )
        {
            return Err(CompileError::new(format!(
                "[[registry]] #{index}: root {} requires install scope = \"machine\"",
                registry.root.as_str()
            )));
        }
    }
    for (index, environment) in config.environment.iter().enumerate() {
        if !platform_matches(&environment.platform, capability.platform) {
            continue;
        }
        if environment.scope == rsis_ir::types::Scope::Machine && !capability.machine_environment()
        {
            return Err(CompileError::new(format!(
                "[[environment]] #{index}: machine-scope environment is unavailable on {}",
                capability.platform.as_str()
            )));
        }
    }
    for (index, file) in config.files.iter().enumerate() {
        if !platform_matches(&file.platform, capability.platform) {
            continue;
        }
        if file.restart_replace && !capability.reboot_replace() {
            return Err(CompileError::new(format!(
                "[[files]] #{index}: restart_replace is unavailable on {}",
                capability.platform.as_str()
            )));
        }
        if file.shared && !capability.shared_files() {
            return Err(CompileError::new(format!(
                "[[files]] #{index}: shared is unavailable on {}",
                capability.platform.as_str()
            )));
        }
    }
    if config.install.scope == rsis_ir::types::Scope::Machine
        && config.runtime.execution_level == rsis_ir::types::ExecutionLevel::AsInvoker
    {
        return Err(CompileError::new(
            "[install] scope = \"machine\" requires runtime execution-level \"require-administrator\" or \"highest-available\"",
        ));
    }
    for profile in &config.profiles {
        if profile.scope == Some(rsis_ir::types::Scope::Machine)
            && config.runtime.execution_level == rsis_ir::types::ExecutionLevel::AsInvoker
        {
            return Err(CompileError::new(format!(
                "profile '{}' selects machine scope but runtime execution-level is as-invoker",
                profile.id
            )));
        }
    }
    for action in &config.actions {
        use rsis_ir::ActionKind::*;
        let location = format!("action '{}'", action.id);
        if !platform_matches(&action.platform, capability.platform) {
            continue;
        }
        match &action.kind {
            RegistryWrite { .. } | RegistryRead { .. } | RegistryDelete { .. } => {
                if !capability.registry() {
                    return Err(CompileError::new(format!(
                        "{location}: registry is unavailable on {}",
                        capability.platform.as_str()
                    )));
                }
            }
            FileDelete {
                restart_replace: true,
                ..
            } if !capability.reboot_replace() => {
                return Err(CompileError::new(format!(
                    "{location}: restart_replace is unavailable on {}",
                    capability.platform.as_str()
                )));
            }
            ServiceInstall { .. }
            | ServiceStart { .. }
            | ServiceStop { .. }
            | ServiceRemove { .. }
                if !capability.services() =>
            {
                return Err(CompileError::new(format!(
                    "{location}: service actions are unavailable on {}",
                    capability.platform.as_str()
                )));
            }
            DllRegister { .. } | DllUnregister { .. } if !capability.dll_registration() => {
                return Err(CompileError::new(format!(
                    "{location}: DLL registration is unavailable on {}",
                    capability.platform.as_str()
                )));
            }
            _ => {}
        }
    }
    Ok(())
}

fn validate_path_templates(config: &InstallerConfig, target: Platform) -> Result<(), CompileError> {
    let mut templates: Vec<(String, String)> = Vec::new();
    for (index, file) in config.files.iter().enumerate() {
        templates.push((format!("[[files]] #{index} target"), file.target.clone()));
    }
    for (index, directory) in config.directories.iter().enumerate() {
        templates.push((
            format!("[[directories]] #{index} path"),
            directory.path.clone(),
        ));
    }
    for (index, shortcut) in config.shortcuts.iter().enumerate() {
        templates.push((
            format!("[[shortcuts]] #{index} target"),
            shortcut.target.clone(),
        ));
        if let Some(custom) = &shortcut.custom_location {
            templates.push((
                format!("[[shortcuts]] #{index} custom_location"),
                custom.clone(),
            ));
        }
    }
    for (index, registry) in config.registry.iter().enumerate() {
        let location = format!("[[registry]] #{index} value");
        let (text, _) = resolve_registry_value(&location, &registry.value, registry.value_type)?;
        templates.push((location, text));
    }
    for (index, environment) in config.environment.iter().enumerate() {
        templates.push((
            format!("[[environment]] #{index} value"),
            environment.value.clone(),
        ));
    }
    for action in &config.actions {
        collect_action_templates(&action.kind, &mut |text| {
            templates.push((format!("action '{}'", action.id), text.to_string()));
        });
    }
    if let Some(default_directory) = &config.install.default_directory {
        templates.push((
            "[install] default_directory".to_string(),
            default_directory.clone(),
        ));
    }
    for (key, value) in &config.install.paths {
        templates.push((format!("[install.paths] {key}"), value.clone()));
    }
    for (context, template) in templates {
        validate_path_template(&template, &config.variables, target)
            .map_err(|error| CompileError::new(format!("{context}: {error}")))?;
        substitute_static(&template, &config.package, &config.variables)
            .map_err(|error| CompileError::new(format!("{context}: {error}")))?;
    }
    for key in config.install.paths.keys() {
        if Platform::parse(key).is_none() {
            return Err(CompileError::new(format!(
                "[install.paths] unknown platform key '{key}' (expected windows/macos/linux)"
            )));
        }
    }
    Ok(())
}

fn collect_action_templates(kind: &rsis_ir::ActionKind, sink: &mut dyn FnMut(&str)) {
    use rsis_ir::ActionKind::*;
    match kind {
        ProcessStart { exe, .. } => sink(exe),
        FileDelete { path, .. } | FileHash { path, .. } => sink(path),
        FileCopy { source, target, .. } | FileMove { source, target, .. } => {
            sink(source);
            sink(target);
        }
        RegistryWrite { value, .. } => sink(value),
        ServiceInstall { binary_path, .. } => sink(binary_path),
        DllRegister { path, .. } | DllUnregister { path, .. } => sink(path),
        _ => {}
    }
}

fn collect_warnings(config: &InstallerConfig, target: Platform) -> Vec<CompilerWarning> {
    let mut warnings = Vec::new();
    for action in &config.actions {
        if matches!(
            (&action.kind, config.runtime.default_mode),
            (
                rsis_ir::ActionKind::DialogMessage { .. }
                    | rsis_ir::ActionKind::DialogConfirm { .. },
                rsis_ir::types::InstallMode::Silent
            )
        ) {
            warnings.push(CompilerWarning::new(format!(
                "action '{}': dialog actions fail in silent mode unless silent-behavior = \"default\"",
                action.id
            )));
        }
    }
    if target == Platform::Macos {
        for shortcut in &config.shortcuts {
            if shortcut.platform.is_empty() || shortcut.platform.contains(&Platform::Macos) {
                warnings.push(CompilerWarning::new(format!(
                    "[[shortcuts]] '{}': macOS alias shortcuts are NotImplemented in milestone 1",
                    shortcut.name
                )));
            }
        }
    }
    warnings
}
