use std::path::Path;

use rsis_ir::RsisError;
use rsis_ir::types::{RegistryRoot, Scope};

use crate::{Registry, RegistryData};

pub const SHARED_DLLS_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\SharedDLLs";

fn root(scope: Scope) -> RegistryRoot {
    match scope {
        Scope::User => RegistryRoot::Hkcu,
        Scope::Machine => RegistryRoot::Hklm,
    }
}

fn value_name(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\\")
}

fn read_count(registry: &dyn Registry, scope: Scope, path: &str) -> Result<u32, RsisError> {
    match registry.read(root(scope), SHARED_DLLS_KEY, path)? {
        Some(RegistryData::Dword(count)) => Ok(count),
        Some(RegistryData::Qword(count)) => Ok(count.min(u32::MAX as u64) as u32),
        Some(RegistryData::Str(text)) | Some(RegistryData::ExpandStr(text)) => {
            Ok(text.trim().parse::<u32>().unwrap_or(0))
        }
        Some(RegistryData::MultiStr(_)) | None => Ok(0),
    }
}

pub fn add_ref(registry: &dyn Registry, scope: Scope, path: &Path) -> Result<u32, RsisError> {
    let name = value_name(path);
    let count = read_count(registry, scope, &name)?.saturating_add(1);
    registry.write(
        root(scope),
        SHARED_DLLS_KEY,
        &name,
        &RegistryData::Dword(count),
    )?;
    Ok(count)
}

pub fn release_ref(registry: &dyn Registry, scope: Scope, path: &Path) -> Result<u32, RsisError> {
    let name = value_name(path);
    let count = read_count(registry, scope, &name)?;
    if count <= 1 {
        if count == 1 {
            registry.delete_value(root(scope), SHARED_DLLS_KEY, &name)?;
        }
        Ok(0)
    } else {
        let count = count - 1;
        registry.write(
            root(scope),
            SHARED_DLLS_KEY,
            &name,
            &RegistryData::Dword(count),
        )?;
        Ok(count)
    }
}
#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::path::Path;

    use rsis_ir::types::RegistryRoot;

    use super::*;

    #[derive(Default)]
    struct FakeRegistry {
        values: RefCell<BTreeMap<String, RegistryData>>,
    }

    impl Registry for FakeRegistry {
        fn key_exists(&self, _root: RegistryRoot, _key: &str) -> Result<bool, RsisError> {
            Ok(true)
        }

        fn read(
            &self,
            root: RegistryRoot,
            key: &str,
            name: &str,
        ) -> Result<Option<RegistryData>, RsisError> {
            Ok(self
                .values
                .borrow()
                .get(&format!("{root:?}|{key}|{name}"))
                .cloned())
        }

        fn write(
            &self,
            root: RegistryRoot,
            key: &str,
            name: &str,
            data: &RegistryData,
        ) -> Result<(), RsisError> {
            self.values
                .borrow_mut()
                .insert(format!("{root:?}|{key}|{name}"), data.clone());
            Ok(())
        }

        fn delete_value(&self, root: RegistryRoot, key: &str, name: &str) -> Result<(), RsisError> {
            self.values
                .borrow_mut()
                .remove(&format!("{root:?}|{key}|{name}"));
            Ok(())
        }

        fn delete_key(&self, _root: RegistryRoot, _key: &str) -> Result<(), RsisError> {
            Ok(())
        }

        fn subkeys(&self, _root: RegistryRoot, _key: &str) -> Result<Vec<String>, RsisError> {
            Ok(Vec::new())
        }
    }

    #[test]
    fn shared_reference_counts_round_trip() {
        let registry = FakeRegistry::default();
        let path = Path::new(r"C:\Program Files\Shared\library.dll");
        assert_eq!(add_ref(&registry, Scope::User, path).unwrap(), 1);
        assert_eq!(add_ref(&registry, Scope::User, path).unwrap(), 2);
        assert_eq!(release_ref(&registry, Scope::User, path).unwrap(), 1);
        assert_eq!(release_ref(&registry, Scope::User, path).unwrap(), 0);
        assert_eq!(release_ref(&registry, Scope::User, path).unwrap(), 0);
        assert!(
            registry
                .read(RegistryRoot::Hkcu, SHARED_DLLS_KEY, &path.to_string_lossy())
                .unwrap()
                .is_none()
        );
    }
}
