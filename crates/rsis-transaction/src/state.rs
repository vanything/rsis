use std::path::Path;

use serde::{Deserialize, Serialize};

use rsis_ir::types::{EnvironmentSnapshot, Scope};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallState {
    pub package_id: String,
    pub version: String,
    pub install_dir: String,
    pub scope: Scope,
    pub components: Vec<String>,
    pub tasks: Vec<String>,
    pub installed_at: u64,
    pub last_transaction: Option<String>,
    #[serde(default)]
    pub environment: Vec<EnvironmentSnapshot>,
    #[serde(default)]
    pub shared_files: Vec<String>,
}

impl InstallState {
    pub fn write(&self, base_dir: &Path) -> Result<(), rsis_ir::RsisError> {
        std::fs::create_dir_all(base_dir)?;
        let path = crate::state_path(base_dir);
        let data = serde_json::to_vec_pretty(self).map_err(|error| {
            rsis_ir::RsisError::Execution(format!("state serialization failed: {error}"))
        })?;
        std::fs::write(path, data)?;
        Ok(())
    }

    pub fn read(base_dir: &Path) -> Result<Option<InstallState>, rsis_ir::RsisError> {
        let path = crate::state_path(base_dir);
        if !path.exists() {
            return Ok(None);
        }
        let data = std::fs::read(&path)?;
        let state = serde_json::from_slice(&data).map_err(|error| {
            rsis_ir::RsisError::Execution(format!("state deserialization failed: {error}"))
        })?;
        Ok(Some(state))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_state() -> InstallState {
        InstallState {
            package_id: "com.example.axiom".to_string(),
            version: "1.2.3".to_string(),
            install_dir: r"C:\Apps\Axiom".to_string(),
            scope: Scope::User,
            components: vec!["core".to_string()],
            tasks: vec!["desktop_shortcut".to_string()],
            installed_at: 1_700_000_000,
            last_transaction: None,
            environment: vec![EnvironmentSnapshot {
                scope: Scope::User,
                name: "PATH".to_string(),
                value: Some(r"C:\Windows".to_string()),
            }],
            shared_files: vec![r"C:\Program Files\Shared\library.dll".to_string()],
        }
    }

    #[test]
    fn state_round_trips() {
        let base = std::env::temp_dir().join(format!("rsis-state-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&base).unwrap();
        assert!(InstallState::read(&base).unwrap().is_none());
        let state = sample_state();
        state.write(&base).unwrap();
        let loaded = InstallState::read(&base).unwrap().unwrap();
        assert_eq!(loaded, state);
        std::fs::remove_dir_all(&base).unwrap();
    }
}
