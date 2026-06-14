use agent_execution_runtime::RuntimeError;

use crate::AckResponse;
use crate::ApprovalRecordsResponse;
use crate::ExecutionEventsResponse;
use crate::ExecutionIdRequest;
use crate::ExecutionResponse;
use crate::ExecutionStoreSnapshotRequest;
use crate::ExecutionStoreSnapshotResponse;
use crate::ListExecutionsResponse;
use crate::ProcessAuditRecordsResponse;
use crate::RuntimeSnapshotResponse;

use super::RuntimeProtocolAdapter;

impl<'a> RuntimeProtocolAdapter<'a> {
    pub fn snapshot(&self) -> Result<RuntimeSnapshotResponse, RuntimeError> {
        Ok(RuntimeSnapshotResponse {
            executions: self.runtime.list_executions()?,
            processes: self.runtime.list_processes()?,
            terminals: self.runtime.list_terminals()?,
        })
    }

    pub fn list_executions(&self) -> Result<ListExecutionsResponse, RuntimeError> {
        Ok(ListExecutionsResponse {
            executions: self.runtime.list_executions()?,
        })
    }

    pub fn get_execution(
        &self,
        request: ExecutionIdRequest,
    ) -> Result<ExecutionResponse, RuntimeError> {
        Ok(ExecutionResponse {
            execution: self.runtime.get_execution(&request.execution_id)?,
        })
    }

    pub fn execution_events(
        &self,
        request: ExecutionIdRequest,
    ) -> Result<ExecutionEventsResponse, RuntimeError> {
        Ok(ExecutionEventsResponse {
            events: self.runtime.execution_events(&request.execution_id)?,
        })
    }

    pub fn execution_store_snapshot(&self) -> Result<ExecutionStoreSnapshotResponse, RuntimeError> {
        Ok(ExecutionStoreSnapshotResponse {
            snapshot: self.runtime.execution_store_snapshot()?,
        })
    }

    pub fn replace_execution_store_snapshot(
        &self,
        request: ExecutionStoreSnapshotRequest,
    ) -> Result<AckResponse, RuntimeError> {
        self.runtime
            .replace_execution_store_snapshot(request.snapshot)?;
        Ok(AckResponse::OK)
    }

    pub fn approval_records(
        &self,
        request: ExecutionIdRequest,
    ) -> Result<ApprovalRecordsResponse, RuntimeError> {
        Ok(ApprovalRecordsResponse {
            records: self.runtime.approval_records(&request.execution_id)?,
        })
    }

    pub fn execution_process_records(
        &self,
        request: ExecutionIdRequest,
    ) -> Result<ProcessAuditRecordsResponse, RuntimeError> {
        Ok(ProcessAuditRecordsResponse {
            records: self
                .runtime
                .execution_process_records(&request.execution_id)?,
        })
    }

    pub fn list_process_records(&self) -> Result<ProcessAuditRecordsResponse, RuntimeError> {
        Ok(ProcessAuditRecordsResponse {
            records: self.runtime.list_process_records()?,
        })
    }
}
