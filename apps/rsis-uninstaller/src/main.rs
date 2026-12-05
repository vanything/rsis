#![cfg_attr(windows, windows_subsystem = "windows")]

use std::collections::BTreeSet;
use std::path::Path;
use std::process::ExitCode;

use clap::Parser;
use rsis_actions::context::{InstallContext, PayloadInfo, PayloadSource, RunMode};
use rsis_ir::RsisError;
use rsis_ir::action::ActionKind;
use rsis_ir::manifest::InstallPackage;
use rsis_ir::types::{EnvironmentSnapshot, Scope};
use rsis_package::PackageManifest;
use rsis_platform::PlatformBackend;
use rsis_transaction::InstallState;
use rsis_workflow::{Context as VariableContext, Value};

#[derive(Parser, Debug)]
#[command(name = "rsis-uninstaller", disable_version_flag = true)]
struct Args {
    #[arg(long)]
    silent: bool,
    #[arg(long)]
    passive: bool,
    #[arg(long, hide = true)]
    cleanup: Option<std::path::PathBuf>,
}

fn normalized_args() -> Vec<String> {
    std::env::args()
        .enumerate()
        .map(|(index, argument)| {
            if index == 0 {
                return argument;
            }
            let lower = argument.to_ascii_lowercase();
            match lower.as_str() {
                "/s" | "/silent" | "/verysilent" | "/suppressmsgboxes" => "--silent".to_string(),
                "/passive" => "--passive".to_string(),
                "/uninstall" => "--uninstall".to_string(),
                _ if lower.starts_with("/d=") => {
                    format!("--dir={}", &argument[3..])
                }
                _ if lower.starts_with("/log=") => {
                    format!("--log={}", &argument[5..])
                }
                _ => argument,
            }
        })
        .collect()
}

fn main() -> ExitCode {
    let args = Args::parse_from(normalized_args());
    if let Some(rsis_dir) = &args.cleanup {
        return cleanup_mode(rsis_dir.clone());
    }
    match run(!args.silent && !args.passive) {
        Ok(None) => ExitCode::SUCCESS,
        Ok(Some((failures, reboot_required))) => {
            if failures.is_empty() {
                if !args.silent {
                    if reboot_required {
                        println!(
                            "uninstall complete; a restart is required to remove files that were in use"
                        );
                    } else {
                        println!("uninstall complete");
                    }
                }
                ExitCode::SUCCESS
            } else {
                for failure in &failures {
                    eprintln!("warning: {failure}");
                }
                ExitCode::from(1)
            }
        }
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(1)
        }
    }
}

struct NoPayload;

impl PayloadSource for NoPayload {
    fn info(&self, _payload_id: u32) -> Result<PayloadInfo, RsisError> {
        Err(RsisError::Package(
            "uninstall does not read payload".to_string(),
        ))
    }

    fn read(&self, _payload_id: u32) -> Result<Vec<u8>, RsisError> {
        Err(RsisError::Package(
            "uninstall does not read payload".to_string(),
        ))
    }
}

