use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::undo::UndoRecord;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordStatus {
    Prepared,
    Executed,
    Failed,
    RolledBack,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TxRecord {
    pub seq: u64,
    pub action_id: String,
    pub action_kind: String,
    pub status: RecordStatus,
    pub undo: UndoRecord,
    pub timestamp: u64,
}

#[derive(Serialize, Deserialize)]
struct ActiveTransaction {
    id: String,
    phase: String,
    started: u64,
}

pub struct Transaction {
    pub id: Uuid,
    pub phase: String,
    base: PathBuf,
    journal_path: PathBuf,
    active_path: PathBuf,
    file: Option<File>,
    next_seq: u64,
}

impl Transaction {
    pub fn begin(base_dir: &Path, phase: &str) -> Result<Transaction, rsis_ir::RsisError> {
        let transactions_dir = crate::journal_base(base_dir);
        std::fs::create_dir_all(&transactions_dir)?;
        let id = Uuid::now_v7();
        let dir = transactions_dir.join(id.to_string());
        std::fs::create_dir_all(dir.join("backups"))?;
        let journal_path = dir.join("journal.jsonl");
        let active_path = transactions_dir.join("active.json");
        let active = ActiveTransaction {
            id: id.to_string(),
            phase: phase.to_string(),
            started: now_unix(),
        };
        std::fs::write(
            &active_path,
            serde_json::to_vec(&active).map_err(json_error)?,
        )?;
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&journal_path)?;
        Ok(Transaction {
            id,
            phase: phase.to_string(),
            base: dir,
            journal_path,
            active_path,
            file: Some(file),
            next_seq: 1,
        })
    }

    pub fn backups_dir(&self) -> PathBuf {
        self.base.join("backups")
    }

    pub fn journal_path(&self) -> &Path {
        &self.journal_path
    }

    pub fn record(
        &mut self,
        action_id: &str,
        action_kind: &str,
        status: RecordStatus,
        undo: UndoRecord,
    ) -> Result<u64, rsis_ir::RsisError> {
        let record = TxRecord {
            seq: self.next_seq,
            action_id: action_id.to_string(),
            action_kind: action_kind.to_string(),
            status,
            undo,
            timestamp: now_unix(),
        };
        self.next_seq += 1;
        let line = serde_json::to_string(&record).map_err(json_error)?;
        let file = self
            .file
            .as_mut()
            .ok_or_else(|| rsis_ir::RsisError::Rollback("journal already closed".to_string()))?;
        writeln!(file, "{line}")?;
        file.sync_data()?;
        Ok(record.seq)
    }

    pub fn backup_file(
        &mut self,
        source: &Path,
        backup_id: &str,
    ) -> Result<PathBuf, rsis_ir::RsisError> {
        let target = self.backups_dir().join(backup_id);
        std::fs::copy(source, &target)?;
        Ok(target)
    }

    pub fn restore_backup(&self, backup_id: &str, target: &Path) -> Result<(), rsis_ir::RsisError> {
        let source = self.backups_dir().join(backup_id);
        std::fs::copy(&source, target)?;
        Ok(())
    }

    pub fn records(&self) -> Result<Vec<TxRecord>, rsis_ir::RsisError> {
        let file = File::open(&self.journal_path)?;
        let reader = BufReader::new(file);
        let mut records = Vec::new();
        for line in reader.lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            match serde_json::from_str::<TxRecord>(&line) {
                Ok(record) => records.push(record),
                Err(_) => break,
            }
        }
        Ok(records)
    }

    pub fn commit(mut self) -> Result<(), rsis_ir::RsisError> {
        self.file = None;
        if self.active_path.exists() {
            std::fs::remove_file(&self.active_path)?;
        }
        Ok(())
    }

    pub fn rollback(
        self,
        backend: &dyn rsis_platform::PlatformBackend,
    ) -> Result<(), rsis_ir::RsisError> {
        let result = crate::undo::rollback_journal_dir(&self.base, backend);
        if self.active_path.exists() {
            let _ = std::fs::remove_file(&self.active_path);
        }
        result
    }
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn json_error(error: serde_json::Error) -> rsis_ir::RsisError {
    rsis_ir::RsisError::Rollback(format!("journal serialization failed: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_base() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rsis-tx-test-{}", Uuid::now_v7()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn journal_records_round_trip() {
        let base = temp_base();
        let mut transaction = Transaction::begin(&base, "install").unwrap();
        let record_id = transaction
            .record(
                "file:0",
                "deploy.file",
                RecordStatus::Executed,
                UndoRecord::CreatedFile {
                    path: "C:\\target\\a.txt".to_string(),
                },
            )
            .unwrap();
        assert_eq!(record_id, 1);
        transaction
            .record(
                "registry:0",
                "registry.write",
                RecordStatus::Executed,
                UndoRecord::None,
            )
            .unwrap();
        let records = transaction.records().unwrap();
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].action_id, "file:0");
        assert_eq!(
            records[0].undo,
            UndoRecord::CreatedFile {
                path: "C:\\target\\a.txt".to_string()
            }
        );
        assert!(crate::journal_base(&base).join("active.json").exists());
        transaction.commit().unwrap();
        assert!(!crate::journal_base(&base).join("active.json").exists());
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn active_json_exists_while_transaction_open() {
        let base = temp_base();
        let transaction = Transaction::begin(&base, "install").unwrap();
        let outcome = crate::check_recovery(&base).unwrap();
        assert!(matches!(
            outcome,
            crate::RecoveryOutcome::NeedsRollback { .. }
        ));
        drop(transaction);
        std::fs::remove_file(crate::journal_base(&base).join("active.json")).unwrap();
        std::fs::remove_dir_all(&base).unwrap();
    }
}
