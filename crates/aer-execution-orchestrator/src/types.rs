use aer_exec_policy::ApprovalMode;
use aer_exec_policy::PolicyAssessment;
use aer_work_order::CommandRequest;
use aer_work_order::PermissionProfileSnapshot;
use aer_work_order::WorkOrder;
use codex_protocol::models::SandboxPermissions;
use serde::Deserialize;
use serde::Serialize;

#[derive(Debug, Clone)]
pub struct ExecutionRequest {
    pub command: CommandRequest,
    pub permission_snapshot: PermissionProfileSnapshot,
    pub approval_mode: ApprovalMode,
    pub sandbox_permissions: SandboxPermissions,
}

impl ExecutionRequest {
    pub fn new(command: CommandRequest, permission_snapshot: PermissionProfileSnapshot) -> Self {
        Self {
            command,
            permission_snapshot,
            approval_mode: ApprovalMode::OnRequest,
            sandbox_permissions: SandboxPermissions::UseDefault,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExecutionSubmission {
    pub work_order: WorkOrder,
    pub assessment: PolicyAssessment,
    pub runtime: Option<RuntimeExecution>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct RuntimeExecution {
    pub exit_code: i32,
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub stdout: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub stderr: String,
    pub output_truncated: bool,
}
