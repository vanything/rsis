use thiserror::Error;

#[derive(Debug, Error)]
pub enum RsisError {
    #[error("I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("configuration: {0}")]
    Config(String),
    #[error("semantic: {0}")]
    Semantic(String),
    #[error("expression: {0}")]
    Expression(String),
    #[error("execution: {0}")]
    Execution(String),
    #[error("rollback: {0}")]
    Rollback(String),
    #[error("package: {0}")]
    Package(String),
    #[error("not implemented: {0}")]
    NotImplemented(String),
    #[error("unsupported platform: {0}")]
    UnsupportedPlatform(String),
    #[error("platform: {0}")]
    Platform(String),
}

impl RsisError {
    /// The error as shown to the person running a generated binary: the text
    /// itself, without the internal category that `Display` adds for logs.
    pub fn message(&self) -> String {
        match self {
            RsisError::Io(error) => error.to_string(),
            RsisError::Config(message)
            | RsisError::Semantic(message)
            | RsisError::Expression(message)
            | RsisError::Execution(message)
            | RsisError::Rollback(message)
            | RsisError::Package(message)
            | RsisError::NotImplemented(message)
            | RsisError::UnsupportedPlatform(message)
            | RsisError::Platform(message) => message.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::RsisError;

    #[test]
    fn message_drops_the_category() {
        let error = RsisError::Execution("unknown component 'nope'".to_string());
        assert_eq!(error.to_string(), "execution: unknown component 'nope'");
        assert_eq!(error.message(), "unknown component 'nope'");
    }

    #[test]
    fn message_keeps_io_details() {
        let error = RsisError::Io(std::io::Error::other("disk full"));
        assert_eq!(error.message(), "disk full");
    }
}
