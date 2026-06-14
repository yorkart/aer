use aer_events::ApprovalDecision;
use aer_events::EventId;
use aer_events::RuntimeEvent;
use aer_events::RuntimeEventPayload;
use aer_events::unix_timestamp_ms;
use codex_protocol::models::SandboxPermissions;

use crate::ApprovalRecord;
use crate::CommandRequest;
use crate::Execution;
use crate::ExecutionError;
use crate::ExecutionId;
use crate::ExecutionStatus;
use crate::InMemoryExecutionStore;
use crate::PermissionProfileSnapshot;
use crate::audit::validate_transition;
use crate::state::StoreState;

impl InMemoryExecutionStore {
    pub fn create(
        &self,
        request: CommandRequest,
        permission_snapshot: PermissionProfileSnapshot,
    ) -> Result<Execution, ExecutionError> {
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
    ) -> Result<Execution, ExecutionError> {
        if request.argv.is_empty() {
            return Err(ExecutionError::EmptyCommand);
        }

        let mut state = self
            .state
            .lock()
            .map_err(|_| ExecutionError::StorePoisoned)?;
        state.next_execution += 1;
        let id = ExecutionId(format!("exec-{}", state.next_execution));
        let now = unix_timestamp_ms();
        let execution = Execution {
            id: id.clone(),
            request,
            permission_snapshot,
            sandbox_permissions,
            status: ExecutionStatus::Created,
            created_at_ms: now,
            updated_at_ms: now,
        };
        state.executions.insert(id.0.clone(), execution.clone());
        Self::push_event_locked(
            &mut state,
            &id,
            RuntimeEventPayload::Begin {
                status: ExecutionStatus::Created.as_str().to_string(),
            },
        );
        Ok(execution)
    }

    pub fn request_approval(
        &self,
        id: &ExecutionId,
        reason: impl Into<String>,
    ) -> Result<Execution, ExecutionError> {
        self.transition(
            id,
            ExecutionStatus::AwaitingApproval,
            RuntimeEventPayload::ApprovalRequested {
                reason: reason.into(),
            },
        )
    }

    pub fn resolve_approval(
        &self,
        id: &ExecutionId,
        decision: ApprovalDecision,
        reason: Option<String>,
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
        if current != ExecutionStatus::AwaitingApproval {
            return Err(ExecutionError::InvalidTransition {
                from: current,
                to: ExecutionStatus::Approved,
            });
        }

        let target = match decision {
            ApprovalDecision::Approved => ExecutionStatus::Approved,
            ApprovalDecision::Denied => ExecutionStatus::Denied,
        };
        let now = unix_timestamp_ms();
        let record = ApprovalRecord {
            execution_id: id.clone(),
            decision,
            reason: reason.clone(),
            created_at_ms: now,
        };
        state
            .approvals
            .entry(id.0.clone())
            .or_default()
            .push(record);
        let execution = Self::set_status_locked(&mut state, id, target)?;
        Self::push_event_locked(
            &mut state,
            id,
            RuntimeEventPayload::ApprovalResolved { decision, reason },
        );
        if target == ExecutionStatus::Denied {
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
        Ok(execution)
    }

    pub fn start(&self, id: &ExecutionId) -> Result<Execution, ExecutionError> {
        self.transition(
            id,
            ExecutionStatus::Running,
            RuntimeEventPayload::StatusChanged {
                status: ExecutionStatus::Running.as_str().to_string(),
            },
        )
    }

    pub fn complete(
        &self,
        id: &ExecutionId,
        message: Option<String>,
    ) -> Result<Execution, ExecutionError> {
        self.transition(
            id,
            ExecutionStatus::Completed,
            RuntimeEventPayload::End {
                status: ExecutionStatus::Completed.as_str().to_string(),
                message,
            },
        )
    }

    pub fn fail(
        &self,
        id: &ExecutionId,
        message: Option<String>,
    ) -> Result<Execution, ExecutionError> {
        self.transition(
            id,
            ExecutionStatus::Failed,
            RuntimeEventPayload::End {
                status: ExecutionStatus::Failed.as_str().to_string(),
                message,
            },
        )
    }

    pub fn deny(&self, id: &ExecutionId, reason: String) -> Result<Execution, ExecutionError> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| ExecutionError::StorePoisoned)?;
        let execution = Self::set_status_locked(&mut state, id, ExecutionStatus::Denied)?;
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
                status: ExecutionStatus::Denied.as_str().to_string(),
                message: Some(reason),
            },
        );
        Ok(execution)
    }

    pub fn cancel(
        &self,
        id: &ExecutionId,
        reason: Option<String>,
    ) -> Result<Execution, ExecutionError> {
        self.transition(
            id,
            ExecutionStatus::Cancelled,
            RuntimeEventPayload::Cancelled { reason },
        )
    }

    fn transition(
        &self,
        id: &ExecutionId,
        to: ExecutionStatus,
        payload: RuntimeEventPayload,
    ) -> Result<Execution, ExecutionError> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| ExecutionError::StorePoisoned)?;
        let execution = Self::set_status_locked(&mut state, id, to)?;
        Self::push_event_locked(&mut state, id, payload);
        Ok(execution)
    }

    pub(crate) fn set_status_locked(
        state: &mut StoreState,
        id: &ExecutionId,
        to: ExecutionStatus,
    ) -> Result<Execution, ExecutionError> {
        let execution = state
            .executions
            .get_mut(&id.0)
            .ok_or_else(|| ExecutionError::NotFound(id.0.clone()))?;
        let from = execution.status;
        validate_transition(from, to)?;
        execution.status = to;
        execution.updated_at_ms = unix_timestamp_ms();
        Ok(execution.clone())
    }

    pub(crate) fn push_event_locked(
        state: &mut StoreState,
        id: &ExecutionId,
        payload: RuntimeEventPayload,
    ) {
        state.next_event += 1;
        let sequence = state.next_event;
        let event = RuntimeEvent {
            id: EventId(format!("evt-{sequence}")),
            sequence,
            timestamp_ms: unix_timestamp_ms(),
            execution_id: Some(id.clone()),
            payload,
        };
        state.events.entry(id.0.clone()).or_default().push(event);
    }
}
