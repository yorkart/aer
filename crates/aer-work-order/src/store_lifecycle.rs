use aer_events::ApprovalDecision;
use aer_events::EventId;
use aer_events::RuntimeEvent;
use aer_events::RuntimeEventPayload;
use aer_events::unix_timestamp_ms;
use codex_protocol::models::SandboxPermissions;

use crate::ApprovalRecord;
use crate::CommandRequest;
use crate::InMemoryWorkOrderStore;
use crate::PermissionProfileSnapshot;
use crate::WorkOrder;
use crate::WorkOrderError;
use crate::WorkOrderId;
use crate::WorkOrderStatus;
use crate::audit::validate_transition;
use crate::state::StoreState;

impl InMemoryWorkOrderStore {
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

    pub(crate) fn set_status_locked(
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

    pub(crate) fn push_event_locked(
        state: &mut StoreState,
        id: &WorkOrderId,
        payload: RuntimeEventPayload,
    ) {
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