fn run(interactive: bool) -> Result<Option<(Vec<String>, bool)>, RsisError> {
    let _ = std::env::set_current_dir(std::env::temp_dir());
    let backend = rsis_actions::backend();
    let exe = std::env::current_exe()
        .map_err(|error| RsisError::Execution(format!("cannot locate uninstaller: {error}")))?;
    let rsis_dir = exe
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| RsisError::Execution("invalid uninstaller location".to_string()))?;
    let install_dir = rsis_dir
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| RsisError::Execution("invalid install directory".to_string()))?;

    let manifest_path = rsis_dir.join("manifest.bin");
    if !manifest_path.is_file() {
        return Err(RsisError::Package(format!(
            "missing install manifest at {}",
            manifest_path.display()
        )));
    }
    let manifest_bytes = std::fs::read(&manifest_path)?;
    let manifest: PackageManifest = ciborium::de::from_reader(&manifest_bytes[..])
        .map_err(|error| RsisError::Package(format!("manifest decode failed: {error}")))?;
    let package = manifest.package.clone();
    if let Some(registry) = backend.registry() {
        registry.set_view(package.install.registry_view);
    }
    if interactive && let Some(dialog) = backend.confirm_dialog() {
        let title = format!("Uninstall {}", package.metadata.name);
        let message = format!(
            "Uninstall {} {}?\n\nThis removes the application and its registered components.",
            package.metadata.name, package.metadata.version
        );
        if !dialog.confirm(&title, &message)? {
            return Ok(None);
        }
    }

    let state = read_state(&rsis_dir).or_else(|| read_state_from_base(backend, &package));
    let scope = state
        .as_ref()
        .map(|state| state.scope)
        .unwrap_or(package.install.scope);
    let components: BTreeSet<String> = state
        .as_ref()
        .map(|state| state.components.iter().cloned().collect())
        .unwrap_or_default();
    let tasks: BTreeSet<String> = state
        .as_ref()
        .map(|state| state.tasks.iter().cloned().collect())
        .unwrap_or_default();

    let mut variables = VariableContext::new();
    variables.set(
        "install_dir",
        Value::Str(install_dir.to_string_lossy().to_string()),
    );
    variables.set(
        "install_scope",
        Value::Str(
            match scope {
                Scope::User => "user",
                Scope::Machine => "machine",
            }
            .to_string(),
        ),
    );
    variables.set("mode", Value::Str("uninstall".to_string()));
    variables.set("package_name", Value::Str(package.metadata.name.clone()));
    variables.set("package_id", Value::Str(package.metadata.id.clone()));
    variables.set("version", Value::Str(package.metadata.version.to_string()));

    let context = InstallContext {
        package: &package,
        mode: RunMode::Uninstall,
        install_dir: install_dir.clone(),
        scope,
        variables,
        selected_components: components,
        selected_tasks: tasks,
        journal_dir: rsis_dir.clone(),
        backend,
        payload: &NoPayload,
        environment_before: Default::default(),
        repair: false,
        lock_sessions: Default::default(),
        previous_shared: Default::default(),
        shared_added: Default::default(),
    };

    let mut failures = Vec::new();
    let mut reboot_required = false;

    for name in &package.uninstall.close_processes {
        let _ = backend.process().stop_by_image_name(name, 5000, true);
    }

    remove_services(&context, &mut failures);
    remove_dlls(&context, &mut failures);

    if package.uninstall.remove_shortcuts {
        remove_shortcuts(&context, &mut failures);
    }

    if package.uninstall.remove_registry {
        remove_registry_entries(&context, &mut failures);
    }

    if package.uninstall.remove_environment {
        let snapshots = state
            .as_ref()
            .map(|state| state.environment.as_slice())
            .unwrap_or(&[]);
        remove_environment_entries(&context, snapshots, &mut failures);
    }

    let shared_paths: BTreeSet<String> = state
        .as_ref()
        .map(|state| state.shared_files.iter().cloned().collect())
        .unwrap_or_default();
    let retained_shared = release_shared_files(backend, scope, &shared_paths, &mut failures);
    remove_files(
        &context,
        &manifest,
        &shared_paths,
        &retained_shared,
        &mut failures,
        &mut reboot_required,
    );
    remove_directories(&context, &mut failures);
    prune_empty_dirs(&install_dir, &rsis_dir);
    remove_arp_key(backend, &package, scope, &mut failures);
    cleanup_local_state(backend, &rsis_dir, &install_dir, &package, &mut failures);

    append_log(backend, &package, scope, &failures);
    Ok(Some((failures, reboot_required)))
}

