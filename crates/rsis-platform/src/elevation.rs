use rsis_ir::RsisError;

pub trait Elevation {
    fn is_elevated(&self) -> bool;

    fn self_elevate(&self, arguments: &[String]) -> Result<(), RsisError>;
}
