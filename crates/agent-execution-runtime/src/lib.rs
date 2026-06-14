pub use aer_diff_tracker as diff_tracker;
pub use aer_events as events;
pub use aer_exec_policy as exec_policy;
pub use aer_execution as execution;
pub use aer_execution_orchestrator as orchestrator;
pub use aer_process_runtime as process_runtime;
pub use codex_protocol as permission_profile;

use std::sync::Arc;

use aer_events::ApprovalDecision;
use aer_events::ExecutionId;
use aer_events::ProcessId;
use aer_events::RuntimeEvent;
use aer_exec_policy::ApprovalMode;
use aer_exec_policy::PolicyAssessment;
use aer_exec_policy::PolicyAssessmentDecision;
use aer_exec_policy::PolicyAssessmentRequest;
use aer_exec_policy::assess_exec_policy;
use aer_execution::ApprovalRecord;
use aer_execution::CommandRequest;
use aer_execution::Execution;
use aer_execution::ExecutionError;
use aer_execution::ExecutionStatus;
use aer_execution::ExecutionStoreSnapshot;
use aer_execution::InMemoryExecutionStore;
use aer_execution::PermissionProfileSnapshot;
use aer_execution::ProcessAuditRecord;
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
use aer_process_runtime::ManagedProcessOptions;
use aer_process_runtime::ManagedProcessOutput;
use aer_process_runtime::ManagedProcessSnapshot;
use aer_process_runtime::ManagedProcessStatus;
use aer_process_runtime::TerminalSize;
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
    store: InMemoryExecutionStore,
    orchestrator: ExecutionOrchestrator<LocalProcessRuntime>,
    process_manager: LocalProcessManager,
}

impl AgentExecutionRuntime {
    pub fn new(config: RuntimeConfig) -> Result<Self, RuntimeError> {
        let store = InMemoryExecutionStore::default();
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

    pub fn store(&self) -> &InMemoryExecutionStore {
        &self.store
    }

    pub fn exec_command(
        &self,
        request: CommandExecutionRequest,
    ) -> Result<ExecutionSubmission, RuntimeError> {
        Ok(self.orchestrator.submit(request.into())?)
    }

    pub fn run_approved_command(
        &self,
        id: &ExecutionId,
    ) -> Result<ExecutionSubmission, RuntimeError> {
        Ok(self.orchestrator.run_approved(id)?)
    }

    pub fn exec_command_handle(
        &self,
        request: CommandExecutionRequest,
    ) -> Result<CommandExecution<'_>, RuntimeError> {
        let submission = self.exec_command(request)?;
        Ok(CommandExecution::new(self, submission))
    }

