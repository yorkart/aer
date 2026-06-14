use aer_exec_policy::PolicyAssessment;
use aer_work_order::WorkOrder;
use codex_protocol::models::SandboxPermissions;

use crate::types::RuntimeExecution;

pub trait ExecutionRuntime {
    type Error: std::error::Error + Send + Sync + 'static;

    fn execute(
        &self,
        work_order: &WorkOrder,
        assessment: &PolicyAssessment,
        sandbox_permissions: SandboxPermissions,
    ) -> Result<RuntimeExecution, Self::Error>;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct NoopRuntime;

impl ExecutionRuntime for NoopRuntime {
    type Error = std::convert::Infallible;

    fn execute(
        &self,
        _work_order: &WorkOrder,
        _assessment: &PolicyAssessment,
        _sandbox_permissions: SandboxPermissions,
    ) -> Result<RuntimeExecution, Self::Error> {
        Ok(RuntimeExecution {
            exit_code: 0,
            message: Some("no-op runtime completed".to_string()),
            stdout: String::new(),
            stderr: String::new(),
            output_truncated: false,
        })
    }
}
