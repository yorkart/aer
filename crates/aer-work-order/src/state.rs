use std::collections::BTreeMap;

use aer_events::RuntimeEvent;

use crate::ApprovalRecord;
use crate::WorkOrder;

#[derive(Debug, Default)]
pub(crate) struct StoreState {
    pub(crate) next_work_order: u64,
    pub(crate) next_event: u64,
    pub(crate) work_orders: BTreeMap<String, WorkOrder>,
    pub(crate) events: BTreeMap<String, Vec<RuntimeEvent>>,
    pub(crate) approvals: BTreeMap<String, Vec<ApprovalRecord>>,
}
