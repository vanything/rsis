use std::path::PathBuf;

use rsis_ir::RsisError;
use rsis_ir::types::StartMode;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceSpec {
    pub name: String,
    pub display_name: String,
    pub binary_path: PathBuf,
    pub arguments: String,
    pub start: StartMode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceInstallOutcome {
    Created,
    Updated,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceStartOutcome {
    Started,
    AlreadyRunning,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceStopOutcome {
    Stopped,
    NotRunning,
}

pub trait ServiceManager {
    fn install(&self, spec: &ServiceSpec) -> Result<ServiceInstallOutcome, RsisError>;

    fn start(&self, name: &str) -> Result<ServiceStartOutcome, RsisError>;

    fn stop(&self, name: &str) -> Result<ServiceStopOutcome, RsisError>;

    fn remove(&self, name: &str) -> Result<(), RsisError>;
}

pub fn validate_service_name(name: &str) -> Result<(), RsisError> {
    if name.trim().is_empty() {
        return Err(RsisError::Execution(
            "service name must not be empty".to_string(),
        ));
    }
    if name.len() > 256 {
        return Err(RsisError::Execution(
            "service name must be at most 256 characters".to_string(),
        ));
    }
    if name.contains('/') || name.contains('\\') {
        return Err(RsisError::Execution(format!(
            "service name '{name}' contains an invalid path separator"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::validate_service_name;

    #[test]
    fn service_name_validation() {
        assert!(validate_service_name("RsisExampleService").is_ok());
        assert!(validate_service_name("Rsis Example").is_ok());
        assert!(validate_service_name("").is_err());
        assert!(validate_service_name("   ").is_err());
        assert!(validate_service_name("Rsis/Service").is_err());
        assert!(validate_service_name("Rsis\\Service").is_err());
    }
}