    pub fn run_approved_command_handle(
        &self,
        handle: &ExecutionHandle<'_>,
    ) -> Result<CommandExecution<'_>, RuntimeError> {
        let submission = self.run_approved_command(handle.id())?;
        Ok(CommandExecution::new(self, submission))
    }

    pub fn spawn_process(
        &self,
        request: ManagedSpawnRequest,
    ) -> Result<ManagedSpawnSubmission, RuntimeError> {
        let sandbox_permissions = SandboxPermissions::UseDefault;
        let execution = self.store.create_with_sandbox_permissions(
            request.command,
            request.permission_snapshot.clone(),
            sandbox_permissions,
        )?;
        let assessment = assess_exec_policy(PolicyAssessmentRequest {
            command: &execution.request.argv,
            policy: self.orchestrator.policy(),
            approval_mode: request.approval_mode,
            permission_profile: &request.permission_snapshot.effective,
            sandbox_permissions,
        });

        match assessment.decision {
            PolicyAssessmentDecision::Forbidden => {
                let reason = assessment
                    .reason
                    .clone()
                    .unwrap_or_else(|| "blocked by execution policy".to_string());
                let execution = self.store.deny(&execution.id, reason)?;
                Ok(ManagedSpawnSubmission {
                    execution,
                    assessment,
                    process: None,
                })
            }
            PolicyAssessmentDecision::Prompt => {
                let reason = assessment
                    .reason
                    .clone()
                    .unwrap_or_else(|| "approval required by execution policy".to_string());
                let execution = self.store.request_approval(&execution.id, reason)?;
                Ok(ManagedSpawnSubmission {
                    execution,
                    assessment,
                    process: None,
                })
            }
            PolicyAssessmentDecision::Allow => {
                self.store.start(&execution.id)?;
                let process = match self.process_manager.spawn_managed_execution(
                    &execution,
                    &assessment,
                    sandbox_permissions,
                    request.options,
                ) {
                    Ok(process) => process,
                    Err(error) => {
                        let _ = self.store.fail(&execution.id, Some(error.to_string()));
                        return Err(error.into());
                    }
                };
                self.store
                    .record_process_state(&execution.id, process.id.clone(), "running")?;
                let execution = self.store.get(&execution.id)?;
                Ok(ManagedSpawnSubmission {
                    execution,
                    assessment,
                    process: Some(process),
                })
            }
        }
    }

    pub fn run_approved_process(
        &self,
        id: &ExecutionId,
        options: ManagedProcessOptions,
    ) -> Result<ManagedSpawnSubmission, RuntimeError> {
        let execution = self.store.get(id)?;
        let assessment = PolicyAssessment {
            decision: PolicyAssessmentDecision::Allow,
            reason: None,
            evaluated_commands: vec![execution.request.argv.clone()],
            used_complex_parsing: false,
            bypass_sandbox: false,
        };
        self.store.start(&execution.id)?;
        let process = match self.process_manager.spawn_managed_execution(
            &execution,
            &assessment,
            execution.sandbox_permissions,
            options,
        ) {
            Ok(process) => process,
            Err(error) => {
                let _ = self.store.fail(&execution.id, Some(error.to_string()));
                return Err(error.into());
            }
        };
        self.store
            .record_process_state(&execution.id, process.id.clone(), "running")?;
        let execution = self.store.get(&execution.id)?;
        Ok(ManagedSpawnSubmission {
            execution,
            assessment,
            process: Some(process),
        })
    }

    pub fn spawn_process_handle(
        &self,
        request: ManagedSpawnRequest,
    ) -> Result<ManagedProcessExecution<'_>, RuntimeError> {
        let submission = self.spawn_process(request)?;
        Ok(ManagedProcessExecution::new(self, submission))
    }

    pub fn run_approved_process_handle(
        &self,
        handle: &ExecutionHandle<'_>,
        options: ManagedProcessOptions,
    ) -> Result<ManagedProcessExecution<'_>, RuntimeError> {
        let submission = self.run_approved_process(handle.id(), options)?;
        Ok(ManagedProcessExecution::new(self, submission))
    }

    pub fn list_executions(&self) -> Result<Vec<Execution>, RuntimeError> {
        Ok(self.store.list()?)
    }

    pub fn get_execution(&self, id: &ExecutionId) -> Result<Execution, RuntimeError> {
        Ok(self.store.get(id)?)
    }

    pub fn execution_handle(&self, id: ExecutionId) -> ExecutionHandle<'_> {
        ExecutionHandle { runtime: self, id }
    }

    pub fn execution_events(&self, id: &ExecutionId) -> Result<Vec<RuntimeEvent>, RuntimeError> {
        Ok(self.store.events(id)?)
    }

    pub fn execution_store_snapshot(&self) -> Result<ExecutionStoreSnapshot, RuntimeError> {
        Ok(self.store.snapshot()?)
    }

    pub fn replace_execution_store_snapshot(
        &self,
        snapshot: ExecutionStoreSnapshot,
    ) -> Result<(), RuntimeError> {
        Ok(self.store.replace_with_snapshot(snapshot)?)
    }

    pub fn approval_records(&self, id: &ExecutionId) -> Result<Vec<ApprovalRecord>, RuntimeError> {
        Ok(self.store.approval_records(id)?)
    }

    pub fn execution_process_records(
        &self,
        id: &ExecutionId,
    ) -> Result<Vec<ProcessAuditRecord>, RuntimeError> {
        Ok(self.store.process_records(id)?)
    }

    pub fn list_process_records(&self) -> Result<Vec<ProcessAuditRecord>, RuntimeError> {
        Ok(self.store.list_process_records()?)
    }

    pub fn resolve_approval(
        &self,
        id: &ExecutionId,
        decision: ApprovalDecision,
        reason: Option<String>,
    ) -> Result<Execution, RuntimeError> {
        Ok(self.store.resolve_approval(id, decision, reason)?)
    }

    pub fn list_processes(&self) -> Result<Vec<ManagedProcessSnapshot>, RuntimeError> {
        Ok(self.process_manager.list()?)
    }

    pub fn list_terminals(&self) -> Result<Vec<TerminalInfo>, RuntimeError> {
        Ok(self
            .process_manager
            .list()?
            .into_iter()
            .filter(|process| process.status == ManagedProcessStatus::Running)
            .map(TerminalInfo::from)
            .collect())
    }

    pub fn get_process(&self, id: &ProcessId) -> Result<ManagedProcessSnapshot, RuntimeError> {
        Ok(self.process_manager.get(id)?)
    }

    pub fn process_handle(&self, snapshot: &ManagedProcessSnapshot) -> ManagedProcessHandle<'_> {
        ManagedProcessHandle {
            runtime: self,
            id: snapshot.id.clone(),
            execution_id: snapshot.execution_id.clone(),
        }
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
            &snapshot.execution_id,
            Some("process terminated".to_string()),
        );
        Ok(snapshot)
    }
}

