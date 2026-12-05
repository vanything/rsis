use rsis_ir::RsisError;
use rsis_ir::types::RegistryRoot;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegistryData {
    Str(String),
    ExpandStr(String),
    Dword(u32),
    Qword(u64),
    MultiStr(Vec<String>),
}

impl RegistryData {
    pub fn as_string(&self) -> String {
        match self {
            RegistryData::Str(value) | RegistryData::ExpandStr(value) => value.clone(),
            RegistryData::Dword(value) => value.to_string(),
            RegistryData::Qword(value) => value.to_string(),
            RegistryData::MultiStr(values) => values.join("\u{0}"),
        }
    }
}

pub trait Registry {
    fn set_view(&self, _view: rsis_ir::types::RegistryView) {}

    fn key_exists(&self, root: RegistryRoot, key: &str) -> Result<bool, RsisError>;

    fn read(
        &self,
        root: RegistryRoot,
        key: &str,
        name: &str,
    ) -> Result<Option<RegistryData>, RsisError>;

    fn write(
        &self,
        root: RegistryRoot,
        key: &str,
        name: &str,
        data: &RegistryData,
    ) -> Result<(), RsisError>;

    fn delete_value(&self, root: RegistryRoot, key: &str, name: &str) -> Result<(), RsisError>;

    fn delete_key(&self, root: RegistryRoot, key: &str) -> Result<(), RsisError>;

    fn subkeys(&self, root: RegistryRoot, key: &str) -> Result<Vec<String>, RsisError>;
}
