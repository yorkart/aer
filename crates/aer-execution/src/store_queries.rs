use crate::Execution;
use crate::ExecutionError;
use crate::ExecutionId;
use crate::InMemoryExecutionStore;

impl InMemoryExecutionStore {
    pub fn get(&self, id: &ExecutionId) -> Result<Execution, ExecutionError> {
        let state = self
            .state
            .lock()
            .map_err(|_| ExecutionError::StorePoisoned)?;
        state
            .executions
            .get(&id.0)
            .cloned()
            .ok_or_else(|| ExecutionError::NotFound(id.0.clone()))
    }

    pub fn list(&self) -> Result<Vec<Execution>, ExecutionError> {
        let state = self
            .state
            .lock()
            .map_err(|_| ExecutionError::StorePoisoned)?;
        Ok(state.executions.values().cloned().collect())
    }

    pub fn events(
        &self,
        id: &ExecutionId,
    ) -> Result<Vec<aer_events::RuntimeEvent>, ExecutionError> {
        let state = self
            .state
            .lock()
            .map_err(|_| ExecutionError::StorePoisoned)?;
        if !state.executions.contains_key(&id.0) {
            return Err(ExecutionError::NotFound(id.0.clone()));
        }
        Ok(state.events.get(&id.0).cloned().unwrap_or_default())
    }
}