#[derive(Debug, Clone)]
pub struct ExecutionHandle<'a> {
    runtime: &'a AgentExecutionRuntime,
    id: ExecutionId,
}

impl<'a> ExecutionHandle<'a> {
    pub fn id(&self) -> &ExecutionId {
        &self.id
    }

    pub fn get(&self) -> Result<Execution, RuntimeError> {
        self.runtime.get_execution(&self.id)
    }

    pub fn status(&self) -> Result<ExecutionStatus, RuntimeError> {
        Ok(self.get()?.status)
    }

    pub fn events(&self) -> Result<Vec<RuntimeEvent>, RuntimeError> {
        self.runtime.execution_events(&self.id)
    }

    pub fn approval_records(&self) -> Result<Vec<ApprovalRecord>, RuntimeError> {
        self.runtime.approval_records(&self.id)
    }

    pub fn process_records(&self) -> Result<Vec<ProcessAuditRecord>, RuntimeError> {
        self.runtime.execution_process_records(&self.id)
    }

    pub fn approve(&self, reason: Option<String>) -> Result<Execution, RuntimeError> {
        self.runtime
            .resolve_approval(&self.id, ApprovalDecision::Approved, reason)
    }

    pub fn deny(&self, reason: Option<String>) -> Result<Execution, RuntimeError> {
        self.runtime
            .resolve_approval(&self.id, ApprovalDecision::Denied, reason)
    }
}

#[derive(Debug, Clone)]
pub struct CommandExecution<'a> {
    pub execution: Execution,
    pub assessment: PolicyAssessment,
    pub runtime: Option<aer_execution_orchestrator::RuntimeExecution>,
    handle: ExecutionHandle<'a>,
}

impl<'a> CommandExecution<'a> {
    fn new(runtime: &'a AgentExecutionRuntime, submission: ExecutionSubmission) -> Self {
        let handle = runtime.execution_handle(submission.execution.id.clone());
        Self {
            execution: submission.execution,
            assessment: submission.assessment,
            runtime: submission.runtime,
            handle,
        }
    }

    pub fn handle(&self) -> ExecutionHandle<'a> {
        self.handle.clone()
    }
}

#[derive(Debug, Clone)]
pub struct ManagedProcessExecution<'a> {
    pub execution: Execution,
    pub assessment: PolicyAssessment,
    pub process: Option<ManagedProcessHandle<'a>>,
    handle: ExecutionHandle<'a>,
}

impl<'a> ManagedProcessExecution<'a> {
    fn new(runtime: &'a AgentExecutionRuntime, submission: ManagedSpawnSubmission) -> Self {
        let handle = runtime.execution_handle(submission.execution.id.clone());
        let process = submission
            .process
            .as_ref()
            .map(|snapshot| runtime.process_handle(snapshot));
        Self {
            execution: submission.execution,
            assessment: submission.assessment,
            process,
            handle,
        }
    }

    pub fn handle(&self) -> ExecutionHandle<'a> {
        self.handle.clone()
    }
}

#[derive(Debug, Clone)]
pub struct ManagedProcessHandle<'a> {
    runtime: &'a AgentExecutionRuntime,
    id: ProcessId,
    execution_id: ExecutionId,
}

impl<'a> ManagedProcessHandle<'a> {
    pub fn id(&self) -> &ProcessId {
        &self.id
    }

