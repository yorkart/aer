pub use aer_diff_tracker as diff_tracker;
pub use aer_events as events;
pub use aer_exec_policy as exec_policy;
pub use aer_execution_orchestrator as orchestrator;
pub use aer_process_runtime as process_runtime;
pub use aer_work_order as work_order;
pub use codex_protocol as permission_profile;

use std::sync::Arc;

use aer_events::ApprovalDecision;
use aer_events::ProcessId;
use aer_events::RuntimeEvent;
use aer_events::WorkOrderId;
use aer_exec_policy::ApprovalMode;
use aer_exec_policy::PolicyAssessment;
use aer_exec_policy::PolicyAssessmentDecision;
use aer_exec_policy::PolicyAssessmentRequest;
use aer_exec_policy::assess_exec_policy;
use aer_execution_orchestrator::ExecutionOrchestrator;
use aer_execution_orchestrator::ExecutionOrchestratorError;
use aer_execution_orchestrator::ExecutionRequest;
use aer_execution_orchestrator::ExecutionSubmission;
use aer_process_runtime::LocalProcessManager;
use aer_process_runtime::LocalProcessRuntime;
use aer_process_runtime::LocalProcessRuntimeConfig;
use aer_process_runtime::LocalProcessRuntimeError;
use aer_process_runtime::ManagedProcessEvent;
use aer_process_runtime::ManagedProcessEventPayload;
use aer_process_runtime::ManagedProcessMode;
use aer_process_runtime::ManagedProcessOutput;
use aer_process_runtime::ManagedProcessSnapshot;
use aer_process_runtime::ManagedProcessStatus;
use aer_process_runtime::SpawnBackgroundOptions;
use aer_process_runtime::TerminalSize;
use aer_work_order::ApprovalRecord;
use aer_work_order::CommandRequest;
use aer_work_order::InMemoryWorkOrderStore;
use aer_work_order::PermissionProfileSnapshot;
use aer_work_order::ProcessAuditRecord;
use aer_work_order::WorkOrder;
use aer_work_order::WorkOrderError;
use aer_work_order::WorkOrderStoreSnapshot;
use codex_execpolicy::Policy;
use codex_network_proxy::NetworkProxy;
use codex_protocol::models::SandboxPermissions;
use codex_utils_absolute_path::AbsolutePathBuf;
use serde::Deserialize;
use serde::Serialize;
use thiserror::Error;

#[derive(Debug, Clone)]
pub struct RuntimeConfig {
    pub policy: Policy,
    pub process: LocalProcessRuntimeConfig,
    pub network_proxy: Option<Arc<NetworkProxy>>,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            policy: Policy::empty(),
            process: LocalProcessRuntimeConfig::default(),
            network_proxy: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AgentExecutionRuntime {
    store: InMemoryWorkOrderStore,
    orchestrator: ExecutionOrchestrator<LocalProcessRuntime>,
    process_manager: LocalProcessManager,
}

impl AgentExecutionRuntime {
    pub fn new(config: RuntimeConfig) -> Result<Self, RuntimeError> {
        let store = InMemoryWorkOrderStore::default();
        let runtime = LocalProcessRuntime::new_with_network_proxy(
            config.process.clone(),
            config.network_proxy.clone(),
        );
        let orchestrator = ExecutionOrchestrator::new(store.clone(), config.policy, runtime);
        let process_manager = LocalProcessManager::new_with_event_sink_and_network_proxy(
            config.process,
            Some(process_event_sink(store.clone())),
            config.network_proxy,
        )?;
        Ok(Self {
            store,
            orchestrator,
            process_manager,
        })
    }

    pub fn default_local() -> Result<Self, RuntimeError> {
        Self::new(RuntimeConfig::default())
    }

    pub fn store(&self) -> &InMemoryWorkOrderStore {
        &self.store
    }

    pub fn exec_command(
        &self,
        request: ExecutionRequest,
    ) -> Result<ExecutionSubmission, RuntimeError> {
        Ok(self.orchestrator.submit(request)?)
    }

    pub fn run_approved_command(
        &self,
        id: &WorkOrderId,
    ) -> Result<ExecutionSubmission, RuntimeError> {
        Ok(self.orchestrator.run_approved(id)?)
    }

