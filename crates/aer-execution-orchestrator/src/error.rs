use aer_work_order::WorkOrderError;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ExecutionOrchestratorError {
    #[error(transparent)]
    WorkOrder(#[from] WorkOrderError),
    #[error("runtime failed: {0}")]
    Runtime(Box<dyn std::error::Error + Send + Sync>),
}
