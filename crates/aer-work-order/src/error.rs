use thiserror::Error;

use crate::models::WorkOrderStatus;

#[derive(Debug, Error)]
pub enum WorkOrderError {
    #[error("work order not found: {0}")]
    NotFound(String),
    #[error("work order is already terminal: {0:?}")]
    Terminal(WorkOrderStatus),
    #[error("invalid work-order transition from {from:?} to {to:?}")]
    InvalidTransition {
        from: WorkOrderStatus,
        to: WorkOrderStatus,
    },
    #[error("work-order store mutex was poisoned")]
    StorePoisoned,
    #[error("command request argv cannot be empty")]
    EmptyCommand,
    #[error("invalid work-order store snapshot: {0}")]
    InvalidSnapshot(String),
}