    pub fn spawn_process(
        &self,
        request: BackgroundSpawnRequest,
    ) -> Result<BackgroundSpawnSubmission, RuntimeError> {
        let work_order = self.store.create_with_sandbox_permissions(
            request.command,
            request.permission_snapshot.clone(),
            request.sandbox_permissions,
        )?;
        let assessment = assess_exec_policy(PolicyAssessmentRequest {
            command: &work_order.request.argv,
            policy: self.orchestrator.policy(),
            approval_mode: request.approval_mode,
            permission_profile: &request.permission_snapshot.effective,
            sandbox_permissions: request.sandbox_permissions,
        });

        match assessment.decision {
            PolicyAssessmentDecision::Forbidden => {
                let reason = assessment
                    .reason
                    .clone()
                    .unwrap_or_else(|| "blocked by execution policy".to_string());
                let work_order = self.store.deny(&work_order.id, reason)?;
                Ok(BackgroundSpawnSubmission {
                    work_order,
                    assessment,
                    process: None,
                })
            }
            PolicyAssessmentDecision::Prompt => {
                let reason = assessment
                    .reason
                    .clone()
                    .unwrap_or_else(|| "approval required by execution policy".to_string());
                let work_order = self.store.request_approval(&work_order.id, reason)?;
                Ok(BackgroundSpawnSubmission {
                    work_order,
                    assessment,
                    process: None,
                })
            }
            PolicyAssessmentDecision::Allow => {
                self.store.start(&work_order.id)?;
                let process = match self.process_manager.spawn_background_work_order(
                    &work_order,
                    &assessment,
                    request.sandbox_permissions,
                    request.options,
                ) {
                    Ok(process) => process,
                    Err(error) => {
                        let _ = self.store.fail(&work_order.id, Some(error.to_string()));
                        return Err(error.into());
                    }
                };
                self.store
                    .record_process_state(&work_order.id, process.id.clone(), "running")?;
                let work_order = self.store.get(&work_order.id)?;
                Ok(BackgroundSpawnSubmission {
                    work_order,
                    assessment,
                    process: Some(process),
                })
            }
        }
    }

    pub fn run_approved_process(
        &self,
        id: &WorkOrderId,
        options: SpawnBackgroundOptions,
    ) -> Result<BackgroundSpawnSubmission, RuntimeError> {
        let work_order = self.store.get(id)?;
        let assessment = PolicyAssessment {
            decision: PolicyAssessmentDecision::Allow,
            reason: None,
            evaluated_commands: vec![work_order.request.argv.clone()],
            used_complex_parsing: false,
            bypass_sandbox: false,
        };
        self.store.start(&work_order.id)?;
        let process = match self.process_manager.spawn_background_work_order(
            &work_order,
            &assessment,
            work_order.sandbox_permissions,
            options,
        ) {
            Ok(process) => process,
            Err(error) => {
                let _ = self.store.fail(&work_order.id, Some(error.to_string()));
                return Err(error.into());
            }
        };
        self.store
            .record_process_state(&work_order.id, process.id.clone(), "running")?;
        let work_order = self.store.get(&work_order.id)?;
        Ok(BackgroundSpawnSubmission {
            work_order,
            assessment,
            process: Some(process),
        })
    }

    pub fn list_work_orders(&self) -> Result<Vec<WorkOrder>, RuntimeError> {
        Ok(self.store.list()?)
    }

    pub fn get_work_order(&self, id: &WorkOrderId) -> Result<WorkOrder, RuntimeError> {
        Ok(self.store.get(id)?)
    }

    pub fn work_order_events(&self, id: &WorkOrderId) -> Result<Vec<RuntimeEvent>, RuntimeError> {
        Ok(self.store.events(id)?)
    }

    pub fn work_order_store_snapshot(&self) -> Result<WorkOrderStoreSnapshot, RuntimeError> {
        Ok(self.store.snapshot()?)
    }

    pub fn replace_work_order_store_snapshot(
        &self,
        snapshot: WorkOrderStoreSnapshot,
    ) -> Result<(), RuntimeError> {
        Ok(self.store.replace_with_snapshot(snapshot)?)
    }

    pub fn approval_records(&self, id: &WorkOrderId) -> Result<Vec<ApprovalRecord>, RuntimeError> {
        Ok(self.store.approval_records(id)?)
    }

    pub fn work_order_process_records(
        &self,
        id: &WorkOrderId,
    ) -> Result<Vec<ProcessAuditRecord>, RuntimeError> {
        Ok(self.store.process_records(id)?)
    }

