use std::collections::BTreeMap;

use crate::value::Value;

#[derive(Clone, Debug, Default)]
pub struct Context {
    vars: BTreeMap<String, Value>,
}

impl Context {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&mut self, name: impl Into<String>, value: Value) {
        self.vars.insert(name.into(), value);
    }

    pub fn get(&self, name: &str) -> Option<&Value> {
        self.vars.get(name)
    }

    pub fn contains(&self, name: &str) -> bool {
        self.vars.contains_key(name)
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.vars.keys().map(|key| key.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_and_reads_variables() {
        let mut context = Context::new();
        context.set("task.desktop", Value::Bool(true));
        context.set("install_dir", Value::Str("C:\\Apps".to_string()));
        assert_eq!(context.get("task.desktop"), Some(&Value::Bool(true)));
        assert_eq!(
            context.get("install_dir"),
            Some(&Value::Str("C:\\Apps".to_string()))
        );
        assert!(!context.contains("missing"));
    }
}
