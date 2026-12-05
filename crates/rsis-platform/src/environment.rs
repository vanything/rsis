use rsis_ir::RsisError;
use rsis_ir::types::Scope;

pub trait Environment {
    fn read(&self, scope: Scope, name: &str) -> Result<Option<String>, RsisError>;

    fn write(&self, scope: Scope, name: &str, value: &str) -> Result<(), RsisError>;

    fn delete(&self, scope: Scope, name: &str) -> Result<(), RsisError>;

    fn broadcast_change(&self) -> Result<(), RsisError>;
}
