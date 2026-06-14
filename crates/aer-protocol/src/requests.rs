use aer_exec_policy::ApprovalMode;
use aer_execution_orchestrator::ExecutionRequest;
use aer_process_runtime::ManagedProcessMode;
use aer_process_runtime::SpawnBackgroundOptions;
use aer_process_runtime::TerminalSize;
use aer_work_order::CommandRequest;
use aer_work_order::PermissionProfileSnapshot;
use aer_work_order::WorkOrderStoreSnapshot;
use agent_execution_runtime::BackgroundSpawnRequest;
use codex_protocol::models::SandboxPermissions;
use serde::Deserialize;
use serde::Serialize;

use crate::ApprovalDecision;
use crate::ProcessId;
use crate::WorkOrderId;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecCommandRequest {
    pub command: CommandRequest,
    pub permission_snapshot: PermissionProfileSnapshot,
    pub approval_mode: ApprovalMode,
    pub sandbox_permissions: SandboxPermissions,
}

impl ExecCommandRequest {
    pub fn new(command: CommandRequest, permission_snapshot: PermissionProfileSnapshot) -> Self {
        Self {
            command,
            permission_snapshot,
            approval_mode: ApprovalMode::OnRequest,
            sandbox_permissions: SandboxPermissions::UseDefault,
        }
    }
}

impl From<ExecCommandRequest> for ExecutionRequest {
    fn from(value: ExecCommandRequest) -> Self {
        Self {
            command: value.command,
            permission_snapshot: value.permission_snapshot,
            approval_mode: value.approval_mode,
            sandbox_permissions: value.sandbox_permissions,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpawnProcessRequest {
    pub command: CommandRequest,
    pub permission_snapshot: PermissionProfileSnapshot,
    pub approval_mode: ApprovalMode,
    pub sandbox_permissions: SandboxPermissions,
    pub options: ProcessSpawnOptions,
}

impl SpawnProcessRequest {
    pub fn new(command: CommandRequest, permission_snapshot: PermissionProfileSnapshot) -> Self {
        Self {
            command,
            permission_snapshot,
            approval_mode: ApprovalMode::OnRequest,
            sandbox_permissions: SandboxPermissions::UseDefault,
            options: ProcessSpawnOptions::default(),
        }
    }
}

impl From<SpawnProcessRequest> for BackgroundSpawnRequest {
    fn from(value: SpawnProcessRequest) -> Self {
        Self {
            command: value.command,
            permission_snapshot: value.permission_snapshot,
            approval_mode: value.approval_mode,
            sandbox_permissions: value.sandbox_permissions,
            options: value.options.into(),
        }
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProcessSpawnOptions {
    pub mode: ManagedProcessMode,
    pub terminal_size: ProtocolTerminalSize,
}

impl Default for ProcessSpawnOptions {
    fn default() -> Self {
        Self {
            mode: ManagedProcessMode::Pipe,
            terminal_size: ProtocolTerminalSize::default(),
        }
    }
}

impl From<ProcessSpawnOptions> for SpawnBackgroundOptions {
    fn from(value: ProcessSpawnOptions) -> Self {
        Self {
            mode: value.mode,
            terminal_size: value.terminal_size.into(),
        }
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProtocolTerminalSize {
    pub rows: u16,
    pub cols: u16,
}

impl Default for ProtocolTerminalSize {
    fn default() -> Self {
        Self { rows: 24, cols: 80 }
    }
}

impl From<ProtocolTerminalSize> for TerminalSize {
    fn from(value: ProtocolTerminalSize) -> Self {
        Self {
            rows: value.rows,
            cols: value.cols,
        }
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProcessIdRequest {
    pub process_id: ProcessId,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct WorkOrderIdRequest {
    pub work_order_id: WorkOrderId,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ResolveApprovalRequest {
    pub work_order_id: WorkOrderId,
    pub decision: ApprovalDecision,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct RunApprovedProcessRequest {
    pub work_order_id: WorkOrderId,
    pub options: ProcessSpawnOptions,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct WriteStdinRequest {
    pub process_id: ProcessId,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ResizeProcessRequest {
    pub process_id: ProcessId,
    pub size: ProtocolTerminalSize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkOrderStoreSnapshotRequest {
    pub snapshot: WorkOrderStoreSnapshot,
}
