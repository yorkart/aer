use std::collections::BTreeMap;

use crate::ApprovalRecord;
use crate::InMemoryWorkOrderStore;
use crate::WorkOrderAuditTrail;
use crate::WorkOrderError;
use crate::WorkOrderStoreSnapshot;
use crate::audit::parse_prefixed_u64;
use crate::state::StoreState;

impl InMemoryWorkOrderStore {
    pub fn from_snapshot(snapshot: WorkOrderStoreSnapshot) -> Result<Self, WorkOrderError> {
        let store = Self::default();
        store.replace_with_snapshot(snapshot)?;
        Ok(store)
    }

    pub fn snapshot(&self) -> Result<WorkOrderStoreSnapshot, WorkOrderError> {
        let state = self
            .state
            .lock()
            .map_err(|_| WorkOrderError::StorePoisoned)?;
        Ok(WorkOrderStoreSnapshot {
            work_orders: state
                .work_orders
                .values()
                .cloned()
                .map(|work_order| {
                    let key = work_order.id.0.clone();
                    WorkOrderAuditTrail {
                        work_order,
                        events: state.events.get(&key).cloned().unwrap_or_default(),
                        approvals: state.approvals.get(&key).cloned().unwrap_or_default(),
                    }
                })
                .collect(),
        })
    }

    pub fn replace_with_snapshot(
        &self,
        snapshot: WorkOrderStoreSnapshot,
    ) -> Result<(), WorkOrderError> {
        let mut next_work_order = 0;
        let mut next_event = 0;
        let mut work_orders = BTreeMap::new();
        let mut events = BTreeMap::new();
        let mut approvals = BTreeMap::new();

        for trail in snapshot.work_orders {
            let id = trail.work_order.id.clone();
            let key = id.0.clone();
            if trail
                .events
                .iter()
                .any(|event| event.work_order_id.as_ref() != Some(&id))
            {
                return Err(WorkOrderError::InvalidSnapshot(format!(
                    "event work_order_id mismatch for {}",
                    id.0
                )));
            }
            if trail
                .approvals
                .iter()
                .any(|approval| approval.work_order_id != id)
            {
                return Err(WorkOrderError::InvalidSnapshot(format!(
                    "approval work_order_id mismatch for {}",
                    id.0
                )));
            }

            if let Some(sequence) = parse_prefixed_u64(&key, "wo-") {
                next_work_order = next_work_order.max(sequence);
            }
            next_event = next_event.max(
                trail
                    .events
                    .iter()
                    .map(|event| event.sequence)
                    .max()
                    .unwrap_or_default(),
            );

            if work_orders.insert(key.clone(), trail.work_order).is_some() {
                return Err(WorkOrderError::InvalidSnapshot(format!(
                    "duplicate work order id {}",
                    id.0
                )));
            }
            events.insert(key.clone(), trail.events);
            approvals.insert(key, trail.approvals);
        }

        let mut state = self
            .state
            .lock()
            .map_err(|_| WorkOrderError::StorePoisoned)?;
        *state = StoreState {
            next_work_order,
            next_event,
            work_orders,
            events,
            approvals,
        };
        Ok(())
    }

    pub fn approval_records(
        &self,
        id: &crate::WorkOrderId,
    ) -> Result<Vec<ApprovalRecord>, WorkOrderError> {
        let state = self
            .state
            .lock()
            .map_err(|_| WorkOrderError::StorePoisoned)?;
        if !state.work_orders.contains_key(&id.0) {
            return Err(WorkOrderError::NotFound(id.0.clone()));
        }
        Ok(state.approvals.get(&id.0).cloned().unwrap_or_default())
    }
}
