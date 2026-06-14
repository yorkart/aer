use thiserror::Error;

use crate::models::ExecutionStatus;

#[derive(Debug, Error)]
pub enum ExecutionError {
    #[error("execution not found: {0}")]
    NotFound(String),
    #[error("execution is already terminal: {0:?}")]
    Terminal(ExecutionStatus),
    #[error("invalid execution transition from {from:?} to {to:?}")]
    InvalidTransition {
        from: ExecutionStatus,
        to: ExecutionStatus,
    },
    #[error("execution store mutex was poisoned")]
    StorePoisoned,
    #[error("command request argv cannot be empty")]
    EmptyCommand,
    #[error("invalid execution store snapshot: {0}")]
    InvalidSnapshot(String),
}
