#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ExprError {
    #[error("parse error at byte {position}: {message}")]
    Parse { message: String, position: usize },
    #[error("type error: {0}")]
    Type(String),
    #[error("runtime error: {0}")]
    Runtime(String),
}

impl ExprError {
    pub fn parse(message: impl Into<String>, position: usize) -> Self {
        ExprError::Parse {
            message: message.into(),
            position,
        }
    }

    pub fn type_error(message: impl Into<String>) -> Self {
        ExprError::Type(message.into())
    }

    pub fn runtime(message: impl Into<String>) -> Self {
        ExprError::Runtime(message.into())
    }
}
