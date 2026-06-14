use aer_events::OutputStream;
use aer_events::ProcessId;

use crate::InMemoryWorkOrderStore;
use crate::ProcessAuditRecord;
use crate::WorkOrder;
use crate::WorkOrderError;
use crate::WorkOrderId;
use crate::WorkOrderStatus;
use crate::audit::process_records_from_events;

impl InMemoryWorkOrderStore {
    pub fn process_records(
        &self,
        id: &WorkOrderId,
    ) -> Result<Vec<ProcessAuditRecord>, WorkOrderError> {
        let events = self.events(id)?;
        Ok(process_records_from_events(id, &events))
    }

    pub fn list_process_records(&self) -> Result<Vec<ProcessAuditRecord>, WorkOrderError> {
        let state = self
            .state
            .lock()
            .map_err(|_| WorkOrderError::StorePoisoned)?;
        let mut records = Vec::new();
        for (key, events) in &state.events {
            let id = WorkOrderId(key.clone());
            if state.work_orders.contains_key(key) {
                records.extend(process_records_from_events(&id, events));
            }
        }
        Ok(records)
    }

    pub fn record_process_state(
        &self,
        id: &WorkOrderId,
        process_id: ProcessId,
        state: impl Into<String>,
    ) -> Result<(), WorkOrderError> {
        let mut store_state = self
            .state
            .lock()
            .map_err(|_| WorkOrderError::StorePoisoned)?;
        if !store_state.work_orders.contains_key(&id.0) {
            return Err(WorkOrderError::NotFound(id.0.clone()));
        }
        Self::push_event_locked(
            &mut store_state,
            id,
            aer_events::RuntimeEventPayload::ProcessState {
                process_id,
                state: state.into(),
            },
        );
        Ok(())
    }

    pub fn record_output_delta(
        &self,
        id: &WorkOrderId,
        process_id: ProcessId,
        stream: OutputStream,
        text: impl Into<String>,
    ) -> Result<(), WorkOrderError> {
        let mut store_state = self
            .state
            .lock()
            .map_err(|_| WorkOrderError::StorePoisoned)?;
        if !store_state.work_orders.contains_key(&id.0) {
            return Err(WorkOrderError::NotFound(id.0.clone()));
        }
        Self::push_event_locked(
            &mut store_state,
            id,
            aer_events::RuntimeEventPayload::OutputDelta {
                process_id,
                stream,
                text: text.into(),
            },
        );
        Ok(())
    }

    pub fn finish_running_process(
        &self,
        id: &WorkOrderId,
        process_id: ProcessId,
        exit_code: i32,
    ) -> Result<WorkOrder, WorkOrderError> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| WorkOrderError::StorePoisoned)?;
        let current = state
            .work_orders
            .get(id.0.as_str())
            .ok_or_else(|| WorkOrderError::NotFound(id.0.clone()))?
            .status;
        if current.is_terminal() {
            return Err(WorkOrderError::Terminal(current));
        }
        let target = if exit_code == 0 {
            WorkOrderStatus::Completed
        } else {
            WorkOrderStatus::Failed
        };
        let work_order = Self::set_status_locked(&mut state, id, target)?;
        Self::push_event_locked(
            &mut state,
            id,
            aer_events::RuntimeEventPayload::ProcessState {
                process_id,
                state: format!("exited:{exit_code}"),
            },
        );
        Self::push_event_locked(
            &mut state,
            id,
            aer_events::RuntimeEventPayload::End {
                status: target.as_str().to_string(),
                message: Some(format!("process exited with code {exit_code}")),
            },
        );
        Ok(work_order)
    }
}
