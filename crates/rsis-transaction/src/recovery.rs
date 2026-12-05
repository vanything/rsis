use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct ActiveMarker {
    id: String,
    phase: String,
}

pub enum RecoveryOutcome {
    Clean,
    NeedsRollback {
        id: String,
        phase: String,
        journal: PathBuf,
    },
    NeedsCleanup,
}

pub fn check_recovery(base_dir: &Path) -> Result<RecoveryOutcome, rsis_ir::RsisError> {
    let active_path = crate::journal_base(base_dir).join("active.json");
    if !active_path.exists() {
        return Ok(RecoveryOutcome::Clean);
    }
    let data = std::fs::read(&active_path)?;
    let marker: ActiveMarker = match serde_json::from_slice(&data) {
        Ok(marker) => marker,
        Err(_) => return Ok(RecoveryOutcome::NeedsCleanup),
    };
    let journal = crate::journal_base(base_dir)
        .join(&marker.id)
        .join("journal.jsonl");
    if !journal.exists() {
        return Ok(RecoveryOutcome::NeedsCleanup);
    }
    Ok(RecoveryOutcome::NeedsRollback {
        id: marker.id,
        phase: marker.phase,
        journal,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_base_reports_clean() {
        let base = std::env::temp_dir().join(format!("rsis-recovery-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&base).unwrap();
        assert!(matches!(
            check_recovery(&base).unwrap(),
            RecoveryOutcome::Clean
        ));
        std::fs::remove_dir_all(&base).unwrap();
    }
}
