use std::collections::BTreeMap;

use aer_events::RuntimeEvent;

use crate::ApprovalRecord;
use crate::Execution;

#[derive(Debug, Default)]
pub(crate) struct StoreState {
    pub(crate) next_execution: u64,
    pub(crate) next_event: u64,
    pub(crate) executions: BTreeMap<String, Execution>,
    pub(crate) events: BTreeMap<String, Vec<RuntimeEvent>>,
    pub(crate) approvals: BTreeMap<String, Vec<ApprovalRecord>>,
}
