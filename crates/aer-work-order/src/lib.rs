use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::Mutex;

use aer_events::ApprovalDecision;
use aer_events::EventId;
use aer_events::OutputStream;
use aer_events::ProcessId;
use aer_events::RuntimeEvent;
use aer_events::RuntimeEventPayload;
pub use aer_events::WorkOrderId;
use aer_events::unix_timestamp_ms;
use codex_protocol::models::ActivePermissionProfile;
use codex_protocol::models::AdditionalPermissionProfile;
use codex_protocol::models::PermissionProfile;
use codex_protocol::models::SandboxPermissions;
use codex_utils_absolute_path::AbsolutePathBuf;
use serde::Deserialize;
use serde::Serialize;
use thiserror::Error;

#[derive(Debug, Clone, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub struct SessionId(pub String);

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct PermissionProfileSnapshot {
    pub active: ActivePermissionProfile,
    pub effective: PermissionProfile,
    #[serde(default, skip_serializing_if = "AdditionalPermissionProfile::is_empty")]
    pub additional: AdditionalPermissionProfile,
}

impl PermissionProfileSnapshot {
    pub fn new(active: ActivePermissionProfile, effective: PermissionProfile) -> Self {
        Self {
            active,
            effective,
            additional: AdditionalPermissionProfile::default(),
        }
    }

