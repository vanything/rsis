use std::path::Path;

use rsis_ir::RsisError;

pub trait DllRegistration {
    fn register(&self, path: &Path) -> Result<(), RsisError>;

    fn unregister(&self, path: &Path) -> Result<(), RsisError>;
}