    pub fn list_process_records(&self) -> Result<Vec<ProcessAuditRecord>, RuntimeError> {
        Ok(self.store.list_process_records()?)
    }

    pub fn resolve_approval(
        &self,
        id: &WorkOrderId,
        decision: ApprovalDecision,
        reason: Option<String>,
    ) -> Result<WorkOrder, RuntimeError> {
        Ok(self.store.resolve_approval(id, decision, reason)?)
    }

    pub fn list_processes(&self) -> Result<Vec<ManagedProcessSnapshot>, RuntimeError> {
        Ok(self.process_manager.list()?)
    }

    pub fn list_background_terminals(&self) -> Result<Vec<BackgroundTerminalInfo>, RuntimeError> {
        Ok(self
            .process_manager
            .list()?
            .into_iter()
            .filter(|process| process.status == ManagedProcessStatus::Running)
            .map(BackgroundTerminalInfo::from)
            .collect())
    }

    pub fn get_process(&self, id: &ProcessId) -> Result<ManagedProcessSnapshot, RuntimeError> {
        Ok(self.process_manager.get(id)?)
    }

    pub fn read_process_output(
        &self,
        id: &ProcessId,
    ) -> Result<ManagedProcessOutput, RuntimeError> {
        Ok(self.process_manager.read_output(id)?)
    }

    pub fn write_stdin(&self, id: &ProcessId, bytes: Vec<u8>) -> Result<(), RuntimeError> {
        Ok(self.process_manager.write_stdin(id, bytes)?)
    }

    pub fn close_stdin(&self, id: &ProcessId) -> Result<(), RuntimeError> {
        Ok(self.process_manager.close_stdin(id)?)
    }

    pub fn resize(&self, id: &ProcessId, size: TerminalSize) -> Result<(), RuntimeError> {
        Ok(self.process_manager.resize(id, size)?)
    }

    pub fn interrupt_process(
        &self,
        id: &ProcessId,
    ) -> Result<ManagedProcessSnapshot, RuntimeError> {
        Ok(self.process_manager.interrupt(id)?)
    }

    pub fn terminate_process(
        &self,
        id: &ProcessId,
    ) -> Result<ManagedProcessSnapshot, RuntimeError> {
        let snapshot = self.process_manager.terminate(id)?;
        let _ = self.store.cancel(
            &snapshot.work_order_id,
            Some("process terminated".to_string()),
        );
        Ok(snapshot)
    }
}

fn process_event_sink(
    store: InMemoryWorkOrderStore,
) -> Arc<dyn Fn(ManagedProcessEvent) + Send + Sync + 'static> {
    Arc::new(move |event| match event.payload {
        ManagedProcessEventPayload::OutputDelta { stream, text } => {
            let _ = store.record_output_delta(&event.work_order_id, event.process_id, stream, text);
        }
        ManagedProcessEventPayload::ProcessState { state } => {
            let _ = store.record_process_state(&event.work_order_id, event.process_id, state);
        }
        ManagedProcessEventPayload::Exited { exit_code } => {
            let _ = store.finish_running_process(&event.work_order_id, event.process_id, exit_code);
        }
    })
}

#[derive(Debug, Clone)]
pub struct BackgroundSpawnRequest {
    pub command: CommandRequest,
    pub permission_snapshot: PermissionProfileSnapshot,
    pub approval_mode: ApprovalMode,
    pub sandbox_permissions: SandboxPermissions,
    pub options: SpawnBackgroundOptions,
}

impl BackgroundSpawnRequest {
    pub fn new(command: CommandRequest, permission_snapshot: PermissionProfileSnapshot) -> Self {
        Self {
            command,
            permission_snapshot,
            approval_mode: ApprovalMode::OnRequest,
            sandbox_permissions: SandboxPermissions::UseDefault,
            options: SpawnBackgroundOptions::default(),
        }
    }

    pub fn with_options(mut self, options: SpawnBackgroundOptions) -> Self {
        self.options = options;
        self
    }

    pub fn with_approval_mode(mut self, approval_mode: ApprovalMode) -> Self {
        self.approval_mode = approval_mode;
        self
    }

    pub fn with_sandbox_permissions(mut self, sandbox_permissions: SandboxPermissions) -> Self {
        self.sandbox_permissions = sandbox_permissions;
        self
    }
}