    pub fn execution_id(&self) -> &ExecutionId {
        &self.execution_id
    }

    pub fn execution(&self) -> ExecutionHandle<'a> {
        self.runtime.execution_handle(self.execution_id.clone())
    }

    pub fn snapshot(&self) -> Result<ManagedProcessSnapshot, RuntimeError> {
        self.runtime.get_process(&self.id)
    }

    pub fn status(&self) -> Result<ManagedProcessStatus, RuntimeError> {
        Ok(self.snapshot()?.status)
    }

    pub fn read_output(&self) -> Result<ManagedProcessOutput, RuntimeError> {
        self.runtime.read_process_output(&self.id)
    }

    pub fn write_stdin(&self, bytes: Vec<u8>) -> Result<(), RuntimeError> {
        self.runtime.write_stdin(&self.id, bytes)
    }

    pub fn close_stdin(&self) -> Result<(), RuntimeError> {
        self.runtime.close_stdin(&self.id)
    }

    pub fn resize(&self, size: TerminalSize) -> Result<(), RuntimeError> {
        self.runtime.resize(&self.id, size)
    }

    pub fn interrupt(&self) -> Result<ManagedProcessSnapshot, RuntimeError> {
        self.runtime.interrupt_process(&self.id)
    }

    pub fn terminate(&self) -> Result<ManagedProcessSnapshot, RuntimeError> {
        self.runtime.terminate_process(&self.id)
    }
}

fn process_event_sink(
    store: InMemoryExecutionStore,
) -> Arc<dyn Fn(ManagedProcessEvent) + Send + Sync + 'static> {
    Arc::new(move |event| match event.payload {
        ManagedProcessEventPayload::OutputDelta { stream, text } => {
            let _ = store.record_output_delta(&event.execution_id, event.process_id, stream, text);
        }
        ManagedProcessEventPayload::ProcessState { state } => {
            let _ = store.record_process_state(&event.execution_id, event.process_id, state);
        }
        ManagedProcessEventPayload::Exited { exit_code } => {
            let _ = store.finish_running_process(&event.execution_id, event.process_id, exit_code);
        }
    })
}

#[derive(Debug, Clone)]
pub struct CommandExecutionRequest {
    pub command: CommandRequest,
    pub permission_snapshot: PermissionProfileSnapshot,
    pub approval_mode: ApprovalMode,
}

impl CommandExecutionRequest {
    pub fn new(command: CommandRequest, permission_snapshot: PermissionProfileSnapshot) -> Self {
        Self {
            command,
            permission_snapshot,
            approval_mode: ApprovalMode::OnRequest,
        }
    }

    pub fn with_approval_mode(mut self, approval_mode: ApprovalMode) -> Self {
        self.approval_mode = approval_mode;
        self
    }
}

