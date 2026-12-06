use std::ffi::OsString;

use rsis_ir::RsisError;

pub trait Elevation {
    fn is_elevated(&self) -> bool;

    /// Re-runs this program elevated with `arguments`, waits for it to finish
    /// and returns its exit code. `visible` says whether the elevated process
    /// may show its console window.
    fn self_elevate(&self, arguments: &[OsString], visible: bool) -> Result<i32, RsisError>;
}
