use std::path::{Path, PathBuf};

use rsis_ir::RsisError;
use rsis_ir::action::ActionKind;
use rsis_ir::action::ActionNode;
use rsis_ir::types::{
    MissingPolicy, Overwrite, RegistryRoot, RegistryValueType, Scope, ShortcutLocation, StartMode,
};
use rsis_platform::RegistryData;
use rsis_transaction::UndoRecord;
use rsis_workflow::Value;
use sha2::{Digest, Sha256};

use crate::context::InstallContext;

pub struct ExecOutcome {
    pub undo: UndoRecord,
    pub output: Option<(String, Value)>,
    pub message: Option<(&'static str, String)>,
}

fn ok(undo: UndoRecord) -> Result<ExecOutcome, RsisError> {
    Ok(ExecOutcome {
        undo,
        output: None,
        message: None,
    })
}

fn ok_output(undo: UndoRecord, name: &str, value: Value) -> Result<ExecOutcome, RsisError> {
    Ok(ExecOutcome {
        undo,
        output: Some((name.to_string(), value)),
        message: None,
    })
}

fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

fn sanitize_backup_component(text: &str) -> String {
    text.chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '-' || character == '_' {
                character
            } else {
                '_'
            }
        })
        .collect()
}

fn save_backup(
    context: &InstallContext,
    action_id: &str,
    source: &Path,
) -> Result<String, RsisError> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static BACKUP_SEQUENCE: AtomicU64 = AtomicU64::new(1);
    let backups = context.journal_dir.join("backups");
    std::fs::create_dir_all(&backups)?;
    let sequence = BACKUP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let id = format!("{}-{sequence}.bak", sanitize_backup_component(action_id));
    std::fs::copy(source, backups.join(&id))?;
    Ok(id)
}

fn save_backup_with_lock_release(
    context: &InstallContext,
    action_id: &str,
    source: &Path,
) -> Result<String, RsisError> {
    match save_backup(context, action_id, source) {
        Ok(id) => Ok(id),
        Err(error) => {
            if context.release_file_locks(&[source])? {
                save_backup(context, action_id, source)
            } else {
                Err(error)
            }
        }
    }
}

fn read_with_lock_release(context: &InstallContext, path: &Path) -> Result<Vec<u8>, RsisError> {
    match std::fs::read(path) {
        Ok(data) => Ok(data),
        Err(error) => {
            if context.release_file_locks(&[path])? {
                Ok(std::fs::read(path)?)
            } else {
                Err(RsisError::Io(error))
            }
        }
    }
}
fn write_temp(_context: &InstallContext, target: &Path, data: &[u8]) -> Result<PathBuf, RsisError> {
    let file_name = target
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "payload".to_string());
    let temp = target.with_file_name(format!(".{file_name}.rsis-new"));
    std::fs::write(&temp, data)?;
    Ok(temp)
}

