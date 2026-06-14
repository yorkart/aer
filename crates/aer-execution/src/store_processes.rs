use aer_events::OutputStream;
use aer_events::ProcessId;

use crate::Execution;
use crate::ExecutionError;
use crate::ExecutionId;
use crate::ExecutionStatus;
use crate::InMemoryExecutionStore;
use crate::ProcessAuditRecord;
use crate::audit::process_records_from_events;

impl InMemoryExecutionStore {
    pub fn process_records(
        &self,
        id: &ExecutionId,
    ) -> Result<Vec<ProcessAuditRecord>, ExecutionError> {
        let events = self.events(id)?;
        Ok(process_records_from_events(id, &events))
    }

    pub fn list_process_records(&self) -> Result<Vec<ProcessAuditRecord>, ExecutionError> {
        let state = self
            .state
            .lock()
            .map_err(|_| ExecutionError::StorePoisoned)?;
        let mut records = Vec::new();
        for (key, events) in &state.events {
            let id = ExecutionId(key.clone());
            if state.executions.contains_key(key) {
                records.extend(process_records_from_events(&id, events));
            }
        }
        Ok(records)
    }

    pub fn record_process_state(
        &self,
        id: &ExecutionId,
        process_id: ProcessId,
        state: impl Into<String>,
    ) -> Result<(), ExecutionError> {
        let mut store_state = self
            .state
            .lock()
            .map_err(|_| ExecutionError::StorePoisoned)?;
        if !store_state.executions.contains_key(&id.0) {
            return Err(ExecutionError::NotFound(id.0.clone()));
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
        id: &ExecutionId,
        process_id: ProcessId,
        stream: OutputStream,
        text: impl Into<String>,
    ) -> Result<(), ExecutionError> {
        let mut store_state = self
            .state
            .lock()
            .map_err(|_| ExecutionError::StorePoisoned)?;
        if !store_state.executions.contains_key(&id.0) {
            return Err(ExecutionError::NotFound(id.0.clone()));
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
        id: &ExecutionId,
        process_id: ProcessId,
        exit_code: i32,
    ) -> Result<Execution, ExecutionError> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| ExecutionError::StorePoisoned)?;
        let current = state
            .executions
            .get(id.0.as_str())
            .ok_or_else(|| ExecutionError::NotFound(id.0.clone()))?
            .status;
        if current.is_terminal() {
            return Err(ExecutionError::Terminal(current));
        }
        let target = if exit_code == 0 {
            ExecutionStatus::Completed
        } else {
            ExecutionStatus::Failed
        };
        let execution = Self::set_status_locked(&mut state, id, target)?;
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
        Ok(execution)
    }
}