fn read_state(rsis_dir: &Path) -> Option<InstallState> {
    let path = rsis_dir.join("state.json");
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn read_state_from_base(
    backend: &dyn PlatformBackend,
    package: &InstallPackage,
) -> Option<InstallState> {
    let folder = match package.install.scope {
        Scope::User => rsis_platform::KnownFolder::LocalAppData,
        Scope::Machine => rsis_platform::KnownFolder::CommonAppData,
    };
    let base = backend
        .known_folders()
        .path(folder)
        .ok()?
        .join(&package.metadata.id)
        .join("rsis");
    InstallState::read(&base).ok().flatten()
}

fn release_shared_files(
    backend: &dyn PlatformBackend,
    scope: Scope,
    paths: &BTreeSet<String>,
    failures: &mut Vec<String>,
) -> BTreeSet<String> {
    let mut retained = BTreeSet::new();
    let Some(registry) = backend.registry() else {
        return paths.clone();
    };
    for path in paths {
        match rsis_platform::shared::release_ref(registry, scope, Path::new(path)) {
            Ok(0) => {}
            Ok(_) => {
                retained.insert(path.clone());
            }
            Err(error) => {
                failures.push(format!("release shared file '{path}': {error}"));
                retained.insert(path.clone());
            }
        }
    }
    retained
}

fn remove_dlls(context: &InstallContext, failures: &mut Vec<String>) {
    let Some(dll) = context.backend.dll_registration() else {
        return;
    };
    for action in context.package.actions.iter().rev() {
        let ActionKind::DllRegister { path, component } = &action.kind else {
            continue;
        };
        if !component_allowed(context, component) {
            continue;
        }
        let path = match context.resolve_path(path) {
            Ok(path) => path,
            Err(error) => {
                failures.push(format!("resolve DLL '{path}': {error}"));
                continue;
            }
        };
        if !path.is_file() {
            continue;
        }
        if let Err(error) = dll.unregister(&path) {
            failures.push(format!("unregister DLL '{}': {error}", path.display()));
        }
    }
}

fn remove_services(context: &InstallContext, failures: &mut Vec<String>) {
    let Some(services) = context.backend.service() else {
        return;
    };
    for action in context.package.actions.iter().rev() {
        let ActionKind::ServiceInstall { name, .. } = &action.kind else {
            continue;
        };
        if let Err(error) = services.remove(name) {
            failures.push(format!("remove service '{name}': {error}"));
        }
    }
}

fn component_allowed(context: &InstallContext, component: &Option<String>) -> bool {
    match component {
        None => true,
        Some(component) => context.selected_components.contains(component),
    }
}

fn remove_shortcuts(context: &InstallContext, failures: &mut Vec<String>) {
    let install_root = context.install_dir.clone();
    for action in &context.package.actions {
        let ActionKind::CreateShortcut {
            name,
            location,
            custom_location,
            component,
            ..
        } = &action.kind
        else {
            continue;
        };
        if !component_allowed(context, component) {
            continue;
        }
        match rsis_actions::exec::compute_shortcut_path(
            context,
            name,
            *location,
            custom_location.as_deref(),
        ) {
            Ok(path) => {
                if path.is_file()
                    && let Err(error) = std::fs::remove_file(&path)
                {
                    failures.push(format!("remove shortcut {}: {error}", path.display()));
                }
                if let Some(parent) = path.parent()
                    && parent != install_root.as_path()
                {
                    let _ = std::fs::remove_dir(parent);
                }
            }
            Err(error) => failures.push(format!("resolve shortcut '{name}': {error}")),
        }
    }
}

fn remove_registry_entries(context: &InstallContext, failures: &mut Vec<String>) {
    let Some(registry) = context.backend.registry() else {
        return;
    };
    for action in &context.package.actions {
        let ActionKind::RegistryWrite {
            root,
            key,
            name,
            uninstall_delete,
            component,
            ..
        } = &action.kind
        else {
            continue;
        };
        if !component_allowed(context, component) {
            continue;
        }
        let key = key.replace('/', "\\");
        let result: Result<(), RsisError> = match uninstall_delete {
            rsis_ir::UninstallDelete::Never => Ok(()),
            rsis_ir::UninstallDelete::Value => {
                let _ = registry.delete_value(*root, &key, name);
                Ok(())
            }
            rsis_ir::UninstallDelete::Key | rsis_ir::UninstallDelete::KeyIfEmpty => {
                let _ = registry.delete_key(*root, &key);
                Ok(())
            }
        };
        if let Err(error) = result {
            failures.push(format!(
                "registry cleanup {}\\{}: {error}",
                root.as_str(),
                key
            ));
        }
    }
}

fn remove_environment_entries(
    context: &InstallContext,
    snapshots: &[EnvironmentSnapshot],
    failures: &mut Vec<String>,
) {
    let environment = context.backend.environment();
    let mut restored = BTreeSet::new();
    for action in &context.package.actions {
        let ActionKind::EnvironmentSet {
            name,
            value,
            mode,
            scope,
            component,
        } = &action.kind
        else {
            continue;
        };
        if !component_allowed(context, component) {
            continue;
        }
        let key = format!(
            "{}:{}",
            match scope {
                Scope::User => "user",
                Scope::Machine => "machine",
            },
            name.to_ascii_uppercase()
        );
        if let Some(snapshot) = snapshots
            .iter()
            .find(|snapshot| snapshot.matches(*scope, name))
        {
            if restored.insert(key) {
                let result = match &snapshot.value {
                    Some(value) => environment.write(*scope, name, value),
                    None => environment.delete(*scope, name),
                };
                if let Err(error) = result {
                    failures.push(format!("environment restore '{name}': {error}"));
                }
            }
            continue;
        }
        let rendered = match context.interpolate_text(value) {
            Ok(rendered) => rendered,
            Err(error) => {
                failures.push(format!("environment value '{name}': {error}"));
                continue;
            }
        };
        match mode {
            rsis_ir::types::EnvMode::Prepend | rsis_ir::types::EnvMode::Append => {
                if let Ok(Some(current)) = environment.read(*scope, name) {
                    let separator = if cfg!(windows) { ';' } else { ':' };
                    let updated: Vec<&str> = current
                        .split(separator)
                        .filter(|part| !part.trim().is_empty())
                        .filter(|part| !part.trim().eq_ignore_ascii_case(rendered.trim()))
                        .collect();
                    if updated.len()
                        != current
                            .split(separator)
                            .filter(|p| !p.trim().is_empty())
                            .count()
                        && let Err(error) =
                            environment.write(*scope, name, &updated.join(&separator.to_string()))
                    {
                        failures.push(format!("environment '{name}': {error}"));
                    }
                }
            }
            rsis_ir::types::EnvMode::Set => {
                if let Ok(Some(current)) = environment.read(*scope, name)
                    && current == rendered
                    && let Err(error) = environment.delete(*scope, name)
                {
                    failures.push(format!("environment '{name}': {error}"));
                }
            }
            rsis_ir::types::EnvMode::Remove => {}
        }
    }
    let _ = environment.broadcast_change();
}

fn preserve_patterns(package: &InstallPackage) -> Vec<glob::Pattern> {
    package
        .uninstall
        .preserve
        .iter()
        .filter_map(|pattern| glob::Pattern::new(pattern).ok())
        .collect()
}

fn remove_files(
    context: &InstallContext,
    manifest: &PackageManifest,
    shared_paths: &BTreeSet<String>,
    retained_shared: &BTreeSet<String>,
    failures: &mut Vec<String>,
    reboot_required: &mut bool,
) {
    let install_root = context.install_dir.clone();
    let patterns = preserve_patterns(context.package);
    for entry in &manifest.files {
        if entry.never_uninstall {
            continue;
        }
        if let Some(component) = &entry.component
            && !context.selected_components.contains(component)
        {
            continue;
        }
        let target_dir = match context.resolve_path(&entry.target) {
            Ok(dir) => dir,
            Err(error) => {
                failures.push(format!("resolve target '{}': {error}", entry.target));
                continue;
            }
        };
        let path = target_dir.join(&entry.name);
        let path_text = path.to_string_lossy().to_string();
        let shared_owned = entry.shared && shared_paths.contains(&path_text);
        if entry.shared && (!shared_owned || retained_shared.contains(&path_text)) {
            continue;
        }
        if manifest.special.uninstaller == Some(entry.id) {
            continue;
        }
        if !shared_owned && !path.starts_with(&install_root) {
            continue;
        }
        if !shared_owned
            && let Ok(relative) = path.strip_prefix(&install_root)
            && patterns
                .iter()
                .any(|pattern| pattern.matches_path(relative))
        {
            continue;
        }
        if path.is_file()
            && let Err(error) = context.backend.fs().delete_file(&path)
        {
            if context.backend.fs().schedule_reboot_delete(&path).is_ok() {
                *reboot_required = true;
            } else {
                failures.push(format!("delete {}: {error}", path.display()));
            }
        }
    }
}

fn remove_directories(context: &InstallContext, failures: &mut Vec<String>) {
    for action in context.package.actions.iter().rev() {
        let ActionKind::CreateDirectory {
            path,
            never_uninstall,
            component,
            ..
        } = &action.kind
        else {
            continue;
        };
        if *never_uninstall || !component_allowed(context, component) {
            continue;
        }
        if let Ok(path) = context.resolve_path(path) {
            let _ = std::fs::remove_dir(&path);
        }
    }
    let _ = std::fs::remove_dir(&context.install_dir);
    let _ = &failures;
}

fn prune_empty_dirs(root: &Path, skip: &Path) {
    fn walk(dir: &Path, skip: &Path) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() || path == skip {
                continue;
            }
            walk(&path, skip);
            let _ = std::fs::remove_dir(&path);
        }
    }
    walk(root, skip);
}