impl From<CommandExecutionRequest> for ExecutionRequest {
    fn from(value: CommandExecutionRequest) -> Self {
        Self {
            command: value.command,
            permission_snapshot: value.permission_snapshot,
            approval_mode: value.approval_mode,
            sandbox_permissions: SandboxPermissions::UseDefault,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ManagedSpawnRequest {
    pub command: CommandRequest,
    pub permission_snapshot: PermissionProfileSnapshot,
    pub approval_mode: ApprovalMode,
    pub options: ManagedProcessOptions,
}

impl ManagedSpawnRequest {
    pub fn new(command: CommandRequest, permission_snapshot: PermissionProfileSnapshot) -> Self {
        Self {
            command,
            permission_snapshot,
            approval_mode: ApprovalMode::OnRequest,
            options: ManagedProcessOptions::default(),
        }
    }

    pub fn with_options(mut self, options: ManagedProcessOptions) -> Self {
        self.options = options;
        self
    }

    pub fn with_approval_mode(mut self, approval_mode: ApprovalMode) -> Self {
        self.approval_mode = approval_mode;
        self
    }
}

#[derive(Debug, Clone)]
pub struct ManagedSpawnSubmission {
    pub execution: Execution,
    pub assessment: PolicyAssessment,
    pub process: Option<ManagedProcessSnapshot>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct TerminalInfo {
    pub process_id: ProcessId,
    pub execution_id: ExecutionId,
    pub argv: Vec<String>,
    pub cwd: AbsolutePathBuf,
    pub mode: ManagedProcessMode,
    pub status: ManagedProcessStatus,
}

impl From<ManagedProcessSnapshot> for TerminalInfo {
    fn from(snapshot: ManagedProcessSnapshot) -> Self {
        Self {
            process_id: snapshot.id,
            execution_id: snapshot.execution_id,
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
    Orchestrator(#[from] ExecutionOrchestratorError),
    #[error(transparent)]
    Process(#[from] LocalProcessRuntimeError),
    #[error(transparent)]
    Store(#[from] ExecutionError),
}

pub mod prelude {
    pub use aer_events::ApprovalDecision;
    pub use aer_events::ExecutionId;
    pub use aer_events::ProcessId;
    pub use aer_events::RuntimeEvent;
    pub use aer_exec_policy::ApprovalMode;
    pub use aer_exec_policy::PolicyAssessment;
    pub use aer_exec_policy::PolicyAssessmentDecision;
    pub use aer_execution::ApprovalRecord;
    pub use aer_execution::CommandRequest;
    pub use aer_execution::Execution;
    pub use aer_execution::ExecutionAuditTrail;
    pub use aer_execution::ExecutionStatus;
    pub use aer_execution::ExecutionStoreSnapshot;
    pub use aer_execution::InMemoryExecutionStore;
    pub use aer_execution::PermissionProfileSnapshot;
    pub use aer_execution::ProcessAuditRecord;
    pub use aer_execution_orchestrator::ExecutionOrchestrator;
    pub use aer_execution_orchestrator::ExecutionSubmission;
    pub use aer_execution_orchestrator::NoopRuntime;
    pub use aer_execution_orchestrator::RuntimeExecution;
    pub use aer_process_runtime::LocalProcessManager;
    pub use aer_process_runtime::LocalProcessRuntime;
    pub use aer_process_runtime::LocalProcessRuntimeConfig;
    pub use aer_process_runtime::ManagedProcessEvent;
    pub use aer_process_runtime::ManagedProcessEventPayload;
    pub use aer_process_runtime::ManagedProcessMode;
    pub use aer_process_runtime::ManagedProcessOptions;
    pub use aer_process_runtime::ManagedProcessOutput;
    pub use aer_process_runtime::ManagedProcessSnapshot;
    pub use aer_process_runtime::ManagedProcessStatus;
    pub use aer_process_runtime::ProcessSignal;
    pub use aer_process_runtime::TerminalSize;

    pub use crate::AgentExecutionRuntime;
    pub use crate::CommandExecution;
    pub use crate::CommandExecutionRequest;
    pub use crate::ExecutionHandle;
    pub use crate::ManagedProcessExecution;
    pub use crate::ManagedProcessHandle;
    pub use crate::ManagedSpawnRequest;
    pub use crate::ManagedSpawnSubmission;
    pub use crate::RuntimeConfig;
    pub use crate::RuntimeError;
    pub use crate::TerminalInfo;
}

#[cfg(test)]
mod tests {
    use super::*;
    use aer_events::RuntimeEventPayload;
    use aer_execution::ExecutionMode;
    use aer_execution::ExecutionStatus;
    use aer_process_runtime::ManagedProcessMode;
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
        let submission = runtime.exec_command(
            CommandExecutionRequest::new(
                command(
                    &["/bin/sh", "-c", "printf runtime-facade"],
                    ExecutionMode::NonInteractive,
                )?,
                PermissionProfileSnapshot::read_only(),
            )
            .with_approval_mode(ApprovalMode::Never),
        )?;

        assert_eq!(submission.execution.status, ExecutionStatus::Completed);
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
    fn command_execution_handle_reads_status_and_events() -> Result<(), RuntimeError> {
        let runtime = AgentExecutionRuntime::default_local()?;
        let command = runtime.exec_command_handle(
            CommandExecutionRequest::new(
                command(
                    &["/bin/sh", "-c", "printf handle-command"],
                    ExecutionMode::NonInteractive,
                )?,
                PermissionProfileSnapshot::read_only(),
            )
            .with_approval_mode(ApprovalMode::Never),
        )?;
        let handle = command.handle();

        assert_eq!(handle.id(), &command.execution.id);
        assert_eq!(handle.status()?, ExecutionStatus::Completed);
        assert_eq!(
            command
                .runtime
                .as_ref()
                .map(|runtime| runtime.stdout.as_str()),
            Some("handle-command")
        );
        assert!(
            handle
                .events()?
                .iter()
                .any(|event| matches!(event.payload, RuntimeEventPayload::End { .. }))
        );
        Ok(())
    }

    #[test]
    fn managed_process_handle_reads_output_and_execution_records() -> Result<(), RuntimeError> {
        let runtime = AgentExecutionRuntime::default_local()?;
        let spawned = runtime.spawn_process_handle(
            ManagedSpawnRequest::new(
                command(&["/bin/cat"], ExecutionMode::NonInteractive)?,
                PermissionProfileSnapshot::read_only(),
            )
            .with_approval_mode(ApprovalMode::Never),
        )?;
        let process = spawned
            .process
            .clone()
            .expect("process handle is available");

        process.write_stdin(b"handle-process\n".to_vec())?;
        process.close_stdin()?;

        let mut output = String::new();
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(50));
            output = process.read_output()?.stdout;
            if output.contains("handle-process") {
                break;
            }
        }

        assert!(output.contains("handle-process"));
        assert_eq!(process.execution_id(), spawned.handle().id());
        assert_eq!(process.execution().status()?, ExecutionStatus::Completed);
        assert_eq!(process.execution().process_records()?.len(), 1);
        Ok(())
    }

    #[test]
    fn runtime_manages_pty_process() -> Result<(), RuntimeError> {
        let runtime = AgentExecutionRuntime::default_local()?;
        let submission = runtime.spawn_process(
            ManagedSpawnRequest::new(
                command(&["/bin/sh"], ExecutionMode::Interactive)?,
                PermissionProfileSnapshot::read_only(),
            )
            .with_approval_mode(ApprovalMode::Never)
            .with_options(ManagedProcessOptions {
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
    fn runtime_records_process_output_events() -> Result<(), RuntimeError> {
        let runtime = AgentExecutionRuntime::default_local()?;
        let submission = runtime.spawn_process(
            ManagedSpawnRequest::new(
                command(
                    &["/bin/sh", "-c", "printf event-facade"],
                    ExecutionMode::NonInteractive,
                )?,
                PermissionProfileSnapshot::read_only(),
            )
            .with_approval_mode(ApprovalMode::Never),
        )?;
        let execution_id = submission.execution.id;

        let mut events = Vec::new();
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(50));
            events = runtime.execution_events(&execution_id)?;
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
            ManagedSpawnRequest::new(
                command(
                    &["/bin/sh", "-c", "printf audit-record"],
                    ExecutionMode::NonInteractive,
                )?,
                PermissionProfileSnapshot::read_only(),
            )
            .with_approval_mode(ApprovalMode::Never),
        )?;
        let execution_id = submission.execution.id;

        let mut records = Vec::new();
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(50));
            records = runtime.execution_process_records(&execution_id)?;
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
    fn runtime_interrupts_managed_process() -> Result<(), RuntimeError> {
        let runtime = AgentExecutionRuntime::default_local()?;
        let submission = runtime.spawn_process(
            ManagedSpawnRequest::new(
                command(
                    &["/bin/sh", "-c", "while true; do sleep 1; done"],
                    ExecutionMode::NonInteractive,
                )?,
                PermissionProfileSnapshot::read_only(),
            )
            .with_approval_mode(ApprovalMode::Never),
        )?;
        let process = submission.process.expect("process starts");
        let execution_id = submission.execution.id;

        runtime.interrupt_process(&process.id)?;

        let mut events = Vec::new();
        for _ in 0..50 {
            std::thread::sleep(Duration::from_millis(50));
            events = runtime.execution_events(&execution_id)?;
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
    fn runtime_lists_running_terminals() -> Result<(), RuntimeError> {
        let runtime = AgentExecutionRuntime::default_local()?;
        assert!(runtime.list_terminals()?.is_empty());
        let submission = runtime.spawn_process(
            ManagedSpawnRequest::new(
                command(&["/bin/cat"], ExecutionMode::Interactive)?,
                PermissionProfileSnapshot::read_only(),
            )
            .with_approval_mode(ApprovalMode::Never),
        )?;
        let process = submission.process.expect("process starts");

        let terminals = runtime.list_terminals()?;
        assert_eq!(terminals.len(), 1);
        assert_eq!(terminals[0].process_id, process.id);
        assert_eq!(terminals[0].execution_id, submission.execution.id);
        assert_eq!(terminals[0].argv, ["/bin/cat"]);

        runtime.terminate_process(&process.id)?;
        assert!(runtime.list_terminals()?.is_empty());
        Ok(())
    }

    #[test]
    fn runtime_marks_execution_failed_when_process_spawn_fails() -> Result<(), RuntimeError> {
        let runtime = AgentExecutionRuntime::default_local()?;

        let error = runtime
            .spawn_process(
                ManagedSpawnRequest::new(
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
        let executions = runtime.list_executions()?;
        assert_eq!(executions.len(), 1);
        assert_eq!(executions[0].status, ExecutionStatus::Failed);
        let events = runtime.execution_events(&executions[0].id)?;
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
        let submission = runtime.exec_command(
            CommandExecutionRequest::new(
                command(&["/bin/echo", "approval"], ExecutionMode::NonInteractive)?,
                PermissionProfileSnapshot::read_only(),
            )
            .with_approval_mode(ApprovalMode::OnRequest),
        )?;

        assert_eq!(
            submission.execution.status,
            ExecutionStatus::AwaitingApproval
        );
        let approved = runtime.resolve_approval(
            &submission.execution.id,
            ApprovalDecision::Approved,
            Some("allowed for test".to_string()),
        )?;

        assert_eq!(approved.status, ExecutionStatus::Approved);
        let records = runtime.approval_records(&submission.execution.id)?;
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].decision, ApprovalDecision::Approved);
        let events = runtime.execution_events(&submission.execution.id)?;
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
        let submission = runtime.exec_command(
            CommandExecutionRequest::new(
                command(
                    &["/bin/echo", "approved-run"],
                    ExecutionMode::NonInteractive,
                )?,
                PermissionProfileSnapshot::read_only(),
            )
            .with_approval_mode(ApprovalMode::OnRequest),
        )?;
        runtime.resolve_approval(
            &submission.execution.id,
            ApprovalDecision::Approved,
            Some("approved for run".to_string()),
        )?;

        let completed = runtime.run_approved_command(&submission.execution.id)?;

        assert_eq!(completed.execution.status, ExecutionStatus::Completed);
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
    fn runtime_exports_and_replaces_execution_store_snapshot() -> Result<(), RuntimeError> {
        let runtime = AgentExecutionRuntime::default_local()?;
        let submission = runtime.exec_command(
            CommandExecutionRequest::new(
                command(
                    &["/bin/sh", "-c", "printf snapshot-facade"],
                    ExecutionMode::NonInteractive,
                )?,
                PermissionProfileSnapshot::read_only(),
            )
            .with_approval_mode(ApprovalMode::Never),
        )?;
        let snapshot = runtime.execution_store_snapshot()?;

        let restored = AgentExecutionRuntime::default_local()?;
        restored.replace_execution_store_snapshot(snapshot)?;

        let execution = restored.get_execution(&submission.execution.id)?;
        let events = restored.execution_events(&submission.execution.id)?;
        assert_eq!(execution.status, ExecutionStatus::Completed);
        assert!(
            events
                .iter()
                .any(|event| matches!(event.payload, RuntimeEventPayload::End { .. }))
        );
        Ok(())
    }

    #[test]
    fn runtime_runs_approved_process() -> Result<(), Box<dyn std::error::Error>> {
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
            ManagedSpawnRequest::new(
                command(
                    &["/bin/echo", "approved-process"],
                    ExecutionMode::NonInteractive,
                )?,
                PermissionProfileSnapshot::read_only(),
            )
            .with_approval_mode(ApprovalMode::OnRequest),
        )?;
        assert!(submission.process.is_none());
        runtime.resolve_approval(
            &submission.execution.id,
            ApprovalDecision::Approved,
            Some("approved for process run".to_string()),
        )?;

        let started = runtime
            .run_approved_process(&submission.execution.id, ManagedProcessOptions::default())?;
        let process = started.process.expect("approved process starts");

        let mut output = String::new();
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(50));
            output = runtime.read_process_output(&process.id)?.stdout;
            if output.contains("approved-process") {
                break;
            }
        }

        assert!(output.contains("approved-process"));
        Ok(())
    }
}
