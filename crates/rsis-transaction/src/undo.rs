use std::path::Path;

use serde::{Deserialize, Serialize};

use rsis_platform::RegistryData;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UndoRecord {
    None,
    CreatedFile {
        path: String,
    },
    OverwroteFile {
        path: String,
        backup_id: String,
    },
    CreatedDirectory {
        path: String,
    },
    CreatedRegistryKey {
        root: String,
        key: String,
    },
    RegistryValue {
        root: String,
        key: String,
        name: String,
        prior: Option<RegistrySnapshot>,
    },
    EnvironmentValue {
        scope: String,
        name: String,
        prior: Option<String>,
    },
    PathEntry {
        scope: String,
        name: String,
        added: String,
    },
    CreatedShortcut {
        path: String,
    },
    ProcessStarted {
        image_name: String,
    },
    ServiceInstalled {
        name: String,
        created: bool,
    },
    ServiceStarted {
        name: String,
    },
    ServiceStopped {
        name: String,
    },
    SharedFileRef {
        scope: String,
        path: String,
    },
    DllRegistered {
        path: String,
    },
    NoUndo {
        reason: String,
    },
    Composite(Vec<UndoRecord>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistrySnapshot {
    pub value_type: String,
    pub data: String,
    pub is_multi: bool,
}

pub fn apply_undo(
    undo: &UndoRecord,
    backend: &dyn rsis_platform::PlatformBackend,
    backups_dir: &Path,
) -> Result<(), rsis_ir::RsisError> {
    use rsis_ir::RsisError;
    use rsis_ir::types::{RegistryRoot, Scope};
    let parse_root = |text: &str| -> Result<RegistryRoot, RsisError> {
        match text {
            "HKCU" => Ok(RegistryRoot::Hkcu),
            "HKLM" => Ok(RegistryRoot::Hklm),
            "HKCR" => Ok(RegistryRoot::Hkcr),
            "HKU" => Ok(RegistryRoot::Hku),
            "HKCC" => Ok(RegistryRoot::Hkcc),
            other => Err(RsisError::Rollback(format!(
                "unknown registry root '{other}'"
            ))),
        }
    };
    match undo {
        UndoRecord::None | UndoRecord::NoUndo { .. } => Ok(()),
        UndoRecord::Composite(items) => {
            for item in items.iter().rev() {
                let _ = apply_undo(item, backend, backups_dir);
            }
            Ok(())
        }
        UndoRecord::CreatedFile { path } => {
            let path = Path::new(path);
            if backend.fs().file_exists(path) {
                let _ = backend.fs().delete_file(path);
            }
            Ok(())
        }
        UndoRecord::OverwroteFile { path, backup_id } => {
            let source = backups_dir.join(backup_id);
            std::fs::copy(&source, Path::new(path))?;
            Ok(())
        }
        UndoRecord::CreatedDirectory { path } => {
            let path = Path::new(path);
            if backend.fs().dir_exists(path) {
                let _ = backend.fs().remove_dir(path);
            }
            Ok(())
        }
        UndoRecord::CreatedRegistryKey { root, key } => {
            let root = parse_root(root)?;
            let _ = backend.registry().map(|registry| {
                let _ = registry.delete_key(root, key);
            });
            Ok(())
        }
        UndoRecord::RegistryValue {
            root,
            key,
            name,
            prior,
        } => {
            let root = parse_root(root)?;
            let Some(registry) = backend.registry() else {
                return Ok(());
            };
            match prior {
                Some(snapshot) => {
                    let data = snapshot_to_data(snapshot);
                    registry.write(root, key, name, &data)
                }
                None => {
                    let _ = registry.delete_value(root, key, name);
                    Ok(())
                }
            }
        }
        UndoRecord::EnvironmentValue { scope, name, prior } => {
            let scope = match scope.as_str() {
                "machine" => Scope::Machine,
                _ => Scope::User,
            };
            let environment = backend.environment();
            match prior {
                Some(value) => environment.write(scope, name, value),
                None => {
                    let _ = environment.delete(scope, name);
                    Ok(())
                }
            }
        }
        UndoRecord::PathEntry { scope, name, added } => {
            let scope = match scope.as_str() {
                "machine" => Scope::Machine,
                _ => Scope::User,
            };
            let environment = backend.environment();
            let Some(current) = environment.read(scope, name)? else {
                return Ok(());
            };
            let removed = remove_path_entry(&current, added);
            if removed != current {
                environment.write(scope, name, &removed)?;
                let _ = environment.broadcast_change();
            }
            Ok(())
        }
        UndoRecord::CreatedShortcut { path } => {
            let path = Path::new(path);
            if path.exists() {
                let _ = std::fs::remove_file(path);
            }
            Ok(())
        }
        UndoRecord::ProcessStarted { image_name } => {
            let _ = backend.process().stop_by_image_name(image_name, 5000, true);
            Ok(())
        }
        UndoRecord::ServiceInstalled { name, created } => {
            if *created && let Some(services) = backend.service() {
                let _ = services.remove(name);
            }
            Ok(())
        }
        UndoRecord::ServiceStarted { name } => {
            if let Some(services) = backend.service() {
                let _ = services.stop(name);
            }
            Ok(())
        }
        UndoRecord::ServiceStopped { name } => {
            if let Some(services) = backend.service() {
                let _ = services.start(name);
            }
            Ok(())
        }
        UndoRecord::SharedFileRef { scope, path } => {
            let scope = match scope.as_str() {
                "user" => Scope::User,
                "machine" => Scope::Machine,
                _ => return Ok(()),
            };
            if let Some(registry) = backend.registry() {
                let _ = rsis_platform::shared::release_ref(registry, scope, Path::new(path));
            }
            Ok(())
        }
        UndoRecord::DllRegistered { path } => {
            if let Some(dll) = backend.dll_registration() {
                let _ = dll.unregister(Path::new(path));
            }
            Ok(())
        }
    }
}

fn snapshot_to_data(snapshot: &RegistrySnapshot) -> rsis_platform::RegistryData {
    match snapshot.value_type.as_str() {
        "expand_string" => RegistryData::ExpandStr(snapshot.data.clone()),
        "dword" => RegistryData::Dword(snapshot.data.parse::<u32>().unwrap_or(0)),
        "qword" => RegistryData::Qword(snapshot.data.parse::<u64>().unwrap_or(0)),
        "multi_string" if snapshot.is_multi => RegistryData::MultiStr(
            snapshot
                .data
                .split('\u{0}')
                .map(str::to_string)
                .filter(|part| !part.is_empty())
                .collect(),
        ),
        _ => RegistryData::Str(snapshot.data.clone()),
    }
}

pub fn data_to_snapshot(data: &rsis_platform::RegistryData) -> RegistrySnapshot {
    match data {
        RegistryData::Str(value) => RegistrySnapshot {
            value_type: "string".to_string(),
            data: value.clone(),
            is_multi: false,
        },
        RegistryData::ExpandStr(value) => RegistrySnapshot {
            value_type: "expand_string".to_string(),
            data: value.clone(),
            is_multi: false,
        },
        RegistryData::Dword(value) => RegistrySnapshot {
            value_type: "dword".to_string(),
            data: value.to_string(),
            is_multi: false,
        },
        RegistryData::Qword(value) => RegistrySnapshot {
            value_type: "qword".to_string(),
            data: value.to_string(),
            is_multi: false,
        },
        RegistryData::MultiStr(values) => RegistrySnapshot {
            value_type: "multi_string".to_string(),
            data: values.join("\u{0}"),
            is_multi: true,
        },
    }
}

pub fn remove_path_entry(path: &str, entry: &str) -> String {
    let separator = if path.contains(';') { ';' } else { ':' };
    path.split(separator)
        .filter(|part| !part.trim().is_empty())
        .filter(|part| !part.eq_ignore_ascii_case(entry.trim()))
        .collect::<Vec<&str>>()
        .join(&separator.to_string())
}

pub fn rollback_records(
    records: &[crate::journal::TxRecord],
    backups_dir: &Path,
    backend: &dyn rsis_platform::PlatformBackend,
) -> Result<(), rsis_ir::RsisError> {
    for record in records.iter().rev() {
        let _ = apply_undo(&record.undo, backend, backups_dir);
    }
    Ok(())
}

pub fn rollback_journal_dir(
    journal_dir: &Path,
    backend: &dyn rsis_platform::PlatformBackend,
) -> Result<(), rsis_ir::RsisError> {
    let journal_path = journal_dir.join("journal.jsonl");
    if !journal_path.exists() {
        return Ok(());
    }
    let text = std::fs::read_to_string(&journal_path)?;
    let mut records = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<crate::journal::TxRecord>(line) {
            Ok(record) => records.push(record),
            Err(_) => break,
        }
    }
    rollback_records(&records, &journal_dir.join("backups"), backend)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_only_matching_path_entry() {
        let path = r"C:\Apps\Axiom\bin;C:\Windows\System32;C:\Other";
        let removed = remove_path_entry(path, r"c:\apps\axiom\bin");
        assert_eq!(removed, r"C:\Windows\System32;C:\Other");
        let untouched = remove_path_entry(path, r"D:\Missing");
        assert_eq!(untouched, path);
    }

    #[test]
    fn undo_file_operations() {
        let backend: &dyn rsis_platform::PlatformBackend = &rsis_platform_windows::BACKEND;
        let root = std::env::temp_dir().join(format!("rsis-undo-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("created.txt");
        std::fs::write(&file, "new").unwrap();
        let mut transaction = crate::Transaction::begin(&root, "install").unwrap();

        let undo = UndoRecord::CreatedFile {
            path: file.to_string_lossy().to_string(),
        };
        apply_undo(&undo, backend, &transaction.backups_dir()).unwrap();
        assert!(!file.exists());

        let overwritten = root.join("overwritten.txt");
        std::fs::write(&overwritten, "new content").unwrap();
        let backup = transaction.backup_file(&overwritten, "backup-1").unwrap();
        std::fs::write(&backup, "old content").unwrap();
        let undo = UndoRecord::OverwroteFile {
            path: overwritten.to_string_lossy().to_string(),
            backup_id: "backup-1".to_string(),
        };
        apply_undo(&undo, backend, &transaction.backups_dir()).unwrap();
        assert_eq!(
            std::fs::read_to_string(&overwritten).unwrap(),
            "old content"
        );

        transaction.commit().unwrap();
        std::fs::remove_dir_all(&root).unwrap();
    }
}