fn remove_arp_key(
    backend: &dyn PlatformBackend,
    package: &InstallPackage,
    scope: Scope,
    failures: &mut Vec<String>,
) {
    let Some(registry) = backend.registry() else {
        return;
    };
    let root = if scope == Scope::Machine {
        rsis_ir::types::RegistryRoot::Hklm
    } else {
        rsis_ir::types::RegistryRoot::Hkcu
    };
    let key = format!(
        r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{}",
        package.metadata.id
    );
    if !registry.key_exists(root, &key).unwrap_or(false) {
        return;
    }
    if let Ok(subkeys) = registry.subkeys(root, &key) {
        for subkey in subkeys {
            let _ = registry.delete_key(root, &format!("{key}\\{subkey}"));
        }
    }
    if let Err(error) = registry.delete_key(root, &key) {
        failures.push(format!("remove uninstall registry key: {error}"));
    }
}

fn cleanup_local_state(
    backend: &dyn PlatformBackend,
    rsis_dir: &Path,
    install_dir: &Path,
    package: &InstallPackage,
    failures: &mut Vec<String>,
) {
    let _ = std::fs::remove_file(rsis_dir.join("manifest.bin"));
    let _ = std::fs::remove_file(rsis_dir.join("state.json"));

    #[cfg(windows)]
    {
        let _ = install_dir;
        match spawn_cleanup_helper(rsis_dir) {
            Ok(()) => {}
            Err(error) => failures.push(format!(
                "could not start cleanup helper ({error}); .rsis will be removed on reboot"
            )),
        }
    }
    #[cfg(not(windows))]
    {
        if let Ok(exe) = std::env::current_exe() {
            let _ = backend.fs().delete_file(&exe);
        }
        let _ = std::fs::remove_dir(rsis_dir);
        let _ = std::fs::remove_dir(install_dir);
    }

    let base = match package.install.scope {
        Scope::User => rsis_platform::KnownFolder::LocalAppData,
        Scope::Machine => rsis_platform::KnownFolder::CommonAppData,
    };
    if let Ok(root) = backend.known_folders().path(base) {
        let state_dir = root.join(&package.metadata.id);
        let _ = std::fs::remove_dir_all(state_dir);
    }
}

