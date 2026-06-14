pub use aer_diff_tracker::FileDelta;
pub use aer_diff_tracker::FileDeltaKind;
pub use aer_diff_tracker::FileDeltaSet;
pub use aer_diff_tracker::SessionDiffLedger;
pub use aer_diff_tracker::SessionDiffSnapshot;
pub use aer_diff_tracker::SessionId as DiffSessionId;
pub use aer_diff_tracker::TurnDiffSnapshot;
pub use aer_diff_tracker::TurnDiffTracker;
pub use aer_diff_tracker::TurnId;
pub use aer_events::ApprovalDecision;
pub use aer_events::ProcessId;
pub use aer_events::RuntimeEvent;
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
pub use aer_work_order::ApprovalRecord;
pub use aer_work_order::CommandRequest;
pub use aer_work_order::PermissionProfileSnapshot;
pub use aer_work_order::ProcessAuditRecord;
pub use aer_work_order::WorkOrder;
pub use aer_work_order::WorkOrderStoreSnapshot;
use agent_execution_runtime::AgentExecutionRuntime;
use agent_execution_runtime::BackgroundSpawnRequest;
use agent_execution_runtime::BackgroundSpawnSubmission;
pub use agent_execution_runtime::BackgroundTerminalInfo;
use agent_execution_runtime::RuntimeError;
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
pub struct ProcessOutputResponse {
    pub output: ManagedProcessOutput,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessSnapshotResponse {
    pub process: ManagedProcessSnapshot,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListProcessesResponse {
    pub processes: Vec<ManagedProcessSnapshot>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListBackgroundTerminalsResponse {
    pub terminals: Vec<BackgroundTerminalInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeSnapshotResponse {
    pub work_orders: Vec<WorkOrder>,
    pub processes: Vec<ManagedProcessSnapshot>,
    pub background_terminals: Vec<BackgroundTerminalInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkOrderResponse {
    pub work_order: WorkOrder,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListWorkOrdersResponse {
    pub work_orders: Vec<WorkOrder>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkOrderEventsResponse {
    pub events: Vec<RuntimeEvent>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkOrderStoreSnapshotRequest {
    pub snapshot: WorkOrderStoreSnapshot,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkOrderStoreSnapshotResponse {
    pub snapshot: WorkOrderStoreSnapshot,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovalRecordsResponse {
    pub records: Vec<ApprovalRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessAuditRecordsResponse {
    pub records: Vec<ProcessAuditRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolveApprovalResponse {
    pub work_order: WorkOrder,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
pub struct AckResponse {
    pub ok: bool,
}

impl AckResponse {
    pub const OK: Self = Self { ok: true };
}

#[derive(Debug, Clone, Copy)]
pub struct RuntimeProtocolAdapter<'a> {
    runtime: &'a AgentExecutionRuntime,
}

impl<'a> RuntimeProtocolAdapter<'a> {
    pub fn new(runtime: &'a AgentExecutionRuntime) -> Self {
        Self { runtime }
    }

    pub fn exec_command(
        &self,
        request: ExecCommandRequest,
    ) -> Result<ExecCommandResponse, RuntimeError> {
        Ok(self.runtime.exec_command(request.into())?.into())
    }

    pub fn run_approved_command(
        &self,
        request: WorkOrderIdRequest,
    ) -> Result<ExecCommandResponse, RuntimeError> {
        Ok(self
            .runtime
            .run_approved_command(&request.work_order_id)?
            .into())
    }

    pub fn spawn_process(
        &self,
        request: SpawnProcessRequest,
    ) -> Result<SpawnProcessResponse, RuntimeError> {
        Ok(self.runtime.spawn_process(request.into())?.into())
    }

    pub fn run_approved_process(
        &self,
        request: RunApprovedProcessRequest,
    ) -> Result<SpawnProcessResponse, RuntimeError> {
        Ok(self
            .runtime
            .run_approved_process(&request.work_order_id, request.options.into())?
            .into())
    }

    pub fn list_processes(&self) -> Result<ListProcessesResponse, RuntimeError> {
        Ok(ListProcessesResponse {
            processes: self.runtime.list_processes()?,
        })
    }

    pub fn list_background_terminals(
        &self,
    ) -> Result<ListBackgroundTerminalsResponse, RuntimeError> {
        Ok(ListBackgroundTerminalsResponse {
            terminals: self.runtime.list_background_terminals()?,
        })
    }

    pub fn snapshot(&self) -> Result<RuntimeSnapshotResponse, RuntimeError> {
        Ok(RuntimeSnapshotResponse {
            work_orders: self.runtime.list_work_orders()?,
            processes: self.runtime.list_processes()?,
            background_terminals: self.runtime.list_background_terminals()?,
        })
    }

    pub fn list_work_orders(&self) -> Result<ListWorkOrdersResponse, RuntimeError> {
        Ok(ListWorkOrdersResponse {
            work_orders: self.runtime.list_work_orders()?,
        })
    }

    pub fn get_work_order(
        &self,
        request: WorkOrderIdRequest,
    ) -> Result<WorkOrderResponse, RuntimeError> {
        Ok(WorkOrderResponse {
            work_order: self.runtime.get_work_order(&request.work_order_id)?,
        })
    }

    pub fn get_process(
        &self,
        request: ProcessIdRequest,
    ) -> Result<ProcessSnapshotResponse, RuntimeError> {
        Ok(ProcessSnapshotResponse {
            process: self.runtime.get_process(&request.process_id)?,
        })
    }

    pub fn read_process_output(
        &self,
        request: ProcessIdRequest,
    ) -> Result<ProcessOutputResponse, RuntimeError> {
        Ok(ProcessOutputResponse {
            output: self.runtime.read_process_output(&request.process_id)?,
        })
    }

    pub fn write_stdin(&self, request: WriteStdinRequest) -> Result<AckResponse, RuntimeError> {
        self.runtime
            .write_stdin(&request.process_id, request.bytes)?;
        Ok(AckResponse::OK)
    }

    pub fn close_stdin(&self, request: ProcessIdRequest) -> Result<AckResponse, RuntimeError> {
        self.runtime.close_stdin(&request.process_id)?;
        Ok(AckResponse::OK)
    }

    pub fn resize_process(
        &self,
        request: ResizeProcessRequest,
    ) -> Result<AckResponse, RuntimeError> {
        self.runtime
            .resize(&request.process_id, request.size.into())?;
        Ok(AckResponse::OK)
    }

    pub fn interrupt_process(
        &self,
        request: ProcessIdRequest,
    ) -> Result<ProcessSnapshotResponse, RuntimeError> {
        Ok(ProcessSnapshotResponse {
            process: self.runtime.interrupt_process(&request.process_id)?,
        })
    }

    pub fn terminate_process(
        &self,
        request: ProcessIdRequest,
    ) -> Result<ProcessSnapshotResponse, RuntimeError> {
        Ok(ProcessSnapshotResponse {
            process: self.runtime.terminate_process(&request.process_id)?,
        })
    }

    pub fn work_order_events(
        &self,
        request: WorkOrderIdRequest,
    ) -> Result<WorkOrderEventsResponse, RuntimeError> {
        Ok(WorkOrderEventsResponse {
            events: self.runtime.work_order_events(&request.work_order_id)?,
        })
    }

    pub fn work_order_store_snapshot(
        &self,
    ) -> Result<WorkOrderStoreSnapshotResponse, RuntimeError> {
        Ok(WorkOrderStoreSnapshotResponse {
            snapshot: self.runtime.work_order_store_snapshot()?,
        })
    }

    pub fn replace_work_order_store_snapshot(
        &self,
        request: WorkOrderStoreSnapshotRequest,
    ) -> Result<AckResponse, RuntimeError> {
        self.runtime
            .replace_work_order_store_snapshot(request.snapshot)?;
        Ok(AckResponse::OK)
    }

    pub fn approval_records(
        &self,
        request: WorkOrderIdRequest,
    ) -> Result<ApprovalRecordsResponse, RuntimeError> {
        Ok(ApprovalRecordsResponse {
            records: self.runtime.approval_records(&request.work_order_id)?,
        })
    }

    pub fn work_order_process_records(
        &self,
        request: WorkOrderIdRequest,
    ) -> Result<ProcessAuditRecordsResponse, RuntimeError> {
        Ok(ProcessAuditRecordsResponse {
            records: self
                .runtime
                .work_order_process_records(&request.work_order_id)?,
        })
    }

    pub fn list_process_records(&self) -> Result<ProcessAuditRecordsResponse, RuntimeError> {
        Ok(ProcessAuditRecordsResponse {
            records: self.runtime.list_process_records()?,
        })
    }

    pub fn resolve_approval(
        &self,
        request: ResolveApprovalRequest,
    ) -> Result<ResolveApprovalResponse, RuntimeError> {
        Ok(ResolveApprovalResponse {
            work_order: self.runtime.resolve_approval(
                &request.work_order_id,
                request.decision,
                request.reason,
            )?,
        })
    }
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
    fn exec_request_converts_to_runtime_request() {
        let request = ExecCommandRequest::new(command(), PermissionProfileSnapshot::read_only());
        let runtime_request = ExecutionRequest::from(request);
        assert_eq!(runtime_request.command.argv, ["/bin/echo", "hello"]);
        assert_eq!(runtime_request.approval_mode, ApprovalMode::OnRequest);
    }

    #[test]
    fn spawn_request_converts_to_runtime_request() {
        let request = SpawnProcessRequest::new(command(), PermissionProfileSnapshot::read_only());
        let runtime_request = BackgroundSpawnRequest::from(request);
        assert_eq!(runtime_request.command.argv, ["/bin/echo", "hello"]);
        assert_eq!(runtime_request.approval_mode, ApprovalMode::OnRequest);
    }

    #[test]
    fn dto_requests_round_trip_through_json() -> Result<(), Box<dyn std::error::Error>> {
        let exec_request =
            ExecCommandRequest::new(command(), PermissionProfileSnapshot::read_only());
        let encoded = serde_json::to_string(&exec_request)?;
        let decoded: ExecCommandRequest = serde_json::from_str(&encoded)?;
        assert_eq!(decoded.command.argv, ["/bin/echo", "hello"]);

        let spawn_request =
            SpawnProcessRequest::new(command(), PermissionProfileSnapshot::read_only());
        let encoded = serde_json::to_string(&spawn_request)?;
        let decoded: SpawnProcessRequest = serde_json::from_str(&encoded)?;
        assert_eq!(
            decoded.options.terminal_size,
            ProtocolTerminalSize::default()
        );
        Ok(())
    }

    #[test]
    fn approval_request_round_trips_through_json() -> Result<(), Box<dyn std::error::Error>> {
        let request = ResolveApprovalRequest {
            work_order_id: WorkOrderId("wo-approval".to_string()),
            decision: ApprovalDecision::Approved,
            reason: Some("approved in protocol test".to_string()),
        };

        let encoded = serde_json::to_string(&request)?;
        let decoded: ResolveApprovalRequest = serde_json::from_str(&encoded)?;

        assert_eq!(decoded, request);
        Ok(())
    }

    #[test]
    fn run_approved_process_request_round_trips_through_json()
    -> Result<(), Box<dyn std::error::Error>> {
        let request = RunApprovedProcessRequest {
            work_order_id: WorkOrderId("wo-process".to_string()),
            options: ProcessSpawnOptions::default(),
        };

        let encoded = serde_json::to_string(&request)?;
        let decoded: RunApprovedProcessRequest = serde_json::from_str(&encoded)?;

        assert_eq!(decoded, request);
        Ok(())
    }

    #[test]
    fn store_snapshot_response_round_trips_through_json() -> Result<(), Box<dyn std::error::Error>>
    {
        let store = aer_work_order::InMemoryWorkOrderStore::default();
        store.create(command(), PermissionProfileSnapshot::read_only())?;
        let response = WorkOrderStoreSnapshotResponse {
            snapshot: store.snapshot()?,
        };

        let encoded = serde_json::to_string(&response)?;
        let decoded: WorkOrderStoreSnapshotResponse = serde_json::from_str(&encoded)?;

        assert_eq!(decoded.snapshot.work_orders.len(), 1);
        Ok(())
    }

    #[test]
    fn process_audit_records_response_round_trips_through_json()
    -> Result<(), Box<dyn std::error::Error>> {
        let record = ProcessAuditRecord {
            work_order_id: WorkOrderId("wo-1".to_string()),
            process_id: ProcessId("proc-1".to_string()),
            last_state: Some("exited:0".to_string()),
            exit_code: Some(0),
            stdout: "ok".to_string(),
            stderr: String::new(),
            output_delta_count: 1,
        };
        let response = ProcessAuditRecordsResponse {
            records: vec![record],
        };

        let encoded = serde_json::to_string(&response)?;
        let decoded: ProcessAuditRecordsResponse = serde_json::from_str(&encoded)?;

        assert_eq!(decoded.records.len(), 1);
        assert_eq!(decoded.records[0].stdout, "ok");
        Ok(())
    }

    #[test]
    fn adapter_executes_command_request() -> Result<(), RuntimeError> {
        let runtime = AgentExecutionRuntime::default_local()?;
        let adapter = RuntimeProtocolAdapter::new(&runtime);
        let mut request = ExecCommandRequest::new(
            CommandRequest::new(
                "session-1",
                AbsolutePathBuf::try_from(
                    std::env::current_dir().expect("current dir is available"),
                )
                .expect("current dir is absolute"),
                vec![
                    "/bin/sh".to_string(),
                    "-c".to_string(),
                    "printf protocol-adapter".to_string(),
                ],
                ExecutionMode::NonInteractive,
            ),
            PermissionProfileSnapshot::read_only(),
        );
        request.approval_mode = ApprovalMode::Never;

        let response = adapter.exec_command(request)?;

        assert_eq!(
            response
                .runtime
                .as_ref()
                .map(|runtime| runtime.stdout.as_str()),
            Some("protocol-adapter")
        );
        Ok(())
    }

    #[test]
    fn adapter_lists_and_gets_work_orders() -> Result<(), RuntimeError> {
        let runtime = AgentExecutionRuntime::default_local()?;
        let adapter = RuntimeProtocolAdapter::new(&runtime);
        let mut request =
            ExecCommandRequest::new(command(), PermissionProfileSnapshot::read_only());
        request.approval_mode = ApprovalMode::Never;

        let created = adapter.exec_command(request)?;
        let listed = adapter.list_work_orders()?;
        let fetched = adapter.get_work_order(WorkOrderIdRequest {
            work_order_id: created.work_order.id.clone(),
        })?;

        assert_eq!(listed.work_orders.len(), 1);
        assert_eq!(listed.work_orders[0].id, created.work_order.id);
        assert_eq!(fetched.work_order.id, created.work_order.id);
        Ok(())
    }

    #[test]
    fn adapter_returns_runtime_snapshot() -> Result<(), RuntimeError> {
        let runtime = AgentExecutionRuntime::default_local()?;
        let adapter = RuntimeProtocolAdapter::new(&runtime);
        let mut request =
            ExecCommandRequest::new(command(), PermissionProfileSnapshot::read_only());
        request.approval_mode = ApprovalMode::Never;
        let created = adapter.exec_command(request)?;

        let snapshot = adapter.snapshot()?;

        assert_eq!(snapshot.work_orders.len(), 1);
        assert_eq!(snapshot.work_orders[0].id, created.work_order.id);
        assert!(snapshot.processes.is_empty());
        assert!(snapshot.background_terminals.is_empty());
        Ok(())
    }

    #[test]
    fn adapter_exports_and_replaces_store_snapshot() -> Result<(), RuntimeError> {
        let runtime = AgentExecutionRuntime::default_local()?;
        let adapter = RuntimeProtocolAdapter::new(&runtime);
        let mut request =
            ExecCommandRequest::new(command(), PermissionProfileSnapshot::read_only());
        request.approval_mode = ApprovalMode::Never;
        let created = adapter.exec_command(request)?;

        let exported = adapter.work_order_store_snapshot()?;
        let restored = AgentExecutionRuntime::default_local()?;
        let restored_adapter = RuntimeProtocolAdapter::new(&restored);
        let ack =
            restored_adapter.replace_work_order_store_snapshot(WorkOrderStoreSnapshotRequest {
                snapshot: exported.snapshot,
            })?;
        let fetched = restored_adapter.get_work_order(WorkOrderIdRequest {
            work_order_id: created.work_order.id.clone(),
        })?;

        assert_eq!(ack, AckResponse::OK);
        assert_eq!(fetched.work_order.id, created.work_order.id);
        Ok(())
    }

    #[test]
    fn adapter_returns_process_audit_records() -> Result<(), RuntimeError> {
        let runtime = AgentExecutionRuntime::default_local()?;
        let pending = runtime
            .store()
            .create(command(), PermissionProfileSnapshot::read_only())?;
        runtime.store().start(&pending.id)?;
        let process_id = ProcessId("proc-protocol".to_string());
        runtime.store().record_output_delta(
            &pending.id,
            process_id.clone(),
            aer_events::OutputStream::Stdout,
            "protocol-output",
        )?;
        runtime
            .store()
            .finish_running_process(&pending.id, process_id, 0)?;
        let adapter = RuntimeProtocolAdapter::new(&runtime);

        let scoped = adapter.work_order_process_records(WorkOrderIdRequest {
            work_order_id: pending.id,
        })?;
        let listed = adapter.list_process_records()?;

        let record = scoped
            .records
            .iter()
            .find(|record| record.stdout == "protocol-output")
            .expect("target process audit record is present");
        assert_eq!(record.exit_code, Some(0));
        assert_eq!(listed.records.len(), scoped.records.len());
        Ok(())
    }

    #[test]
    fn adapter_resolves_approval_request() -> Result<(), RuntimeError> {
        let runtime = AgentExecutionRuntime::default_local()?;
        let pending = runtime
            .store()
            .create(command(), PermissionProfileSnapshot::read_only())?;
        runtime
            .store()
            .request_approval(&pending.id, "approval required")?;
        let adapter = RuntimeProtocolAdapter::new(&runtime);

        let before = adapter.approval_records(WorkOrderIdRequest {
            work_order_id: pending.id.clone(),
        })?;
        assert!(before.records.is_empty());

        let response = adapter.resolve_approval(ResolveApprovalRequest {
            work_order_id: pending.id.clone(),
            decision: ApprovalDecision::Denied,
            reason: Some("denied in protocol test".to_string()),
        })?;
        let after = adapter.approval_records(WorkOrderIdRequest {
            work_order_id: pending.id,
        })?;

        assert_eq!(
            response.work_order.status,
            aer_work_order::WorkOrderStatus::Denied
        );
        assert_eq!(after.records.len(), 1);
        assert_eq!(after.records[0].decision, ApprovalDecision::Denied);
        Ok(())
    }

    #[test]
    fn adapter_runs_approved_command() -> Result<(), Box<dyn std::error::Error>> {
        let runtime = AgentExecutionRuntime::default_local()?;
        let pending = runtime.store().create_with_sandbox_permissions(
            CommandRequest::new(
                "session-1",
                AbsolutePathBuf::try_from(
                    std::env::current_dir().expect("current dir is available"),
                )
                .expect("current dir is absolute"),
                vec![
                    "/bin/sh".to_string(),
                    "-c".to_string(),
                    "printf protocol-approved".to_string(),
                ],
                ExecutionMode::NonInteractive,
            ),
            PermissionProfileSnapshot::read_only(),
            codex_protocol::models::SandboxPermissions::UseDefault,
        )?;
        runtime
            .store()
            .request_approval(&pending.id, "approval required")?;
        let adapter = RuntimeProtocolAdapter::new(&runtime);
        adapter.resolve_approval(ResolveApprovalRequest {
            work_order_id: pending.id.clone(),
            decision: ApprovalDecision::Approved,
            reason: Some("approved in adapter test".to_string()),
        })?;

        let response = adapter.run_approved_command(WorkOrderIdRequest {
            work_order_id: pending.id,
        })?;

        assert_eq!(
            response
                .runtime
                .as_ref()
                .map(|runtime| runtime.stdout.as_str()),
            Some("protocol-approved")
        );
        Ok(())
    }

    #[test]
    fn adapter_runs_approved_process() -> Result<(), Box<dyn std::error::Error>> {
        let runtime = AgentExecutionRuntime::default_local()?;
        let pending = runtime.store().create_with_sandbox_permissions(
            CommandRequest::new(
                "session-1",
                AbsolutePathBuf::try_from(
                    std::env::current_dir().expect("current dir is available"),
                )
                .expect("current dir is absolute"),
                vec!["/bin/echo".to_string(), "process-approved".to_string()],
                ExecutionMode::NonInteractive,
            ),
            PermissionProfileSnapshot::read_only(),
            codex_protocol::models::SandboxPermissions::UseDefault,
        )?;
        runtime
            .store()
            .request_approval(&pending.id, "approval required")?;
        let adapter = RuntimeProtocolAdapter::new(&runtime);
        adapter.resolve_approval(ResolveApprovalRequest {
            work_order_id: pending.id.clone(),
            decision: ApprovalDecision::Approved,
            reason: Some("approved in process adapter test".to_string()),
        })?;

        let response = adapter.run_approved_process(RunApprovedProcessRequest {
            work_order_id: pending.id,
            options: ProcessSpawnOptions::default(),
        })?;

        assert!(response.process.is_some());
        assert!(matches!(
            response.work_order.status,
            aer_work_order::WorkOrderStatus::Running | aer_work_order::WorkOrderStatus::Completed
        ));
        Ok(())
    }
}
