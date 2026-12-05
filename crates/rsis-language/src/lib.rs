use std::collections::BTreeMap;

#[derive(Debug, thiserror::Error)]
pub enum LanguageError {
    #[error("language table parse error: {0}")]
    Parse(String),
    #[error("language '{0}' not found")]
    MissingLanguage(String),
}

#[derive(Clone, Debug, Default)]
pub struct LanguageTable {
    pub id: String,
    messages: BTreeMap<String, String>,
}

impl LanguageTable {
    pub fn parse(id: &str, text: &str) -> Result<LanguageTable, LanguageError> {
        let value: toml::Value =
            toml::from_str(text).map_err(|error| LanguageError::Parse(error.to_string()))?;
        let mut messages = BTreeMap::new();
        flatten_table(&mut messages, "", &value);
        Ok(LanguageTable {
            id: id.to_string(),
            messages,
        })
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.messages.get(key).map(|value| value.as_str())
    }
}

fn flatten_table(out: &mut BTreeMap<String, String>, prefix: &str, value: &toml::Value) {
    match value {
        toml::Value::Table(table) => {
            for (key, value) in table {
                let next = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                flatten_table(out, &next, value);
            }
        }
        toml::Value::String(text) if !prefix.is_empty() => {
            out.insert(prefix.to_string(), text.clone());
        }
        toml::Value::Integer(number) if !prefix.is_empty() => {
            out.insert(prefix.to_string(), number.to_string());
        }
        toml::Value::Boolean(boolean) if !prefix.is_empty() => {
            out.insert(prefix.to_string(), boolean.to_string());
        }
        _ => {}
    }
}

pub struct LanguageRegistry {
    default: LanguageTable,
    tables: BTreeMap<String, LanguageTable>,
    current: String,
}

impl LanguageRegistry {
    pub fn new(default: LanguageTable) -> Self {
        let current = default.id.clone();
        Self {
            default,
            tables: BTreeMap::new(),
            current,
        }
    }

    pub fn add(&mut self, table: LanguageTable) {
        self.tables.insert(table.id.clone(), table);
    }

    pub fn select(&mut self, language: &str) {
        if self.tables.contains_key(language) || self.default.id == language {
            self.current = language.to_string();
        }
    }

    pub fn selected(&self) -> &str {
        &self.current
    }

    pub fn t<'a>(&'a self, key: &'a str) -> &'a str {
        let current = self.tables.get(&self.current).unwrap_or(&self.default);
        current
            .get(key)
            .or_else(|| self.default.get(key))
            .unwrap_or(key)
    }
}

pub fn builtin_english() -> LanguageTable {
    let mut messages = BTreeMap::new();
    messages.insert("install.start".to_string(), "Installing".to_string());
    messages.insert(
        "install.done".to_string(),
        "Installation complete".to_string(),
    );
    messages.insert(
        "install.failed".to_string(),
        "Installation failed".to_string(),
    );
    messages.insert("uninstall.start".to_string(), "Uninstalling".to_string());
    messages.insert(
        "uninstall.done".to_string(),
        "Uninstallation complete".to_string(),
    );
    messages.insert(
        "recovery.rollback".to_string(),
        "Recovering previous install".to_string(),
    );
    LanguageTable {
        id: "en-US".to_string(),
        messages,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falls_back_to_default_language() {
        let language = LanguageRegistry::new(builtin_english());
        assert_eq!(language.t("install.start"), "Installing");
        assert_eq!(language.t("missing.key"), "missing.key");
    }

    #[test]
    fn selects_loaded_language() {
        let mut language = LanguageRegistry::new(builtin_english());
        let table = LanguageTable::parse("zh-CN", "install.start = \"正在安装\"\n").unwrap();
        language.add(table);
        language.select("zh-CN");
        assert_eq!(language.t("install.start"), "正在安装");
        assert_eq!(language.t("install.done"), "Installation complete");
    }

    #[test]
    fn rejects_invalid_toml() {
        assert!(LanguageTable::parse("en", "not toml =").is_err());
    }
}
