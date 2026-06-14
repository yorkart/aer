use std::collections::BTreeMap;

use serde::Deserialize;
use serde::Serialize;

use aer_events::ApprovalDecision;
use aer_events::ProcessId;
use aer_events::RuntimeEvent;
pub use aer_events::WorkOrderId;
use codex_protocol::models::ActivePermissionProfile;
use codex_protocol::models::AdditionalPermissionProfile;
use codex_protocol::models::PermissionProfile;
use codex_protocol::models::SandboxPermissions;
use codex_utils_absolute_path::AbsolutePathBuf;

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

    pub(crate) fn as_str(self) -> &'static str {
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
