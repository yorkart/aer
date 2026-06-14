use agent_execution_runtime::RuntimeError;

use crate::ExecCommandRequest;
use crate::ExecCommandResponse;
use crate::ExecutionIdRequest;
use crate::ResolveApprovalRequest;
use crate::ResolveApprovalResponse;
use crate::RunApprovedProcessRequest;
use crate::SpawnProcessRequest;
use crate::SpawnProcessResponse;

use super::RuntimeProtocolAdapter;

impl<'a> RuntimeProtocolAdapter<'a> {
    pub fn exec_command(
        &self,
        request: ExecCommandRequest,
    ) -> Result<ExecCommandResponse, RuntimeError> {
        Ok(self.runtime.exec_command(request.into())?.into())
    }

    pub fn run_approved_command(
        &self,
        request: ExecutionIdRequest,
    ) -> Result<ExecCommandResponse, RuntimeError> {
        Ok(self
            .runtime
            .run_approved_command(&request.execution_id)?
            .into())
    }

    pub fn spawn_process(
        &self,
        request: SpawnProcessRequest,
    ) -> Result<SpawnProcessResponse, RuntimeError> {
        Ok(self.runtime.spawn_process(request.into())?.into())
    }

    pub fn run_approved_process(
        &self,
        request: RunApprovedProcessRequest,
    ) -> Result<SpawnProcessResponse, RuntimeError> {
        Ok(self
            .runtime
            .run_approved_process(&request.execution_id, request.options.into())?
            .into())
    }

    pub fn resolve_approval(
        &self,
        request: ResolveApprovalRequest,
    ) -> Result<ResolveApprovalResponse, RuntimeError> {
        Ok(ResolveApprovalResponse {
            execution: self.runtime.resolve_approval(
                &request.execution_id,
                request.decision,
                request.reason,
            )?,
        })
    }
}
