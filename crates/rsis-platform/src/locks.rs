use std::path::PathBuf;

use rsis_ir::RsisError;

pub trait FileLockSession {
    fn app_names(&self) -> Vec<String> {
        Vec::new()
    }

    fn restart(&mut self) -> Result<(), RsisError>;
}

pub trait FileLockManager {
    fn release(&self, paths: &[PathBuf]) -> Result<Option<Box<dyn FileLockSession>>, RsisError>;
}