#[derive(Debug, Clone)]
pub struct BackgroundSpawnSubmission {
    pub work_order: WorkOrder,
    pub assessment: PolicyAssessment,
    pub process: Option<ManagedProcessSnapshot>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct BackgroundTerminalInfo {
    pub process_id: ProcessId,
    pub work_order_id: WorkOrderId,
    pub argv: Vec<String>,
    pub cwd: AbsolutePathBuf,
    pub mode: ManagedProcessMode,
    pub status: ManagedProcessStatus,
}

impl From<ManagedProcessSnapshot> for BackgroundTerminalInfo {
    fn from(snapshot: ManagedProcessSnapshot) -> Self {
        Self {
            process_id: snapshot.id,
            work_order_id: snapshot.work_order_id,
            argv: snapshot.argv,
            cwd: snapshot.cwd,
            mode: snapshot.mode,
            status: snapshot.status,
        }
    }
}

#[derive(Debug, Error)]
pub enum RuntimeError {
    #[error(transparent)]
    Execution(#[from] ExecutionOrchestratorError),
    #[error(transparent)]
    Process(#[from] LocalProcessRuntimeError),
    #[error(transparent)]
    WorkOrder(#[from] WorkOrderError),
}

pub mod prelude {
    pub use aer_events::ApprovalDecision;
    pub use aer_events::ProcessId;
    pub use aer_events::RuntimeEvent;
    pub use aer_events::WorkOrderId;
    pub use aer_exec_policy::ApprovalMode;
    pub use aer_exec_policy::PolicyAssessment;
    pub use aer_exec_policy::PolicyAssessmentDecision;
    pub use aer_execution_orchestrator::ExecutionOrchestrator;
    pub use aer_execution_orchestrator::ExecutionRequest;
    pub use aer_execution_orchestrator::ExecutionSubmission;
    pub use aer_execution_orchestrator::NoopRuntime;
    pub use aer_execution_orchestrator::RuntimeExecution;
    pub use aer_process_runtime::LocalProcessManager;
    pub use aer_process_runtime::LocalProcessRuntime;
    pub use aer_process_runtime::LocalProcessRuntimeConfig;
    pub use aer_process_runtime::ManagedProcessEvent;
    pub use aer_process_runtime::ManagedProcessEventPayload;
    pub use aer_process_runtime::ManagedProcessMode;
    pub use aer_process_runtime::ManagedProcessOutput;
    pub use aer_process_runtime::ManagedProcessSnapshot;
    pub use aer_process_runtime::ManagedProcessStatus;
    pub use aer_process_runtime::ProcessSignal;
    pub use aer_process_runtime::SpawnBackgroundOptions;
    pub use aer_process_runtime::TerminalSize;
    pub use aer_work_order::ApprovalRecord;
    pub use aer_work_order::CommandRequest;
    pub use aer_work_order::InMemoryWorkOrderStore;
    pub use aer_work_order::PermissionProfileSnapshot;
    pub use aer_work_order::ProcessAuditRecord;
    pub use aer_work_order::WorkOrder;
    pub use aer_work_order::WorkOrderAuditTrail;
    pub use aer_work_order::WorkOrderStatus;
    pub use aer_work_order::WorkOrderStoreSnapshot;
    pub use codex_protocol::models::SandboxPermissions;

    pub use crate::AgentExecutionRuntime;
    pub use crate::BackgroundSpawnRequest;
    pub use crate::BackgroundSpawnSubmission;
    pub use crate::BackgroundTerminalInfo;
    pub use crate::RuntimeConfig;
    pub use crate::RuntimeError;
}

#[cfg(test)]
mod tests {
    use super::*;
    use aer_events::RuntimeEventPayload;
    use aer_process_runtime::ManagedProcessMode;
    use aer_work_order::ExecutionMode;
    use aer_work_order::WorkOrderStatus;
    use codex_execpolicy::PolicyParser;
    use codex_utils_absolute_path::AbsolutePathBuf;
    use std::time::Duration;

    fn command(argv: &[&str], mode: ExecutionMode) -> Result<CommandRequest, RuntimeError> {
        Ok(CommandRequest::new(
            "session-1",
            AbsolutePathBuf::try_from(std::env::current_dir().expect("current dir is available"))
                .expect("current dir is absolute"),
            argv.iter().map(|part| (*part).to_string()).collect(),
            mode,
        ))
    }

    #[test]
    fn runtime_exec_command_runs_local_process() -> Result<(), RuntimeError> {
        let runtime = AgentExecutionRuntime::default_local()?;
        let submission = runtime.exec_command(ExecutionRequest {
            command: command(
                &["/bin/sh", "-c", "printf runtime-facade"],
                ExecutionMode::NonInteractive,
            )?,
            permission_snapshot: PermissionProfileSnapshot::read_only(),
            approval_mode: ApprovalMode::Never,
            sandbox_permissions: SandboxPermissions::UseDefault,
        })?;

        assert_eq!(submission.work_order.status, WorkOrderStatus::Completed);
        assert_eq!(
            submission.runtime.as_ref().map(|runtime| runtime.exit_code),
            Some(0)
        );
        assert_eq!(
            submission
                .runtime
                .as_ref()
                .map(|runtime| runtime.stdout.as_str()),
            Some("runtime-facade")
        );
        Ok(())
    }

    #[test]
    fn runtime_manages_background_pty_process() -> Result<(), RuntimeError> {
        let runtime = AgentExecutionRuntime::default_local()?;
        let submission = runtime.spawn_process(
            BackgroundSpawnRequest::new(
                command(&["/bin/sh"], ExecutionMode::Interactive)?,
                PermissionProfileSnapshot::read_only(),
            )
            .with_approval_mode(ApprovalMode::Never)
            .with_options(SpawnBackgroundOptions {
                mode: ManagedProcessMode::Pty,
                terminal_size: TerminalSize { rows: 24, cols: 80 },
            }),
        )?;
        let process = submission.process.expect("process starts");

        runtime.resize(
            &process.id,
            TerminalSize {
                rows: 30,
                cols: 100,
            },
        )?;
        runtime.write_stdin(&process.id, b"printf pty-facade\\n\nexit\n".to_vec())?;

        let mut output = String::new();
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(50));
            output = runtime.read_process_output(&process.id)?.stdout;
            if output.contains("pty-facade") {
                break;
            }
        }
        assert!(output.contains("pty-facade"), "output was {output:?}");
        Ok(())
    }

    #[test]
    fn runtime_records_background_process_output_events() -> Result<(), RuntimeError> {
        let runtime = AgentExecutionRuntime::default_local()?;
        let submission = runtime.spawn_process(
            BackgroundSpawnRequest::new(
                command(
                    &["/bin/sh", "-c", "printf event-facade"],
                    ExecutionMode::NonInteractive,
                )?,
                PermissionProfileSnapshot::read_only(),
            )
            .with_approval_mode(ApprovalMode::Never),
        )?;
        let work_order_id = submission.work_order.id;

        let mut events = Vec::new();
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(50));
            events = runtime.work_order_events(&work_order_id)?;
            if events.iter().any(|event| {
                matches!(
                    &event.payload,
                    RuntimeEventPayload::OutputDelta { text, .. }
                        if text.contains("event-facade")
                )
            }) {
                break;
            }
        }

