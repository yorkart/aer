use aer_execution::ExecutionError;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ExecutionOrchestratorError {
    #[error(transparent)]
    Execution(#[from] ExecutionError),
    #[error("runtime failed: {0}")]
    Runtime(Box<dyn std::error::Error + Send + Sync>),
}
