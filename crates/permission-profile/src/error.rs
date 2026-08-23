use thiserror::Error;

pub type Result<T> = std::result::Result<T, CodexErr>;

#[derive(Debug, Error)]
pub enum SandboxErr {
    #[cfg(target_os = "linux")]
    #[error("seccomp setup error")]
    SeccompInstall(#[from] seccompiler::Error),
    #[cfg(target_os = "linux")]
    #[error("seccomp backend error")]
    SeccompBackend(#[from] seccompiler::BackendError),
    #[error("Landlock was not able to fully enforce all sandbox rules")]
    LandlockRestrict,
}

#[derive(Debug, Error)]
pub enum CodexErr {
    #[error("invalid request: {0}")]
    InvalidRequest(String),
    #[error("sandbox error: {0}")]
    Sandbox(#[from] SandboxErr),
    #[error("landlock sandbox executable was not provided")]
    LandlockSandboxExecutableNotProvided,
    #[error("unsupported operation: {0}")]
    UnsupportedOperation(String),
    #[error("fatal error: {0}")]
    Fatal(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[cfg(target_os = "linux")]
    #[error(transparent)]
    LandlockRuleset(#[from] landlock::RulesetError),
    #[cfg(target_os = "linux")]
    #[error(transparent)]
    LandlockPathFd(#[from] landlock::PathFdError),
}
