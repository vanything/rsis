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