    pub fn read_only() -> Self {
        Self::new(
            ActivePermissionProfile::read_only(),
            PermissionProfile::read_only(),
        )
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct CommandRequest {
    pub session_id: SessionId,
    pub cwd: AbsolutePathBuf,
    pub argv: Vec<String>,
    pub execution_mode: ExecutionMode,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
}

impl CommandRequest {
    pub fn new(
        session_id: impl Into<String>,
        cwd: AbsolutePathBuf,
        argv: Vec<String>,
        execution_mode: ExecutionMode,
    ) -> Self {
        Self {
            session_id: SessionId(session_id.into()),
            cwd,
            argv,
            execution_mode,
            env: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionMode {
    NonInteractive,
    Interactive,
}

#[derive(Debug, Clone, Copy, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkOrderStatus {
    Created,
    AwaitingApproval,
    Approved,
    Running,
    Completed,
    Denied,
    Cancelled,
    Failed,
}

impl WorkOrderStatus {
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Denied | Self::Cancelled | Self::Failed
        )
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct WorkOrder {
    pub id: WorkOrderId,
    pub request: CommandRequest,
    pub permission_snapshot: PermissionProfileSnapshot,
    #[serde(default)]
    pub sandbox_permissions: SandboxPermissions,
    pub status: WorkOrderStatus,
    pub created_at_ms: u128,
    pub updated_at_ms: u128,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ApprovalRecord {
    pub work_order_id: WorkOrderId,
    pub decision: ApprovalDecision,
    pub reason: Option<String>,
    pub created_at_ms: u128,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProcessAuditRecord {
    pub work_order_id: WorkOrderId,
    pub process_id: ProcessId,
    pub last_state: Option<String>,
    pub exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub stdout: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub stderr: String,
    pub output_delta_count: u64,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct WorkOrderAuditTrail {
    pub work_order: WorkOrder,
    pub events: Vec<RuntimeEvent>,
    pub approvals: Vec<ApprovalRecord>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct WorkOrderStoreSnapshot {
    pub work_orders: Vec<WorkOrderAuditTrail>,
}

#[derive(Debug, Error)]
pub enum WorkOrderError {
    #[error("work order not found: {0}")]
    NotFound(String),
    #[error("work order is already terminal: {0:?}")]
    Terminal(WorkOrderStatus),
    #[error("invalid work-order transition from {from:?} to {to:?}")]
    InvalidTransition {
        from: WorkOrderStatus,
        to: WorkOrderStatus,
    },
    #[error("work-order store mutex was poisoned")]
    StorePoisoned,
    #[error("command request argv cannot be empty")]
    EmptyCommand,
    #[error("invalid work-order store snapshot: {0}")]
    InvalidSnapshot(String),
}

#[derive(Debug, Default)]
struct StoreState {
    next_work_order: u64,
    next_event: u64,
    work_orders: BTreeMap<String, WorkOrder>,
    events: BTreeMap<String, Vec<RuntimeEvent>>,
    approvals: BTreeMap<String, Vec<ApprovalRecord>>,
}

#[derive(Debug, Clone, Default)]
pub struct InMemoryWorkOrderStore {
    state: Arc<Mutex<StoreState>>,
}

impl InMemoryWorkOrderStore {
    pub fn from_snapshot(snapshot: WorkOrderStoreSnapshot) -> Result<Self, WorkOrderError> {
        let store = Self::default();
        store.replace_with_snapshot(snapshot)?;
        Ok(store)
    }

    pub fn create(
        &self,
        request: CommandRequest,
        permission_snapshot: PermissionProfileSnapshot,
    ) -> Result<WorkOrder, WorkOrderError> {
        self.create_with_sandbox_permissions(
            request,
            permission_snapshot,
            SandboxPermissions::UseDefault,
        )
    }

    pub fn create_with_sandbox_permissions(
        &self,
        request: CommandRequest,
        permission_snapshot: PermissionProfileSnapshot,
        sandbox_permissions: SandboxPermissions,
    ) -> Result<WorkOrder, WorkOrderError> {
        if request.argv.is_empty() {
            return Err(WorkOrderError::EmptyCommand);
        }

        let mut state = self
            .state
            .lock()
            .map_err(|_| WorkOrderError::StorePoisoned)?;
        state.next_work_order += 1;
        let id = WorkOrderId(format!("wo-{}", state.next_work_order));
        let now = unix_timestamp_ms();
        let work_order = WorkOrder {
            id: id.clone(),
            request,
            permission_snapshot,
            sandbox_permissions,
            status: WorkOrderStatus::Created,
            created_at_ms: now,
            updated_at_ms: now,
        };
        state.work_orders.insert(id.0.clone(), work_order.clone());
        Self::push_event_locked(
            &mut state,
            &id,
            RuntimeEventPayload::Begin {
                status: WorkOrderStatus::Created.as_str().to_string(),
            },
        );
        Ok(work_order)
    }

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

    pub fn events(&self, id: &WorkOrderId) -> Result<Vec<RuntimeEvent>, WorkOrderError> {
        let state = self
            .state
            .lock()
            .map_err(|_| WorkOrderError::StorePoisoned)?;
        if !state.work_orders.contains_key(&id.0) {
            return Err(WorkOrderError::NotFound(id.0.clone()));
        }
        Ok(state.events.get(&id.0).cloned().unwrap_or_default())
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
        id: &WorkOrderId,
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

    pub fn request_approval(
        &self,
        id: &WorkOrderId,
        reason: impl Into<String>,
    ) -> Result<WorkOrder, WorkOrderError> {
        self.transition(
            id,
            WorkOrderStatus::AwaitingApproval,
            RuntimeEventPayload::ApprovalRequested {
                reason: reason.into(),
            },
        )
    }

    pub fn resolve_approval(
        &self,
        id: &WorkOrderId,
        decision: ApprovalDecision,
        reason: Option<String>,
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
        if current != WorkOrderStatus::AwaitingApproval {
            return Err(WorkOrderError::InvalidTransition {
                from: current,
                to: WorkOrderStatus::Approved,
            });
        }

        let target = match decision {
            ApprovalDecision::Approved => WorkOrderStatus::Approved,
            ApprovalDecision::Denied => WorkOrderStatus::Denied,
        };
        let now = unix_timestamp_ms();
        let record = ApprovalRecord {
            work_order_id: id.clone(),
            decision,
            reason: reason.clone(),
            created_at_ms: now,
        };
        state
            .approvals
            .entry(id.0.clone())
            .or_default()
            .push(record);
        let work_order = Self::set_status_locked(&mut state, id, target)?;
        Self::push_event_locked(
            &mut state,
            id,
            RuntimeEventPayload::ApprovalResolved { decision, reason },
        );
        if target == WorkOrderStatus::Denied {
            Self::push_event_locked(
                &mut state,
                id,
                RuntimeEventPayload::Denied {
                    reason: "approval denied".to_string(),
                },
            );
            Self::push_event_locked(
                &mut state,
                id,
                RuntimeEventPayload::End {
                    status: target.as_str().to_string(),
                    message: Some("approval denied".to_string()),
                },
            );
        }
        Ok(work_order)
    }

    pub fn start(&self, id: &WorkOrderId) -> Result<WorkOrder, WorkOrderError> {
        self.transition(
            id,
            WorkOrderStatus::Running,
            RuntimeEventPayload::StatusChanged {
                status: WorkOrderStatus::Running.as_str().to_string(),
            },
        )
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
            RuntimeEventPayload::ProcessState {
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
            RuntimeEventPayload::OutputDelta {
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
            RuntimeEventPayload::ProcessState {
                process_id,
                state: format!("exited:{exit_code}"),
            },
        );
        Self::push_event_locked(
            &mut state,
            id,
            RuntimeEventPayload::End {
                status: target.as_str().to_string(),
                message: Some(format!("process exited with code {exit_code}")),
            },
        );
        Ok(work_order)
    }

    pub fn complete(
        &self,
        id: &WorkOrderId,
        message: Option<String>,
    ) -> Result<WorkOrder, WorkOrderError> {
        self.transition(
            id,
            WorkOrderStatus::Completed,
            RuntimeEventPayload::End {
                status: WorkOrderStatus::Completed.as_str().to_string(),
                message,
            },
        )
    }

    pub fn fail(
        &self,
        id: &WorkOrderId,
        message: Option<String>,
    ) -> Result<WorkOrder, WorkOrderError> {
        self.transition(
            id,
            WorkOrderStatus::Failed,
            RuntimeEventPayload::End {
                status: WorkOrderStatus::Failed.as_str().to_string(),
                message,
            },
        )
    }

    pub fn deny(&self, id: &WorkOrderId, reason: String) -> Result<WorkOrder, WorkOrderError> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| WorkOrderError::StorePoisoned)?;
        let work_order = Self::set_status_locked(&mut state, id, WorkOrderStatus::Denied)?;
        Self::push_event_locked(
            &mut state,
            id,
            RuntimeEventPayload::Denied {
                reason: reason.clone(),
            },
        );
        Self::push_event_locked(
            &mut state,
            id,
            RuntimeEventPayload::End {
                status: WorkOrderStatus::Denied.as_str().to_string(),
                message: Some(reason),
            },
        );
        Ok(work_order)
    }

    pub fn cancel(
        &self,
        id: &WorkOrderId,
        reason: Option<String>,
    ) -> Result<WorkOrder, WorkOrderError> {
        self.transition(
            id,
            WorkOrderStatus::Cancelled,
            RuntimeEventPayload::Cancelled { reason },
        )
    }

    fn transition(
        &self,
        id: &WorkOrderId,
        to: WorkOrderStatus,
        payload: RuntimeEventPayload,
    ) -> Result<WorkOrder, WorkOrderError> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| WorkOrderError::StorePoisoned)?;
        let work_order = Self::set_status_locked(&mut state, id, to)?;
        Self::push_event_locked(&mut state, id, payload);
        Ok(work_order)
    }

    fn set_status_locked(
        state: &mut StoreState,
        id: &WorkOrderId,
        to: WorkOrderStatus,
    ) -> Result<WorkOrder, WorkOrderError> {
        let work_order = state
            .work_orders
            .get_mut(&id.0)
            .ok_or_else(|| WorkOrderError::NotFound(id.0.clone()))?;
        let from = work_order.status;
        validate_transition(from, to)?;
        work_order.status = to;
        work_order.updated_at_ms = unix_timestamp_ms();
        Ok(work_order.clone())
    }

    fn push_event_locked(state: &mut StoreState, id: &WorkOrderId, payload: RuntimeEventPayload) {
        state.next_event += 1;
        let sequence = state.next_event;
        let event = RuntimeEvent {
            id: EventId(format!("evt-{sequence}")),
            sequence,
            timestamp_ms: unix_timestamp_ms(),
            work_order_id: Some(id.clone()),
            payload,
        };
        state.events.entry(id.0.clone()).or_default().push(event);
    }
}

fn parse_prefixed_u64(value: &str, prefix: &str) -> Option<u64> {
    value.strip_prefix(prefix)?.parse().ok()
}

fn process_records_from_events(
    id: &WorkOrderId,
    events: &[RuntimeEvent],
) -> Vec<ProcessAuditRecord> {
    let mut records = BTreeMap::<String, ProcessAuditRecord>::new();
    for event in events {
        match &event.payload {
            RuntimeEventPayload::ProcessState { process_id, state } => {
                let record =
                    records
                        .entry(process_id.0.clone())
                        .or_insert_with(|| ProcessAuditRecord {
                            work_order_id: id.clone(),
                            process_id: process_id.clone(),
                            last_state: None,
                            exit_code: None,
                            stdout: String::new(),
                            stderr: String::new(),
                            output_delta_count: 0,
                        });
                record.last_state = Some(state.clone());
                record.exit_code = state
                    .strip_prefix("exited:")
                    .and_then(|exit_code| exit_code.parse().ok())
                    .or(record.exit_code);
            }
            RuntimeEventPayload::OutputDelta {
                process_id,
                stream,
                text,
            } => {
                let record =
                    records
                        .entry(process_id.0.clone())
                        .or_insert_with(|| ProcessAuditRecord {
                            work_order_id: id.clone(),
                            process_id: process_id.clone(),
                            last_state: None,
                            exit_code: None,
                            stdout: String::new(),
                            stderr: String::new(),
                            output_delta_count: 0,
                        });
                match stream {
                    OutputStream::Stdout => record.stdout.push_str(text),
                    OutputStream::Stderr => record.stderr.push_str(text),
                }
                record.output_delta_count += 1;
            }
            _ => {}
        }
    }
    records.into_values().collect()
}

fn validate_transition(from: WorkOrderStatus, to: WorkOrderStatus) -> Result<(), WorkOrderError> {
    if from.is_terminal() {
        return Err(WorkOrderError::Terminal(from));
    }

    let allowed = matches!(
        (from, to),
        (WorkOrderStatus::Created, WorkOrderStatus::AwaitingApproval)
            | (WorkOrderStatus::Created, WorkOrderStatus::Running)
            | (WorkOrderStatus::Created, WorkOrderStatus::Denied)
            | (WorkOrderStatus::Created, WorkOrderStatus::Cancelled)
            | (WorkOrderStatus::Created, WorkOrderStatus::Failed)
            | (WorkOrderStatus::AwaitingApproval, WorkOrderStatus::Approved)
            | (WorkOrderStatus::AwaitingApproval, WorkOrderStatus::Denied)
            | (
                WorkOrderStatus::AwaitingApproval,
                WorkOrderStatus::Cancelled
            )
            | (WorkOrderStatus::Approved, WorkOrderStatus::Running)
            | (WorkOrderStatus::Approved, WorkOrderStatus::Denied)
            | (WorkOrderStatus::Approved, WorkOrderStatus::Cancelled)
            | (WorkOrderStatus::Approved, WorkOrderStatus::Failed)
            | (WorkOrderStatus::Running, WorkOrderStatus::Completed)
            | (WorkOrderStatus::Running, WorkOrderStatus::Denied)
            | (WorkOrderStatus::Running, WorkOrderStatus::Cancelled)
            | (WorkOrderStatus::Running, WorkOrderStatus::Failed)
    );

    if allowed {
        Ok(())
    } else {
        Err(WorkOrderError::InvalidTransition { from, to })
    }
}

impl WorkOrderStatus {
    fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::AwaitingApproval => "awaiting_approval",
            Self::Approved => "approved",
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Denied => "denied",
            Self::Cancelled => "cancelled",
            Self::Failed => "failed",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aer_events::RuntimeEventPayload;
    use codex_utils_absolute_path::AbsolutePathBuf;

    fn request() -> Result<CommandRequest, Box<dyn std::error::Error>> {
        Ok(CommandRequest::new(
            "session-1",
            AbsolutePathBuf::try_from(std::env::current_dir()?)?,
            vec!["echo".to_string(), "hello".to_string()],
            ExecutionMode::NonInteractive,
        ))
    }

    #[test]
    fn create_stores_immutable_request_snapshot_and_begin_event()
    -> Result<(), Box<dyn std::error::Error>> {
        let store = InMemoryWorkOrderStore::default();
        let work_order = store.create(request()?, PermissionProfileSnapshot::read_only())?;

        assert_eq!(work_order.status, WorkOrderStatus::Created);
        assert_eq!(work_order.request.argv, ["echo", "hello"]);

        let events = store.events(&work_order.id)?;
        assert_eq!(events.len(), 1);
        assert!(matches!(
            events[0].payload,
            RuntimeEventPayload::Begin { .. }
        ));
        Ok(())
    }

    #[test]
    fn approval_flow_records_decision_and_events() -> Result<(), Box<dyn std::error::Error>> {
        let store = InMemoryWorkOrderStore::default();
        let work_order = store.create(request()?, PermissionProfileSnapshot::read_only())?;

        let awaiting = store.request_approval(&work_order.id, "needs write access")?;
        assert_eq!(awaiting.status, WorkOrderStatus::AwaitingApproval);

        let approved = store.resolve_approval(&work_order.id, ApprovalDecision::Approved, None)?;
        assert_eq!(approved.status, WorkOrderStatus::Approved);

        let approvals = store.approval_records(&work_order.id)?;
        assert_eq!(approvals.len(), 1);
        assert_eq!(approvals[0].decision, ApprovalDecision::Approved);

        let events = store.events(&work_order.id)?;
        assert_eq!(events.len(), 3);
        assert!(matches!(
            events[1].payload,
            RuntimeEventPayload::ApprovalRequested { .. }
        ));
        assert!(matches!(
            events[2].payload,
            RuntimeEventPayload::ApprovalResolved { .. }
        ));
        Ok(())
    }

    #[test]
    fn process_events_can_be_recorded() -> Result<(), Box<dyn std::error::Error>> {
        let store = InMemoryWorkOrderStore::default();
        let work_order = store.create(request()?, PermissionProfileSnapshot::read_only())?;
        store.start(&work_order.id)?;
        let process_id = aer_events::ProcessId("proc-test".to_string());

        store.record_output_delta(
            &work_order.id,
            process_id.clone(),
            aer_events::OutputStream::Stdout,
            "hello",
        )?;
        let completed = store.finish_running_process(&work_order.id, process_id, 0)?;

        assert_eq!(completed.status, WorkOrderStatus::Completed);
        let events = store.events(&work_order.id)?;
        assert!(
            events
                .iter()
                .any(|event| matches!(event.payload, RuntimeEventPayload::OutputDelta { .. }))
        );
        assert!(
            events
                .iter()
                .any(|event| matches!(event.payload, RuntimeEventPayload::End { .. }))
        );
        Ok(())
    }

    #[test]
    fn process_records_are_derived_from_events() -> Result<(), Box<dyn std::error::Error>> {
        let store = InMemoryWorkOrderStore::default();
        let work_order = store.create(request()?, PermissionProfileSnapshot::read_only())?;
        store.start(&work_order.id)?;
        let process_id = aer_events::ProcessId("proc-test".to_string());

        store.record_output_delta(
            &work_order.id,
            process_id.clone(),
            aer_events::OutputStream::Stdout,
            "hello",
        )?;
        store.record_output_delta(
            &work_order.id,
            process_id.clone(),
            aer_events::OutputStream::Stderr,
            "warn",
        )?;
        store.finish_running_process(&work_order.id, process_id.clone(), 7)?;

        let records = store.process_records(&work_order.id)?;

        assert_eq!(records.len(), 1);
        assert_eq!(records[0].process_id, process_id);
        assert_eq!(records[0].last_state.as_deref(), Some("exited:7"));
        assert_eq!(records[0].exit_code, Some(7));
        assert_eq!(records[0].stdout, "hello");
        assert_eq!(records[0].stderr, "warn");
        assert_eq!(records[0].output_delta_count, 2);
        Ok(())
    }

    #[test]
    fn snapshot_round_trips_work_orders_events_and_approvals()
    -> Result<(), Box<dyn std::error::Error>> {
        let store = InMemoryWorkOrderStore::default();
        let work_order = store.create(request()?, PermissionProfileSnapshot::read_only())?;
        store.request_approval(&work_order.id, "needs approval")?;
        store.resolve_approval(
            &work_order.id,
            ApprovalDecision::Approved,
            Some("approved".to_string()),
        )?;

        let restored = InMemoryWorkOrderStore::from_snapshot(store.snapshot()?)?;

        assert_eq!(
            restored.get(&work_order.id)?.status,
            WorkOrderStatus::Approved
        );
        assert_eq!(restored.events(&work_order.id)?.len(), 3);
        assert_eq!(restored.approval_records(&work_order.id)?.len(), 1);

        let next = restored.create(request()?, PermissionProfileSnapshot::read_only())?;
        assert_eq!(next.id, WorkOrderId("wo-2".to_string()));
        Ok(())
    }

    #[test]
    fn restore_rejects_mismatched_event_owner() -> Result<(), Box<dyn std::error::Error>> {
        let store = InMemoryWorkOrderStore::default();
        let work_order = store.create(request()?, PermissionProfileSnapshot::read_only())?;
        let mut snapshot = store.snapshot()?;
        snapshot.work_orders[0].events[0].work_order_id = Some(WorkOrderId("wo-other".to_string()));

        let error = InMemoryWorkOrderStore::from_snapshot(snapshot).unwrap_err();

        assert!(error.to_string().contains(&format!(
            "event work_order_id mismatch for {}",
            work_order.id.0
        )));
        Ok(())
    }

    #[test]
    fn restored_snapshot_preserves_process_records() -> Result<(), Box<dyn std::error::Error>> {
        let store = InMemoryWorkOrderStore::default();
        let work_order = store.create(request()?, PermissionProfileSnapshot::read_only())?;
        let process_id = aer_events::ProcessId("proc-test".to_string());
        store.start(&work_order.id)?;
        store.record_output_delta(
            &work_order.id,
            process_id.clone(),
            aer_events::OutputStream::Stdout,
            "persisted",
        )?;
        store.finish_running_process(&work_order.id, process_id, 0)?;

        let restored = InMemoryWorkOrderStore::from_snapshot(store.snapshot()?)?;
        let records = restored.process_records(&work_order.id)?;

        assert_eq!(records.len(), 1);
        assert_eq!(records[0].stdout, "persisted");
        assert_eq!(records[0].exit_code, Some(0));
        assert_eq!(restored.list_process_records()?.len(), 1);
        Ok(())
    }

    #[test]
    fn denied_approval_is_terminal() -> Result<(), Box<dyn std::error::Error>> {
        let store = InMemoryWorkOrderStore::default();
        let work_order = store.create(request()?, PermissionProfileSnapshot::read_only())?;
        store.request_approval(&work_order.id, "dangerous command")?;

        let denied = store.resolve_approval(
            &work_order.id,
            ApprovalDecision::Denied,
            Some("not allowed".to_string()),
        )?;
        assert_eq!(denied.status, WorkOrderStatus::Denied);

        let err = store.start(&work_order.id).err();
        assert!(matches!(err, Some(WorkOrderError::Terminal(_))));
        Ok(())
    }

    #[test]
    fn invalid_transition_is_rejected() -> Result<(), Box<dyn std::error::Error>> {
        let store = InMemoryWorkOrderStore::default();
        let work_order = store.create(request()?, PermissionProfileSnapshot::read_only())?;

        let err = store.complete(&work_order.id, None).err();
        assert!(matches!(
            err,
            Some(WorkOrderError::InvalidTransition {
                from: WorkOrderStatus::Created,
                to: WorkOrderStatus::Completed,
            })
        ));
        Ok(())
    }

    #[test]
    fn policy_denial_is_terminal_and_records_end_event() -> Result<(), Box<dyn std::error::Error>> {
        let store = InMemoryWorkOrderStore::default();
        let work_order = store.create(request()?, PermissionProfileSnapshot::read_only())?;

        let denied = store.deny(&work_order.id, "blocked by policy".to_string())?;
        assert_eq!(denied.status, WorkOrderStatus::Denied);

        let events = store.events(&work_order.id)?;
        assert!(matches!(
            events.last().map(|event| &event.payload),
            Some(RuntimeEventPayload::End { .. })
        ));
        Ok(())
    }

    #[test]
    fn empty_command_is_rejected() -> Result<(), Box<dyn std::error::Error>> {
        let store = InMemoryWorkOrderStore::default();
        let mut request = request()?;
        request.argv.clear();

        let err = store
            .create(request, PermissionProfileSnapshot::read_only())
            .err();
        assert!(matches!(err, Some(WorkOrderError::EmptyCommand)));
        Ok(())
    }
}
