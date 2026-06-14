use std::collections::BTreeMap;

use crate::ApprovalRecord;
use crate::ExecutionAuditTrail;
use crate::ExecutionError;
use crate::ExecutionStoreSnapshot;
use crate::InMemoryExecutionStore;
use crate::audit::parse_prefixed_u64;
use crate::state::StoreState;

impl InMemoryExecutionStore {
    pub fn from_snapshot(snapshot: ExecutionStoreSnapshot) -> Result<Self, ExecutionError> {
        let store = Self::default();
        store.replace_with_snapshot(snapshot)?;
        Ok(store)
    }

    pub fn snapshot(&self) -> Result<ExecutionStoreSnapshot, ExecutionError> {
        let state = self
            .state
            .lock()
            .map_err(|_| ExecutionError::StorePoisoned)?;
        Ok(ExecutionStoreSnapshot {
            executions: state
                .executions
                .values()
                .cloned()
                .map(|execution| {
                    let key = execution.id.0.clone();
                    ExecutionAuditTrail {
                        execution,
                        events: state.events.get(&key).cloned().unwrap_or_default(),
                        approvals: state.approvals.get(&key).cloned().unwrap_or_default(),
                    }
                })
                .collect(),
        })
    }

    pub fn replace_with_snapshot(
        &self,
        snapshot: ExecutionStoreSnapshot,
    ) -> Result<(), ExecutionError> {
        let mut next_execution = 0;
        let mut next_event = 0;
        let mut executions = BTreeMap::new();
        let mut events = BTreeMap::new();
        let mut approvals = BTreeMap::new();

        for trail in snapshot.executions {
            let id = trail.execution.id.clone();
            let key = id.0.clone();
            if trail
                .events
                .iter()
                .any(|event| event.execution_id.as_ref() != Some(&id))
            {
                return Err(ExecutionError::InvalidSnapshot(format!(
                    "event execution_id mismatch for {}",
                    id.0
                )));
            }
            if trail
                .approvals
                .iter()
                .any(|approval| approval.execution_id != id)
            {
                return Err(ExecutionError::InvalidSnapshot(format!(
                    "approval execution_id mismatch for {}",
                    id.0
                )));
            }

            if let Some(sequence) = parse_prefixed_u64(&key, "exec-") {
                next_execution = next_execution.max(sequence);
            }
            next_event = next_event.max(
                trail
                    .events
                    .iter()
                    .map(|event| event.sequence)
                    .max()
                    .unwrap_or_default(),
            );

            if executions.insert(key.clone(), trail.execution).is_some() {
                return Err(ExecutionError::InvalidSnapshot(format!(
                    "duplicate execution id {}",
                    id.0
                )));
            }
            events.insert(key.clone(), trail.events);
            approvals.insert(key, trail.approvals);
        }

        let mut state = self
            .state
            .lock()
            .map_err(|_| ExecutionError::StorePoisoned)?;
        *state = StoreState {
            next_execution,
            next_event,
            executions,
            events,
            approvals,
        };
        Ok(())
    }

    pub fn approval_records(
        &self,
        id: &crate::ExecutionId,
    ) -> Result<Vec<ApprovalRecord>, ExecutionError> {
        let state = self
            .state
            .lock()
            .map_err(|_| ExecutionError::StorePoisoned)?;
        if !state.executions.contains_key(&id.0) {
            return Err(ExecutionError::NotFound(id.0.clone()));
        }
        Ok(state.approvals.get(&id.0).cloned().unwrap_or_default())
    }
}
