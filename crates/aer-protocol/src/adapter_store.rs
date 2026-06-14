use agent_execution_runtime::RuntimeError;

use crate::AckResponse;
use crate::ApprovalRecordsResponse;
use crate::ListWorkOrdersResponse;
use crate::ProcessAuditRecordsResponse;
use crate::RuntimeSnapshotResponse;
use crate::WorkOrderEventsResponse;
use crate::WorkOrderIdRequest;
use crate::WorkOrderResponse;
use crate::WorkOrderStoreSnapshotRequest;
use crate::WorkOrderStoreSnapshotResponse;

use super::RuntimeProtocolAdapter;

impl<'a> RuntimeProtocolAdapter<'a> {
    pub fn snapshot(&self) -> Result<RuntimeSnapshotResponse, RuntimeError> {
        Ok(RuntimeSnapshotResponse {
            work_orders: self.runtime.list_work_orders()?,
            processes: self.runtime.list_processes()?,
            background_terminals: self.runtime.list_background_terminals()?,
        })
    }

    pub fn list_work_orders(&self) -> Result<ListWorkOrdersResponse, RuntimeError> {
        Ok(ListWorkOrdersResponse {
            work_orders: self.runtime.list_work_orders()?,
        })
    }

    pub fn get_work_order(
        &self,
        request: WorkOrderIdRequest,
    ) -> Result<WorkOrderResponse, RuntimeError> {
        Ok(WorkOrderResponse {
            work_order: self.runtime.get_work_order(&request.work_order_id)?,
        })
    }

    pub fn work_order_events(
        &self,
        request: WorkOrderIdRequest,
    ) -> Result<WorkOrderEventsResponse, RuntimeError> {
        Ok(WorkOrderEventsResponse {
            events: self.runtime.work_order_events(&request.work_order_id)?,
        })
    }

    pub fn work_order_store_snapshot(
        &self,
    ) -> Result<WorkOrderStoreSnapshotResponse, RuntimeError> {
        Ok(WorkOrderStoreSnapshotResponse {
            snapshot: self.runtime.work_order_store_snapshot()?,
        })
    }

    pub fn replace_work_order_store_snapshot(
        &self,
        request: WorkOrderStoreSnapshotRequest,
    ) -> Result<AckResponse, RuntimeError> {
        self.runtime
            .replace_work_order_store_snapshot(request.snapshot)?;
        Ok(AckResponse::OK)
    }

    pub fn approval_records(
        &self,
        request: WorkOrderIdRequest,
    ) -> Result<ApprovalRecordsResponse, RuntimeError> {
        Ok(ApprovalRecordsResponse {
            records: self.runtime.approval_records(&request.work_order_id)?,
        })
    }

    pub fn work_order_process_records(
        &self,
        request: WorkOrderIdRequest,
    ) -> Result<ProcessAuditRecordsResponse, RuntimeError> {
        Ok(ProcessAuditRecordsResponse {
            records: self
                .runtime
                .work_order_process_records(&request.work_order_id)?,
        })
    }

    pub fn list_process_records(&self) -> Result<ProcessAuditRecordsResponse, RuntimeError> {
        Ok(ProcessAuditRecordsResponse {
            records: self.runtime.list_process_records()?,
        })
    }
}
