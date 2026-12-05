use std::fmt;
use std::ops::Range;

#[derive(Clone, Debug)]
pub struct ConfigError {
    message: String,
    line: Option<usize>,
    column: Option<usize>,
}

impl ConfigError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            line: None,
            column: None,
        }
    }

    pub fn with_location(mut self, source: &str, span: Range<usize>) -> Self {
        let span_start = span.start.min(source.len());
        let before = &source[..span_start];
        self.line = Some(before.matches('\n').count() + 1);
        self.column = Some(span_start - before.rfind('\n').map_or(0, |i| i + 1) + 1);
        self
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn line(&self) -> Option<usize> {
        self.line
    }

    pub fn column(&self) -> Option<usize> {
        self.column
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)?;
        if let Some(line) = self.line
            && let Some(column) = self.column
        {
            write!(f, " (line {line}, column {column})")?;
        }
        Ok(())
    }
}

impl std::error::Error for ConfigError {}

impl From<toml::de::Error> for ConfigError {
    fn from(error: toml::de::Error) -> Self {
        ConfigError::new(error.to_string())
    }
}
