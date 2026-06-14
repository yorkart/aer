use thiserror::Error;

pub type Result<T> = std::result::Result<T, CodexErr>;

#[derive(Debug, Error)]
pub enum CodexErr {
    #[error("invalid request: {0}")]
    InvalidRequest(String),
    #[error("sandbox error: {0}")]
    Sandbox(String),
    #[error("landlock sandbox executable was not provided")]
    LandlockSandboxExecutableNotProvided,
    #[error("unsupported operation: {0}")]
    UnsupportedOperation(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}
