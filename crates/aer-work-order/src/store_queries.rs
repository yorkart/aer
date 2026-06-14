use crate::InMemoryWorkOrderStore;
use crate::WorkOrder;
use crate::WorkOrderError;
use crate::WorkOrderId;

impl InMemoryWorkOrderStore {
    pub fn get(&self, id: &WorkOrderId) -> Result<WorkOrder, WorkOrderError> {
        let state = self
            .state
            .lock()
            .map_err(|_| WorkOrderError::StorePoisoned)?;
        state
            .work_orders
            .get(&id.0)
            .cloned()
            .ok_or_else(|| WorkOrderError::NotFound(id.0.clone()))
    }

    pub fn list(&self) -> Result<Vec<WorkOrder>, WorkOrderError> {
        let state = self
            .state
            .lock()
            .map_err(|_| WorkOrderError::StorePoisoned)?;
        Ok(state.work_orders.values().cloned().collect())
    }

    pub fn events(
        &self,
        id: &WorkOrderId,
    ) -> Result<Vec<aer_events::RuntimeEvent>, WorkOrderError> {
        let state = self
            .state
            .lock()
            .map_err(|_| WorkOrderError::StorePoisoned)?;
        if !state.work_orders.contains_key(&id.0) {
            return Err(WorkOrderError::NotFound(id.0.clone()));
        }
        Ok(state.events.get(&id.0).cloned().unwrap_or_default())
    }
}