        assert!(events.iter().any(|event| {
            matches!(
                &event.payload,
                RuntimeEventPayload::OutputDelta { text, .. }
                    if text.contains("event-facade")
            )
        }));
        assert!(
            events
                .iter()
                .any(|event| matches!(event.payload, RuntimeEventPayload::End { .. }))
        );
        Ok(())
    }

    #[test]
    fn runtime_lists_process_audit_records() -> Result<(), RuntimeError> {
        let runtime = AgentExecutionRuntime::default_local()?;
        let submission = runtime.spawn_process(
            BackgroundSpawnRequest::new(
                command(
                    &["/bin/sh", "-c", "printf audit-record"],
                    ExecutionMode::NonInteractive,
                )?,
                PermissionProfileSnapshot::read_only(),
            )
            .with_approval_mode(ApprovalMode::Never),
        )?;
        let work_order_id = submission.work_order.id;

        let mut records = Vec::new();
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(50));
            records = runtime.work_order_process_records(&work_order_id)?;
            if records
                .iter()
                .any(|record| record.stdout.contains("audit-record"))
            {
                break;
            }
        }

        assert_eq!(records.len(), 1);
        assert!(records[0].stdout.contains("audit-record"));
        assert_eq!(runtime.list_process_records()?.len(), 1);
        Ok(())
    }

    #[test]
    fn runtime_interrupts_background_process() -> Result<(), RuntimeError> {
        let runtime = AgentExecutionRuntime::default_local()?;
        let submission = runtime.spawn_process(
            BackgroundSpawnRequest::new(
                command(
                    &["/bin/sh", "-c", "while true; do sleep 1; done"],
                    ExecutionMode::NonInteractive,
                )?,
                PermissionProfileSnapshot::read_only(),
            )
            .with_approval_mode(ApprovalMode::Never),
        )?;
        let process = submission.process.expect("process starts");
        let work_order_id = submission.work_order.id;

        runtime.interrupt_process(&process.id)?;

        let mut events = Vec::new();
        for _ in 0..50 {
            std::thread::sleep(Duration::from_millis(50));
            events = runtime.work_order_events(&work_order_id)?;
            if events
                .iter()
                .any(|event| matches!(event.payload, RuntimeEventPayload::End { .. }))
            {
                break;
            }
        }

        assert!(events.iter().any(|event| {
            matches!(
                &event.payload,
                RuntimeEventPayload::ProcessState { state, .. } if state == "interrupted"
            )
        }));
        assert!(
            events
                .iter()
                .any(|event| matches!(event.payload, RuntimeEventPayload::End { .. }))
        );
        Ok(())
    }

    #[test]
    fn runtime_lists_running_background_terminals() -> Result<(), RuntimeError> {
        let runtime = AgentExecutionRuntime::default_local()?;
        assert!(runtime.list_background_terminals()?.is_empty());
        let submission = runtime.spawn_process(
            BackgroundSpawnRequest::new(
                command(&["/bin/cat"], ExecutionMode::Interactive)?,
                PermissionProfileSnapshot::read_only(),
            )
            .with_approval_mode(ApprovalMode::Never),
        )?;
        let process = submission.process.expect("process starts");

        let terminals = runtime.list_background_terminals()?;
        assert_eq!(terminals.len(), 1);
        assert_eq!(terminals[0].process_id, process.id);
        assert_eq!(terminals[0].work_order_id, submission.work_order.id);
        assert_eq!(terminals[0].argv, ["/bin/cat"]);

        runtime.terminate_process(&process.id)?;
        assert!(runtime.list_background_terminals()?.is_empty());
        Ok(())
    }

    #[test]
    fn runtime_marks_work_order_failed_when_background_spawn_fails() -> Result<(), RuntimeError> {
        let runtime = AgentExecutionRuntime::default_local()?;

        let error = runtime
            .spawn_process(
                BackgroundSpawnRequest::new(
                    command(
                        &["/definitely/missing/aer-executable"],
                        ExecutionMode::NonInteractive,
                    )?,
                    PermissionProfileSnapshot::read_only(),
                )
                .with_approval_mode(ApprovalMode::Never),
            )
            .unwrap_err();

        assert!(matches!(error, RuntimeError::Process(_)));
        let work_orders = runtime.list_work_orders()?;
        assert_eq!(work_orders.len(), 1);
        assert_eq!(work_orders[0].status, WorkOrderStatus::Failed);
        let events = runtime.work_order_events(&work_orders[0].id)?;
        assert!(
            events
                .iter()
                .any(|event| matches!(event.payload, RuntimeEventPayload::End { .. }))
        );
        Ok(())
    }

    #[test]
    fn runtime_resolves_approval_and_records_decision() -> Result<(), Box<dyn std::error::Error>> {
        let mut parser = PolicyParser::new();
        parser.parse(
            "test.rules",
            r#"prefix_rule(pattern = ["/bin/echo"], decision = "prompt")"#,
        )?;
        let runtime = AgentExecutionRuntime::new(RuntimeConfig {
            policy: parser.build(),
            process: LocalProcessRuntimeConfig::default(),
            network_proxy: None,
        })?;
        let submission = runtime.exec_command(ExecutionRequest {
            command: command(&["/bin/echo", "approval"], ExecutionMode::NonInteractive)?,
            permission_snapshot: PermissionProfileSnapshot::read_only(),
            approval_mode: ApprovalMode::OnRequest,
            sandbox_permissions: SandboxPermissions::UseDefault,
        })?;

        assert_eq!(
            submission.work_order.status,
            WorkOrderStatus::AwaitingApproval
        );
        let approved = runtime.resolve_approval(
            &submission.work_order.id,
            ApprovalDecision::Approved,
            Some("allowed for test".to_string()),
        )?;

        assert_eq!(approved.status, WorkOrderStatus::Approved);
        let records = runtime.approval_records(&submission.work_order.id)?;
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].decision, ApprovalDecision::Approved);
        let events = runtime.work_order_events(&submission.work_order.id)?;
        assert!(events.iter().any(|event| {
            matches!(
                event.payload,
                RuntimeEventPayload::ApprovalResolved {
                    decision: ApprovalDecision::Approved,
                    ..
                }
            )
        }));
        Ok(())
    }

    #[test]
    fn runtime_runs_approved_command() -> Result<(), Box<dyn std::error::Error>> {
        let mut parser = PolicyParser::new();
        parser.parse(
            "test.rules",
            r#"prefix_rule(pattern = ["/bin/echo"], decision = "prompt")"#,
        )?;
        let runtime = AgentExecutionRuntime::new(RuntimeConfig {
            policy: parser.build(),
            process: LocalProcessRuntimeConfig::default(),
            network_proxy: None,
        })?;
        let submission = runtime.exec_command(ExecutionRequest {
            command: command(
                &["/bin/echo", "approved-run"],
                ExecutionMode::NonInteractive,
            )?,
            permission_snapshot: PermissionProfileSnapshot::read_only(),
            approval_mode: ApprovalMode::OnRequest,
            sandbox_permissions: SandboxPermissions::UseDefault,
        })?;
        runtime.resolve_approval(
            &submission.work_order.id,
            ApprovalDecision::Approved,
            Some("approved for run".to_string()),
        )?;

        let completed = runtime.run_approved_command(&submission.work_order.id)?;

        assert_eq!(completed.work_order.status, WorkOrderStatus::Completed);
        assert_eq!(
            completed
                .runtime
                .as_ref()
                .map(|runtime| runtime.stdout.as_str()),
            Some("approved-run\n")
        );
        Ok(())
    }

    #[test]
    fn runtime_exports_and_replaces_work_order_store_snapshot() -> Result<(), RuntimeError> {
        let runtime = AgentExecutionRuntime::default_local()?;
        let submission = runtime.exec_command(ExecutionRequest {
            command: command(
                &["/bin/sh", "-c", "printf snapshot-facade"],
                ExecutionMode::NonInteractive,
            )?,
            permission_snapshot: PermissionProfileSnapshot::read_only(),
            approval_mode: ApprovalMode::Never,
            sandbox_permissions: SandboxPermissions::UseDefault,
        })?;
        let snapshot = runtime.work_order_store_snapshot()?;

        let restored = AgentExecutionRuntime::default_local()?;
        restored.replace_work_order_store_snapshot(snapshot)?;

        let work_order = restored.get_work_order(&submission.work_order.id)?;
        let events = restored.work_order_events(&submission.work_order.id)?;
        assert_eq!(work_order.status, WorkOrderStatus::Completed);
        assert!(
            events
                .iter()
                .any(|event| matches!(event.payload, RuntimeEventPayload::End { .. }))
        );
        Ok(())
    }

    #[test]
    fn runtime_runs_approved_background_process() -> Result<(), Box<dyn std::error::Error>> {
        let mut parser = PolicyParser::new();
        parser.parse(
            "test.rules",
            r#"prefix_rule(pattern = ["/bin/echo"], decision = "prompt")"#,
        )?;
        let runtime = AgentExecutionRuntime::new(RuntimeConfig {
            policy: parser.build(),
            process: LocalProcessRuntimeConfig::default(),
            network_proxy: None,
        })?;
        let submission = runtime.spawn_process(
            BackgroundSpawnRequest::new(
                command(
                    &["/bin/echo", "approved-background"],
                    ExecutionMode::NonInteractive,
                )?,
                PermissionProfileSnapshot::read_only(),
            )
            .with_approval_mode(ApprovalMode::OnRequest),
        )?;
        assert!(submission.process.is_none());
        runtime.resolve_approval(
            &submission.work_order.id,
            ApprovalDecision::Approved,
            Some("approved for background run".to_string()),
        )?;

        let started = runtime
            .run_approved_process(&submission.work_order.id, SpawnBackgroundOptions::default())?;
        let process = started.process.expect("approved process starts");

        let mut output = String::new();
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(50));
            output = runtime.read_process_output(&process.id)?.stdout;
            if output.contains("approved-background") {
                break;
            }
        }

        assert!(output.contains("approved-background"));
        Ok(())
    }
}
