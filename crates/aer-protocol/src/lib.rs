pub use aer_events::KernelEvent;
pub use aer_events::ProcessId;
pub use aer_events::WorkOrderId;
pub use aer_exec_policy::ApprovalMode;
pub use aer_exec_policy::PolicyAssessment;
use aer_execution_orchestrator::ExecutionRequest;
use aer_execution_orchestrator::ExecutionSubmission;
pub use aer_execution_orchestrator::RuntimeExecution;
pub use aer_process_runtime::ManagedProcessMode;
pub use aer_process_runtime::ManagedProcessOutput;
pub use aer_process_runtime::ManagedProcessSnapshot;
use aer_process_runtime::SpawnBackgroundOptions;
use aer_process_runtime::TerminalSize;
pub use aer_work_order::CommandRequest;
pub use aer_work_order::PermissionProfileSnapshot;
pub use aer_work_order::WorkOrder;
use agent_execution_kernel::BackgroundSpawnRequest;
use agent_execution_kernel::BackgroundSpawnSubmission;
pub use agent_execution_kernel::BackgroundTerminalInfo;
use codex_protocol::models::SandboxPermissions;
use serde::Deserialize;
use serde::Serialize;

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
pub struct ExecCommandResponse {
    pub work_order: WorkOrder,
    pub assessment: PolicyAssessment,
    pub runtime: Option<RuntimeExecution>,
}

impl From<ExecutionSubmission> for ExecCommandResponse {
    fn from(value: ExecutionSubmission) -> Self {
        Self {
            work_order: value.work_order,
            assessment: value.assessment,
            runtime: value.runtime,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpawnProcessResponse {
    pub work_order: WorkOrder,
    pub assessment: PolicyAssessment,
    pub process: Option<ManagedProcessSnapshot>,
}

impl From<BackgroundSpawnSubmission> for SpawnProcessResponse {
    fn from(value: BackgroundSpawnSubmission) -> Self {
        Self {
            work_order: value.work_order,
            assessment: value.assessment,
            process: value.process,
        }
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProcessIdRequest {
    pub process_id: ProcessId,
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
pub struct ProcessOutputResponse {
    pub output: ManagedProcessOutput,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListBackgroundTerminalsResponse {
    pub terminals: Vec<BackgroundTerminalInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkOrderEventsResponse {
    pub events: Vec<KernelEvent>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use aer_work_order::ExecutionMode;
    use codex_utils_absolute_path::AbsolutePathBuf;

    fn command() -> CommandRequest {
        CommandRequest::new(
            "session-1",
            AbsolutePathBuf::try_from(std::env::current_dir().expect("current dir is available"))
                .expect("current dir is absolute"),
            vec!["/bin/echo".to_string(), "hello".to_string()],
            ExecutionMode::NonInteractive,
        )
    }

    #[test]
    fn exec_request_converts_to_kernel_request() {
        let request = ExecCommandRequest::new(command(), PermissionProfileSnapshot::read_only());
        let kernel_request = ExecutionRequest::from(request);
        assert_eq!(kernel_request.command.argv, ["/bin/echo", "hello"]);
        assert_eq!(kernel_request.approval_mode, ApprovalMode::OnRequest);
    }

    #[test]
    fn spawn_request_converts_to_kernel_request() {
        let request = SpawnProcessRequest::new(command(), PermissionProfileSnapshot::read_only());
        let kernel_request = BackgroundSpawnRequest::from(request);
        assert_eq!(kernel_request.command.argv, ["/bin/echo", "hello"]);
        assert_eq!(kernel_request.approval_mode, ApprovalMode::OnRequest);
    }
}