fn create_missing_dirs(context: &InstallContext, dir: &Path) -> Result<Vec<PathBuf>, RsisError> {
    let fs = context.backend.fs();
    let mut missing = Vec::new();
    let mut current = dir.to_path_buf();
    while !fs.dir_exists(&current) {
        missing.push(current.clone());
        match current.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => current = parent.to_path_buf(),
            _ => break,
        }
    }
    missing.reverse();
    for path in &missing {
        match fs.create_dir(path) {
            Ok(()) => {}
            Err(rsis_ir::RsisError::Io(error))
                if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Ok(missing)
}

pub fn execute(context: &mut InstallContext, node: &ActionNode) -> Result<ExecOutcome, RsisError> {
    match &node.kind {
        ActionKind::DeployFile { payload_id } => deploy_file(context, node, *payload_id),
        ActionKind::CreateDirectory {
            path,
            create_all,
            never_uninstall: _,
            component,
        } => create_directory(context, node, path, *create_all, component),
        ActionKind::CreateShortcut {
            name,
            description,
            target,
            arguments,
            working_dir,
            icon,
            location,
            custom_location,
            component,
        } => create_shortcut(
            context,
            node,
            name,
            description,
            target,
            arguments,
            working_dir.as_deref(),
            icon.as_deref(),
            *location,
            custom_location.as_deref(),
            component,
        ),
        ActionKind::RegistryWrite {
            root,
            key,
            name,
            value,
            value_type,
            uninstall_delete: _,
            component,
        } => registry_write(
            context,
            node,
            *root,
            key,
            name,
            value,
            *value_type,
            component,
        ),
        ActionKind::RegistryRead {
            root,
            key,
            name,
            output_var,
            missing,
            default,
        } => registry_read(
            context,
            *root,
            key,
            name,
            output_var,
            *missing,
            default.as_deref(),
        ),
        ActionKind::RegistryDelete {
            root,
            key,
            name,
            missing,
        } => registry_delete(context, node, *root, key, name, *missing),
        ActionKind::EnvironmentSet {
            name,
            value,
            mode,
            scope,
            component,
        } => environment_set(context, node, name, value, *mode, *scope, component),
        ActionKind::ProcessStart {
            exe,
            arguments,
            wait,
            timeout_ms,
            elevated,
            output_var,
        } => process_start(
            context,
            node,
            exe,
            arguments,
            *wait,
            *timeout_ms,
            *elevated,
            output_var.as_deref(),
        ),
        ActionKind::ProcessStop {
            image,
            pid_var,
            timeout_ms,
            force,
        } => process_stop(
            context,
            image.as_deref(),
            pid_var.as_deref(),
            *timeout_ms,
            *force,
        ),
        ActionKind::ProcessWait { image, timeout_ms } => {
            let image = context.interpolate_text(image)?;
            context
                .backend
                .process()
                .wait_for_exit(&image, *timeout_ms)
                .map(|_| ())?;
            ok(UndoRecord::None)
        }
        ActionKind::FileDelete {
            path,
            missing,
            restart_replace,
        } => file_delete(context, node, path, *missing, *restart_replace),
        ActionKind::FileCopy {
            source,
            target,
            overwrite,
        } => file_copy_move(context, node, source, target, *overwrite, false),
        ActionKind::FileMove {
            source,
            target,
            overwrite,
        } => file_copy_move(context, node, source, target, *overwrite, true),
        ActionKind::FileHash { path, output_var } => {
            let path = context.resolve_path(path)?;
            let data = std::fs::read(&path)?;
            let hex = sha256_hex(&data);
            ok_output(UndoRecord::None, output_var, Value::Str(hex))
        }
        ActionKind::VarSet { name, value } => {
            let evaluated = context.eval(value)?;
            context.set_var(name, evaluated);
            ok(UndoRecord::None)
        }
        ActionKind::LogInfo { message } => log_message(context, "info", message),
        ActionKind::LogWarning { message } => log_message(context, "warning", message),
        ActionKind::LogError { message } => log_message(context, "error", message),
        ActionKind::Assert {
            expression,
            message,
        } => {
            let value = context.eval(expression)?;
            if matches!(value, Value::Bool(true)) {
                ok(UndoRecord::None)
            } else {
                Err(RsisError::Execution(format!(
                    "assertion failed: {}",
                    if message.is_empty() {
                        expression
                    } else {
                        message
                    }
                )))
            }
        }
        ActionKind::Sleep { ms } => {
            std::thread::sleep(std::time::Duration::from_millis(*ms));
            ok(UndoRecord::None)
        }
        ActionKind::DialogMessage {
            message,
            title,
            silent_behavior,
        }
        | ActionKind::DialogConfirm {
            message,
            title,
            silent_behavior,
            ..
        } => dialog(context, message, title, *silent_behavior),
        ActionKind::ServiceInstall {
            name,
            display_name,
            binary_path,
            arguments,
            start,
        } => service_install(context, name, display_name, binary_path, arguments, *start),
        ActionKind::ServiceStart { name } => service_start(context, name),
        ActionKind::ServiceStop { name } => service_stop(context, name),
        ActionKind::ServiceRemove { name } => service_remove(context, name),
        ActionKind::DllRegister { path, component } => {
            dll_registration(context, path, component, true)
        }
        ActionKind::DllUnregister { path, component } => {
            dll_registration(context, path, component, false)
        }
        ActionKind::Custom { kind, .. } => Err(RsisError::NotImplemented(format!(
            "custom action kind '{kind}' is not implemented"
        ))),
        ActionKind::Condition { .. }
        | ActionKind::Switch { .. }
        | ActionKind::Foreach { .. }
        | ActionKind::Loop { .. }
        | ActionKind::Call { .. }
        | ActionKind::Return { .. }
        | ActionKind::ManualRollback { .. } => {
            let _ = context;
            ok(UndoRecord::None)
        }
    }
}

fn deploy_file(
    context: &mut InstallContext,
    node: &ActionNode,
    payload_id: u32,
) -> Result<ExecOutcome, RsisError> {
    let info = context.payload.info(payload_id)?;
    if !context.component_selected(&info.component) {
        return ok(UndoRecord::None);
    }
    let target_dir = context.resolve_path(&info.target)?;
    let target = target_dir.join(&info.name);
    if target.exists() && context.backend.fs().is_reparse_point(&target)? {
        return Err(RsisError::Execution(format!(
            "target '{}' is a reparse point; refusing to write through",
            target.display()
        )));
    }
    let data = context.payload.read(payload_id)?;
    let actual_hash = sha256_hex(&data);
    if actual_hash != hex(&info.sha256) {
        return Err(RsisError::Package(format!(
            "payload file '{}' failed hash verification",
            info.name
        )));
    }
    let fs = context.backend.fs();
    let exists = fs.file_exists(&target);
    if exists {
        let should_overwrite = if context.repair {
            true
        } else {
            match info.overwrite {
                Overwrite::Always => true,
                Overwrite::Never => false,
                Overwrite::IfNewer => {
                    let metadata = fs.metadata(&target)?;
                    if metadata.modified_unix < info.timestamp {
                        true
                    } else if metadata.modified_unix == info.timestamp {
                        let existing = std::fs::read(&target).unwrap_or_default();
                        sha256_hex(&existing) != actual_hash
                    } else {
                        false
                    }
                }
                Overwrite::IfDiffers => {
                    let existing = std::fs::read(&target).unwrap_or_default();
                    sha256_hex(&existing) != actual_hash
                }
            }
        };
        if !should_overwrite {
            let mut undos = Vec::new();
            ensure_shared_ref(context, &target, info.shared, &mut undos)?;
            let undo = undos.pop().unwrap_or(UndoRecord::None);
            return ok(undo);
        }
    }
    let created_dirs = create_missing_dirs(context, &target_dir)?;
    let mut undos: Vec<UndoRecord> = created_dirs
        .iter()
        .map(|dir| UndoRecord::CreatedDirectory {
            path: dir.to_string_lossy().to_string(),
        })
        .collect();
    undos.push(if exists {
        let id = save_backup_with_lock_release(context, &node.id, &target)?;
        UndoRecord::OverwroteFile {
            path: target.to_string_lossy().to_string(),
            backup_id: id,
        }
    } else {
        UndoRecord::CreatedFile {
            path: target.to_string_lossy().to_string(),
        }
    });

    let temp = write_temp(context, &target, &data)?;
    let mut moved = context.backend.fs().move_file(&temp, &target);
    if moved.is_err() && context.release_file_locks(&[&target])? {
        moved = context.backend.fs().move_file(&temp, &target);
    }
    match moved {
        Ok(()) => {
            let _ = context
                .backend
                .fs()
                .set_file_timestamp(&target, info.timestamp);
        }
        Err(error) if info.restart_replace => {
            context
                .backend
                .fs()
                .schedule_reboot_replace(&temp, &target)
                .map_err(|schedule_error| {
                    RsisError::Execution(format!(
                        "could not replace in-use file '{}': {error}; scheduling reboot replacement failed: {schedule_error}",
                        target.display()
                    ))
                })?;
            context.mark_restart_required();
            undos.push(UndoRecord::CreatedFile {
                path: temp.to_string_lossy().to_string(),
            });
        }
        Err(error) => return Err(error),
    }

    ensure_shared_ref(context, &target, info.shared, &mut undos)?;

    let undo = if undos.len() == 1 {
        undos.pop().expect("one undo")
    } else {
        UndoRecord::Composite(undos)
    };
    ok(undo)
}

fn ensure_shared_ref(
    context: &InstallContext,
    target: &Path,
    shared: bool,
    undos: &mut Vec<UndoRecord>,
) -> Result<(), RsisError> {
    if !shared {
        return Ok(());
    }
    let path = target.to_string_lossy().to_string();
    let already_tracked = context.previous_shared.contains(&path)
        || context
            .shared_added
            .borrow()
            .iter()
            .any(|existing| existing == &path);
    if already_tracked {
        return Ok(());
    }
    let Some(registry) = context.backend.registry() else {
        return Err(RsisError::UnsupportedPlatform(
            "shared file references require the registry".to_string(),
        ));
    };
    rsis_platform::shared::add_ref(registry, context.scope, target)?;
    context.record_shared_file(path.clone());
    undos.push(UndoRecord::SharedFileRef {
        scope: match context.scope {
            Scope::User => "user".to_string(),
            Scope::Machine => "machine".to_string(),
        },
        path,
    });
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

fn create_directory(
    context: &mut InstallContext,
    _node: &ActionNode,
    path: &str,
    create_all: bool,
    component: &Option<String>,
) -> Result<ExecOutcome, RsisError> {
    if !context.component_selected(component) {
        return ok(UndoRecord::None);
    }
    let target = context.resolve_path(path)?;
    let fs = context.backend.fs();
    if fs.dir_exists(&target) {
        return ok(UndoRecord::None);
    }
    if create_all {
        fs.create_dir_all(&target)?;
    } else {
        fs.create_dir(&target)?;
    }
    ok(UndoRecord::CreatedDirectory {
        path: target.to_string_lossy().to_string(),
    })
}

pub fn compute_shortcut_path(
    context: &InstallContext,
    name: &str,
    location: ShortcutLocation,
    custom_location: Option<&str>,
) -> Result<PathBuf, RsisError> {
    let base = match location {
        ShortcutLocation::Desktop => context
            .backend
            .known_folders()
            .path(rsis_platform::KnownFolder::Desktop)?,
        ShortcutLocation::StartMenu => context
            .backend
            .known_folders()
            .path(rsis_platform::KnownFolder::StartMenu)?
            .join(&context.package.metadata.name),
        ShortcutLocation::Programs => context
            .backend
            .known_folders()
            .path(rsis_platform::KnownFolder::Programs)?
            .join(&context.package.metadata.name),
        ShortcutLocation::Startup => context
            .backend
            .known_folders()
            .path(rsis_platform::KnownFolder::Startup)?,
        ShortcutLocation::Custom => {
            let custom = custom_location.ok_or_else(|| {
                RsisError::Execution(
                    "shortcut location 'custom' requires custom_location".to_string(),
                )
            })?;
            context.resolve_path(custom)?
        }
    };
    let extension = if context.backend.platform() == rsis_ir::Platform::Linux {
        "desktop"
    } else {
        "lnk"
    };
    Ok(base.join(format!("{name}.{extension}")))
}

#[allow(clippy::too_many_arguments)]
fn create_shortcut(
    context: &mut InstallContext,
    _node: &ActionNode,
    name: &str,
    description: &str,
    target: &str,
    arguments: &str,
    working_dir: Option<&str>,
    icon: Option<&str>,
    location: ShortcutLocation,
    custom_location: Option<&str>,
    component: &Option<String>,
) -> Result<ExecOutcome, RsisError> {
    if !context.component_selected(component) {
        return ok(UndoRecord::None);
    }
    let Some(shortcuts) = context.backend.shortcut() else {
        return Err(RsisError::UnsupportedPlatform(
            "shortcut creation is not available on this platform".to_string(),
        ));
    };
    let shortcut_path = compute_shortcut_path(context, name, location, custom_location)?;
    if let Some(parent) = shortcut_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let target_path = context.resolve_path(target)?;
    let resolved_working_dir = match working_dir {
        Some(dir) => Some(context.resolve_path(dir)?),
        None => target_path.parent().map(Path::to_path_buf),
    };
    let icon = match icon {
        Some(icon) => Some(resolve_shortcut_icon(context, icon)?),
        None => None,
    };
    let data = rsis_platform::ShortcutData {
        description: description.to_string(),
        target: target_path,
        arguments: context.interpolate_text(arguments)?,
        working_dir: resolved_working_dir,
        icon,
    };
    shortcuts.create(&shortcut_path, &data)?;
    ok(UndoRecord::CreatedShortcut {
        path: shortcut_path.to_string_lossy().to_string(),
    })
}

fn resolve_shortcut_icon(context: &InstallContext, icon: &str) -> Result<String, RsisError> {
    let (path, index) = match icon.rsplit_once(',') {
        Some((path, index)) => (path, Some(index.trim())),
        None => (icon, None),
    };
    let path = context.resolve_path(path)?;
    let path = path.to_string_lossy();
    Ok(match index {
        Some(index) if !index.is_empty() => format!("{path},{index}"),
        _ => path.to_string(),
    })
}

#[allow(clippy::too_many_arguments)]
fn registry_write(
    context: &mut InstallContext,
    _node: &ActionNode,
    root: RegistryRoot,
    key: &str,
    name: &str,
    value: &str,
    value_type: RegistryValueType,
    component: &Option<String>,
) -> Result<ExecOutcome, RsisError> {
    if !context.component_selected(component) {
        return ok(UndoRecord::None);
    }
    let Some(registry) = context.backend.registry() else {
        return Err(RsisError::UnsupportedPlatform(
            "registry is not available on this platform".to_string(),
        ));
    };
    let key = key.replace('/', "\\");
    let interpolated = context.interpolate_text(value)?;
    let data = parse_registry_value(&interpolated, &value_type)?;
    let prior = registry.read(root, &key, name)?;
    let key_existed = registry.key_exists(root, &key)?;
    registry.write(root, &key, name, &data)?;
    ok(UndoRecord::RegistryValue {
        root: root.as_str().to_string(),
        key: key.clone(),
        name: name.to_string(),
        prior: prior.map(|prior| rsis_transaction::data_to_snapshot(&prior)),
    })
    .map(|mut outcome| {
        if !key_existed {
            outcome.undo = combine(
                outcome.undo,
                UndoRecord::CreatedRegistryKey {
                    root: root.as_str().to_string(),
                    key: key.clone(),
                },
            );
        }
        outcome
    })
}

fn combine(primary: UndoRecord, extra: UndoRecord) -> UndoRecord {
    if matches!(primary, UndoRecord::None) {
        extra
    } else {
        primary
    }
}

fn parse_registry_value(
    value: &str,
    value_type: &RegistryValueType,
) -> Result<RegistryData, RsisError> {
    match value_type {
        RegistryValueType::Str => Ok(RegistryData::Str(value.to_string())),
        RegistryValueType::ExpandStr => Ok(RegistryData::ExpandStr(value.to_string())),
        RegistryValueType::Dword => value
            .trim()
            .parse::<u32>()
            .map(RegistryData::Dword)
            .map_err(|_| RsisError::Execution(format!("dword value '{value}' is not a u32"))),
        RegistryValueType::Qword => value
            .trim()
            .parse::<u64>()
            .map(RegistryData::Qword)
            .map_err(|_| RsisError::Execution(format!("qword value '{value}' is not a u64"))),
        RegistryValueType::MultiStr => Ok(RegistryData::MultiStr(
            value
                .split('\u{0}')
                .map(str::to_string)
                .filter(|part| !part.is_empty())
                .collect(),
        )),
    }
}

fn registry_read(
    context: &mut InstallContext,
    root: RegistryRoot,
    key: &str,
    name: &str,
    output_var: &str,
    missing: MissingPolicy,
    default: Option<&str>,
) -> Result<ExecOutcome, RsisError> {
    let Some(registry) = context.backend.registry() else {
        return Err(RsisError::UnsupportedPlatform(
            "registry is not available on this platform".to_string(),
        ));
    };
    let key = key.replace('/', "\\");
    let value = match registry.read(root, &key, name)? {
        Some(data) => match data {
            RegistryData::MultiStr(values) => Value::Str(values.join(";")),
            other => Value::Str(other.as_string()),
        },
        None => match missing {
            MissingPolicy::Null => Value::Null,
            MissingPolicy::Default => Value::Str(default.map(str::to_string).unwrap_or_default()),
            MissingPolicy::Fail | MissingPolicy::Ignore => {
                return Err(RsisError::Execution(format!(
                    "registry value {}\\{}\\{} not found",
                    root.as_str(),
                    key,
                    name
                )));
            }
        },
    };
    ok_output(UndoRecord::None, output_var, value)
}

fn registry_delete(
    context: &mut InstallContext,
    node: &ActionNode,
    root: RegistryRoot,
    key: &str,
    name: &str,
    missing: rsis_ir::types::DeleteMissing,
) -> Result<ExecOutcome, RsisError> {
    let Some(registry) = context.backend.registry() else {
        return Err(RsisError::UnsupportedPlatform(
            "registry is not available on this platform".to_string(),
        ));
    };
    let key = key.replace('/', "\\");
    let prior = registry.read(root, &key, name)?;
    match prior {
        Some(prior) => {
            registry.delete_value(root, &key, name)?;
            ok(UndoRecord::RegistryValue {
                root: root.as_str().to_string(),
                key: key.clone(),
                name: name.to_string(),
                prior: Some(rsis_transaction::data_to_snapshot(&prior)),
            })
        }
        None => {
            if matches!(missing, rsis_ir::types::DeleteMissing::Fail) {
                return Err(RsisError::Execution(format!(
                    "registry value {}\\{}\\{} not found",
                    root.as_str(),
                    key,
                    name
                )));
            }
            let _ = node.id;
            ok(UndoRecord::None)
        }
    }
}

fn environment_set(
    context: &mut InstallContext,
    node: &ActionNode,
    name: &str,
    value: &str,
    mode: rsis_ir::types::EnvMode,
    scope: Scope,
    component: &Option<String>,
) -> Result<ExecOutcome, RsisError> {
    if !context.component_selected(component) {
        return ok(UndoRecord::None);
    }
    let environment = context.backend.environment();
    let interpolated = context.interpolate_text(value)?;
    let is_path = name.eq_ignore_ascii_case("PATH");
    match mode {
        rsis_ir::types::EnvMode::Set => {
            let prior = environment.read(scope, name)?;
            context.record_environment_before(scope, name, prior.clone());
            environment.write(scope, name, &interpolated)?;
            environment.broadcast_change()?;
            ok(UndoRecord::EnvironmentValue {
                scope: scope_name(scope).to_string(),
                name: name.to_string(),
                prior,
            })
        }
        rsis_ir::types::EnvMode::Remove => {
            let prior = environment.read(scope, name)?;
            context.record_environment_before(scope, name, prior.clone());
            environment.delete(scope, name)?;
            environment.broadcast_change()?;
            ok(UndoRecord::EnvironmentValue {
                scope: scope_name(scope).to_string(),
                name: name.to_string(),
                prior,
            })
        }
        rsis_ir::types::EnvMode::Prepend | rsis_ir::types::EnvMode::Append => {
            let prior = environment.read(scope, name)?;
            context.record_environment_before(scope, name, prior.clone());
            let current = prior.unwrap_or_default();
            let separator = if cfg!(windows) { ';' } else { ':' };
            let already = current
                .split(separator)
                .any(|part| part.trim().eq_ignore_ascii_case(interpolated.trim()));
            if already {
                return ok(UndoRecord::None);
            }
            let updated = match mode {
                rsis_ir::types::EnvMode::Prepend => {
                    if current.is_empty() {
                        interpolated.clone()
                    } else {
                        format!("{interpolated}{separator}{current}")
                    }
                }
                _ => {
                    if current.is_empty() {
                        interpolated.clone()
                    } else {
                        format!("{current}{separator}{interpolated}")
                    }
                }
            };
            environment.write(scope, name, &updated)?;
            environment.broadcast_change()?;
            let _ = node.id;
            let _ = is_path;
            ok(UndoRecord::PathEntry {
                scope: scope_name(scope).to_string(),
                name: name.to_string(),
                added: interpolated.trim().to_string(),
            })
        }
    }
}

fn scope_name(scope: Scope) -> &'static str {
    match scope {
        Scope::User => "user",
        Scope::Machine => "machine",
    }
}

#[allow(clippy::too_many_arguments)]
fn process_start(
    context: &mut InstallContext,
    node: &ActionNode,
    exe: &str,
    arguments: &str,
    wait: bool,
    timeout_ms: Option<u64>,
    elevated: bool,
    output_var: Option<&str>,
) -> Result<ExecOutcome, RsisError> {
    let exe_path = context.resolve_path(exe)?;
    let arguments = context.interpolate_text(arguments)?;
    let working_dir = exe_path.parent().map(Path::to_path_buf);
    let launch = rsis_platform::ProcessLaunch {
        exe: exe_path.clone(),
        arguments,
        working_dir,
        wait,
        timeout_ms,
    };
    let image_name = exe_path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    let exit_code = if elevated {
        context.backend.process().start_elevated(&launch)?
    } else {
        context.backend.process().start(&launch)?
    };
    let outcome = ok(UndoRecord::ProcessStarted {
        image_name: image_name.clone(),
    })?;
    let _ = node.id;
    if let Some(output_var) = output_var
        && wait
    {
        return ok_output(
            UndoRecord::ProcessStarted { image_name },
            output_var,
            Value::Int(exit_code),
        );
    }
    Ok(outcome)
}

fn process_stop(
    context: &mut InstallContext,
    image: Option<&str>,
    pid_var: Option<&str>,
    timeout_ms: u64,
    force: bool,
) -> Result<ExecOutcome, RsisError> {
    if let Some(pid_var) = pid_var {
        let value = context
            .variables
            .get(&format!("var.{pid_var}"))
            .cloned()
            .ok_or_else(|| {
                RsisError::Execution(format!("process.stop pid_var '{pid_var}' is not set"))
            })?;
        let Some(pid) = value.as_int() else {
            return Err(RsisError::Execution(format!(
                "process.stop pid_var '{pid_var}' is not an int"
            )));
        };
        let pid = u32::try_from(pid)
            .ok()
            .filter(|pid| *pid != 0)
            .ok_or_else(|| {
                RsisError::Execution(format!("process.stop pid_var '{pid_var}' is out of range"))
            })?;
        context
            .backend
            .process()
            .stop_by_pid(pid, timeout_ms, force)?;
        return ok(UndoRecord::None);
    }
    let Some(image) = image else {
        return Err(RsisError::Execution(
            "process.stop requires image or pid_var".to_string(),
        ));
    };
    let image = context.interpolate_text(image)?;
    context
        .backend
        .process()
        .stop_by_image_name(&image, timeout_ms, force)?;
    ok(UndoRecord::None)
}

fn file_delete(
    context: &mut InstallContext,
    node: &ActionNode,
    path: &str,
    missing: MissingPolicy,
    restart_replace: bool,
) -> Result<ExecOutcome, RsisError> {
    let target = context.resolve_path(path)?;
    let fs = context.backend.fs();
    if !fs.file_exists(&target) {
        if matches!(missing, MissingPolicy::Fail) {
            return Err(RsisError::Execution(format!(
                "file '{}' not found",
                target.display()
            )));
        }
        return ok(UndoRecord::None);
    }
    let undo = if restart_replace {
        fs.schedule_reboot_delete(&target)?;
        context.mark_restart_required();
        UndoRecord::None
    } else {
        let id = save_backup_with_lock_release(context, &node.id, &target)?;
        let mut deleted = fs.delete_file(&target);
        if deleted.is_err() && context.release_file_locks(&[&target])? {
            deleted = fs.delete_file(&target);
        }
        deleted?;
        UndoRecord::OverwroteFile {
            path: target.to_string_lossy().to_string(),
            backup_id: id,
        }
    };
    ok(undo)
}

fn file_copy_move(
    context: &mut InstallContext,
    node: &ActionNode,
    source: &str,
    target: &str,
    overwrite: Overwrite,
    moving: bool,
) -> Result<ExecOutcome, RsisError> {
    let source_path = context.resolve_path(source)?;
    let target_path = context.resolve_path(target)?;
    let fs = context.backend.fs();
    if !fs.file_exists(&source_path) {
        return Err(RsisError::Execution(format!(
            "source file '{}' not found",
            source_path.display()
        )));
    }
    let source_data = read_with_lock_release(context, &source_path)?;
    let source_hash = sha256_hex(&source_data);
    let exists = fs.file_exists(&target_path);
    if exists {
        let should_overwrite = match overwrite {
            Overwrite::Always => true,
            Overwrite::Never => false,
            Overwrite::IfNewer => {
                fs.metadata(&source_path)?.modified_unix > fs.metadata(&target_path)?.modified_unix
            }
            Overwrite::IfDiffers => {
                let existing = std::fs::read(&target_path).unwrap_or_default();
                sha256_hex(&existing) != source_hash
            }
        };
        if !should_overwrite {
            return ok(UndoRecord::None);
        }
    }
    std::fs::create_dir_all(target_path.parent().unwrap_or_else(|| Path::new(".")))?;
    let undo = if exists {
        let id = save_backup_with_lock_release(context, &node.id, &target_path)?;
        UndoRecord::OverwroteFile {
            path: target_path.to_string_lossy().to_string(),
            backup_id: id,
        }
    } else {
        UndoRecord::CreatedFile {
            path: target_path.to_string_lossy().to_string(),
        }
    };
    let mut copied = if moving {
        fs.move_file(&source_path, &target_path)
    } else {
        fs.copy_file(&source_path, &target_path)
    };
    if copied.is_err() {
        let locked: &[&Path] = if moving {
            &[&source_path, &target_path]
        } else {
            &[&target_path]
        };
        if context.release_file_locks(locked)? {
            copied = if moving {
                fs.move_file(&source_path, &target_path)
            } else {
                fs.copy_file(&source_path, &target_path)
            };
        }
    }
    copied?;
    ok(undo)
}

fn service_install(
    context: &mut InstallContext,
    name: &str,
    display_name: &str,
    binary_path: &str,
    arguments: &str,
    start: StartMode,
) -> Result<ExecOutcome, RsisError> {
    let Some(services) = context.backend.service() else {
        return Err(RsisError::UnsupportedPlatform(
            "service actions are not available on this platform".to_string(),
        ));
    };
    rsis_platform::service::validate_service_name(name)?;
    let binary_path = context.resolve_path(binary_path)?;
    let binary_path = if binary_path.is_absolute() {
        binary_path
    } else {
        context.install_dir.join(binary_path)
    };
    let arguments = context.interpolate_text(arguments)?;
    let spec = rsis_platform::ServiceSpec {
        name: name.to_string(),
        display_name: display_name.to_string(),
        binary_path,
        arguments,
        start,
    };
    let outcome = services.install(&spec)?;
    let undo = match outcome {
        rsis_platform::ServiceInstallOutcome::Created => UndoRecord::ServiceInstalled {
            name: name.to_string(),
            created: true,
        },
        rsis_platform::ServiceInstallOutcome::Updated => UndoRecord::NoUndo {
            reason: "service already existed; configuration update is not reverted".to_string(),
        },
    };
    ok(undo)
}

fn service_start(context: &mut InstallContext, name: &str) -> Result<ExecOutcome, RsisError> {
    let Some(services) = context.backend.service() else {
        return Err(RsisError::UnsupportedPlatform(
            "service actions are not available on this platform".to_string(),
        ));
    };
    rsis_platform::service::validate_service_name(name)?;
    let outcome = services.start(name)?;
    let undo = match outcome {
        rsis_platform::ServiceStartOutcome::Started => UndoRecord::ServiceStarted {
            name: name.to_string(),
        },
        rsis_platform::ServiceStartOutcome::AlreadyRunning => UndoRecord::NoUndo {
            reason: "service was already running".to_string(),
        },
    };
    ok(undo)
}

fn service_stop(context: &mut InstallContext, name: &str) -> Result<ExecOutcome, RsisError> {
    let Some(services) = context.backend.service() else {
        return Err(RsisError::UnsupportedPlatform(
            "service actions are not available on this platform".to_string(),
        ));
    };
    rsis_platform::service::validate_service_name(name)?;
    let outcome = services.stop(name)?;
    let undo = match outcome {
        rsis_platform::ServiceStopOutcome::Stopped => UndoRecord::ServiceStopped {
            name: name.to_string(),
        },
        rsis_platform::ServiceStopOutcome::NotRunning => UndoRecord::NoUndo {
            reason: "service was already stopped".to_string(),
        },
    };
    ok(undo)
}

fn dll_registration(
    context: &mut InstallContext,
    path: &str,
    component: &Option<String>,
    register: bool,
) -> Result<ExecOutcome, RsisError> {
    if !context.component_selected(component) {
        return ok(UndoRecord::None);
    }
    let Some(dll) = context.backend.dll_registration() else {
        return Err(RsisError::UnsupportedPlatform(
            "DLL registration is not available on this platform".to_string(),
        ));
    };
    let path = context.resolve_path(path)?;
    if !path.is_file() {
        return Err(RsisError::Execution(format!(
            "DLL '{}' not found",
            path.display()
        )));
    }
    if register {
        dll.register(&path)?;
        ok(UndoRecord::DllRegistered {
            path: path.to_string_lossy().to_string(),
        })
    } else {
        dll.unregister(&path)?;
        ok(UndoRecord::NoUndo {
            reason: "DLL unregistration is not reversible".to_string(),
        })
    }
}

fn service_remove(context: &mut InstallContext, name: &str) -> Result<ExecOutcome, RsisError> {
    let Some(services) = context.backend.service() else {
        return Err(RsisError::UnsupportedPlatform(
            "service actions are not available on this platform".to_string(),
        ));
    };
    rsis_platform::service::validate_service_name(name)?;
    services.remove(name)?;
    ok(UndoRecord::NoUndo {
        reason: "service removal is not reversible".to_string(),
    })
}

fn log_message(
    context: &mut InstallContext,
    level: &'static str,
    message: &str,
) -> Result<ExecOutcome, RsisError> {
    let text = context.interpolate_text(message)?;
    Ok(ExecOutcome {
        undo: UndoRecord::None,
        output: None,
        message: Some((level, text)),
    })
}

fn dialog(
    _context: &mut InstallContext,
    message: &str,
    title: &str,
    silent_behavior: rsis_ir::types::SilentBehavior,
) -> Result<ExecOutcome, RsisError> {
    match silent_behavior {
        rsis_ir::types::SilentBehavior::Default => {
            let _ = (message, title);
            ok(UndoRecord::None)
        }
        rsis_ir::types::SilentBehavior::Fail => Err(RsisError::Execution(format!(
            "dialog '{}' cannot run in silent mode (set silent-behavior = \"default\")",
            if title.is_empty() { message } else { title }
        ))),
    }
}

#[allow(unused)]
fn unused_path_helpers() -> Option<PathBuf> {
    None
}