#[cfg(windows)]
fn spawn_cleanup_helper(rsis_dir: &Path) -> Result<(), RsisError> {
    let exe = std::env::current_exe()
        .map_err(|error| RsisError::Execution(format!("cannot locate uninstaller: {error}")))?;
    let helper = std::env::temp_dir().join(format!(
        "rsis-uninstall-cleanup-{}-{}.exe",
        std::process::id(),
        now_nanos()
    ));
    std::fs::copy(&exe, &helper)?;
    let launch = rsis_platform::ProcessLaunch {
        exe: helper,
        arguments: format!("--cleanup \"{}\"", rsis_dir.display()),
        working_dir: Some(std::env::temp_dir()),
        wait: false,
        timeout_ms: None,
    };
    rsis_actions::backend().process().start(&launch)?;
    Ok(())
}

fn cleanup_mode(rsis_dir: std::path::PathBuf) -> ExitCode {
    let backend = rsis_actions::backend();
    let fs = backend.fs();
    let install_dir = rsis_dir.parent().map(Path::to_path_buf);
    let target = rsis_dir.join(uninstaller_binary_name());
    for _ in 0..50 {
        if !rsis_dir.exists() {
            break;
        }
        let _ = fs.delete_file(&target);
        let _ = std::fs::remove_dir(&rsis_dir);
        if !rsis_dir.exists() {
            if let Some(install_dir) = &install_dir {
                let _ = std::fs::remove_dir(install_dir);
            }
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    if let Ok(exe) = std::env::current_exe() {
        let _ = fs.schedule_reboot_delete(&exe);
    }
    ExitCode::SUCCESS
}

fn uninstaller_binary_name() -> &'static str {
    if cfg!(windows) {
        "uninstall.exe"
    } else {
        "uninstall"
    }
}

fn now_nanos() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}
fn append_log(
    backend: &dyn PlatformBackend,
    package: &InstallPackage,
    scope: Scope,
    failures: &[String],
) {
    let folder = match scope {
        Scope::User => rsis_platform::KnownFolder::LocalAppData,
        Scope::Machine => rsis_platform::KnownFolder::CommonAppData,
    };
    let Ok(root) = backend.known_folders().path(folder) else {
        return;
    };
    let base = root.join(&package.metadata.id).join("rsis");
    let path = rsis_transaction::log_path(&base);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut text = String::from("=== uninstall ===\n");
    for failure in failures {
        text.push_str("warning: ");
        text.push_str(failure);
        text.push('\n');
    }
    let _ = std::fs::write(path, text);
}
