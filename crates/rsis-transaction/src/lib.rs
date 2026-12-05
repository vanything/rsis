pub mod journal;
pub mod recovery;
pub mod state;
pub mod undo;

pub use journal::{RecordStatus, Transaction, TxRecord};
pub use recovery::{RecoveryOutcome, check_recovery};
pub use state::InstallState;
pub use undo::{
    UndoRecord, apply_undo, data_to_snapshot, remove_path_entry, rollback_journal_dir,
    rollback_records,
};

use std::path::{Path, PathBuf};

pub fn journal_base(base_dir: &Path) -> PathBuf {
    base_dir.join("transactions")
}

pub fn state_path(base_dir: &Path) -> PathBuf {
    base_dir.join("state.json")
}

pub fn log_path(base_dir: &Path) -> PathBuf {
    base_dir.join("logs").join("install.log")
}
