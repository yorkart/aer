use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

use aer_events::OutputStream;
use aer_events::ProcessId;
use aer_exec_policy::PolicyAssessment;
use aer_execution_orchestrator::ExecutionRuntime;
use aer_execution_orchestrator::RuntimeExecution;
use aer_work_order::CommandRequest;
use aer_work_order::PermissionProfileSnapshot;
use aer_work_order::WorkOrder;
use aer_work_order::WorkOrderId;
use codex_network_proxy::NetworkProxy;
use codex_protocol::config_types::WindowsSandboxLevel;
use codex_protocol::models::SandboxPermissions;
use codex_sandboxing::SandboxCommand;
use codex_sandboxing::SandboxManager;
use codex_sandboxing::SandboxTransformError;
use codex_sandboxing::SandboxTransformRequest;
use codex_sandboxing::SandboxType;
use codex_sandboxing::SandboxablePreference;
use codex_utils_absolute_path::AbsolutePathBuf;
use codex_utils_path_uri::PathUri;
use codex_utils_pty::DEFAULT_OUTPUT_BYTES_CAP;
use codex_utils_pty::ProcessHandle;
pub use codex_utils_pty::ProcessSignal;
use codex_utils_pty::SpawnedProcess;
pub use codex_utils_pty::TerminalSize;
use codex_utils_pty::spawn_pipe_process;
use codex_utils_pty::spawn_pipe_process_no_stdin;
use codex_utils_pty::spawn_pty_process;
use serde::Deserialize;
use serde::Serialize;
use thiserror::Error;
use tokio::sync::mpsc;
use tokio::task::JoinError;

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct LocalProcessRuntimeConfig {
    pub timeout_ms: u64,
    pub output_bytes_cap: usize,
    pub inherit_parent_env: bool,
    pub sandbox: LocalProcessSandboxConfig,
}

impl Default for LocalProcessRuntimeConfig {
    fn default() -> Self {
        Self {
            timeout_ms: 30_000,
            output_bytes_cap: DEFAULT_OUTPUT_BYTES_CAP,
            inherit_parent_env: true,
            sandbox: LocalProcessSandboxConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct LocalProcessSandboxConfig {
    pub enabled: bool,
    pub codex_linux_sandbox_exe: Option<AbsolutePathBuf>,
    pub use_legacy_landlock: bool,
    pub windows_sandbox_level: WindowsSandboxLevel,
    pub windows_sandbox_private_desktop: bool,
}

impl Default for LocalProcessSandboxConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            codex_linux_sandbox_exe: None,
            use_legacy_landlock: false,
            windows_sandbox_level: WindowsSandboxLevel::Disabled,
            windows_sandbox_private_desktop: false,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct LocalProcessRuntime {
    config: LocalProcessRuntimeConfig,
    network_proxy: Option<Arc<NetworkProxy>>,
}

impl LocalProcessRuntime {
    pub fn new(config: LocalProcessRuntimeConfig) -> Self {
        Self::new_with_network_proxy(config, None)
    }

    pub fn new_with_network_proxy(
        config: LocalProcessRuntimeConfig,
        network_proxy: Option<Arc<NetworkProxy>>,
    ) -> Self {
        Self {
            config,
            network_proxy,
        }
    }

    pub fn network_proxy(&self) -> Option<&Arc<NetworkProxy>> {
        self.network_proxy.as_ref()
    }

    pub fn config(&self) -> &LocalProcessRuntimeConfig {
        &self.config
    }

    async fn execute_async(
        config: LocalProcessRuntimeConfig,
        network_proxy: Option<Arc<NetworkProxy>>,
        work_order: WorkOrder,
        assessment: PolicyAssessment,
        sandbox_permissions: SandboxPermissions,
    ) -> Result<RuntimeExecution, LocalProcessRuntimeError> {
        let launch = prepare_launch(
            &config,
            &work_order.request,
            &work_order.permission_snapshot,
            &assessment,
            sandbox_permissions,
            network_proxy.as_deref(),
        )?;
        let spawned = spawn_pipe_process_no_stdin(
            &launch.program,
            &launch.args,
            launch.cwd.as_path(),
            &launch.env,
            &launch.arg0,
        )
        .await
        .map_err(|source| LocalProcessRuntimeError::Spawn {
            message: source.to_string(),
        })?;
        let session = spawned.session;
        let stdout_task = tokio::spawn(collect_stream(spawned.stdout_rx, config.output_bytes_cap));
        let stderr_task = tokio::spawn(collect_stream(spawned.stderr_rx, config.output_bytes_cap));

        let exit_code =
            match tokio::time::timeout(Duration::from_millis(config.timeout_ms), spawned.exit_rx)
                .await
            {
                Ok(Ok(exit_code)) => exit_code,
                Ok(Err(_closed)) => -1,
                Err(_elapsed) => {
                    session.terminate();
                    let stdout = join_output(stdout_task).await?;
                    let stderr = join_output(stderr_task).await?;
                    return Ok(RuntimeExecution {
                        exit_code: 124,
                        message: Some(format!("process timed out after {} ms", config.timeout_ms)),
                        stdout: stdout.text,
                        stderr: stderr.text,
                        output_truncated: stdout.truncated || stderr.truncated,
                    });
                }
            };

        let stdout = join_output(stdout_task).await?;
        let stderr = join_output(stderr_task).await?;
        Ok(RuntimeExecution {
            exit_code,
            message: None,
            stdout: stdout.text,
            stderr: stderr.text,
            output_truncated: stdout.truncated || stderr.truncated,
        })
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ManagedProcessEvent {
    pub process_id: ProcessId,
    pub work_order_id: WorkOrderId,
    pub payload: ManagedProcessEventPayload,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ManagedProcessEventPayload {
    OutputDelta { stream: OutputStream, text: String },
    ProcessState { state: String },
    Exited { exit_code: i32 },
}

pub type ManagedProcessEventSink = Arc<dyn Fn(ManagedProcessEvent) + Send + Sync + 'static>;

#[derive(Clone)]
pub struct LocalProcessManager {
    config: LocalProcessRuntimeConfig,
    network_proxy: Option<Arc<NetworkProxy>>,
    state: Arc<Mutex<ProcessManagerState>>,
    runtime: Arc<tokio::runtime::Runtime>,
    event_sink: Option<ManagedProcessEventSink>,
}

impl fmt::Debug for LocalProcessManager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LocalProcessManager")
            .field("config", &self.config)
            .field("has_network_proxy", &self.network_proxy.is_some())
            .field("state", &self.state)
            .field("has_event_sink", &self.event_sink.is_some())
            .finish_non_exhaustive()
    }
}

impl LocalProcessManager {
    pub fn new(config: LocalProcessRuntimeConfig) -> Result<Self, LocalProcessRuntimeError> {
        Self::new_with_event_sink(config, None)
    }

    pub fn new_with_event_sink(
        config: LocalProcessRuntimeConfig,
        event_sink: Option<ManagedProcessEventSink>,
    ) -> Result<Self, LocalProcessRuntimeError> {
        Self::new_with_event_sink_and_network_proxy(config, event_sink, None)
    }

    pub fn new_with_event_sink_and_network_proxy(
        config: LocalProcessRuntimeConfig,
        event_sink: Option<ManagedProcessEventSink>,
        network_proxy: Option<Arc<NetworkProxy>>,
    ) -> Result<Self, LocalProcessRuntimeError> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(LocalProcessRuntimeError::CreateRuntime)?;
        Ok(Self {
            config,
            network_proxy,
            state: Arc::new(Mutex::new(ProcessManagerState::default())),
            runtime: Arc::new(runtime),
            event_sink,
        })
    }

    pub fn spawn_background(
        &self,
        request: &CommandRequest,
        work_order_id: WorkOrderId,
    ) -> Result<ManagedProcessSnapshot, LocalProcessRuntimeError> {
        self.spawn_background_with_options(
            request,
            work_order_id,
            SpawnBackgroundOptions::default(),
        )
    }

    pub fn spawn_background_with_options(
        &self,
        request: &CommandRequest,
        work_order_id: WorkOrderId,
        options: SpawnBackgroundOptions,
    ) -> Result<ManagedProcessSnapshot, LocalProcessRuntimeError> {
        let assessment = PolicyAssessment {
            decision: aer_exec_policy::PolicyAssessmentDecision::Allow,
            reason: None,
            evaluated_commands: vec![request.argv.clone()],
            used_complex_parsing: false,
            bypass_sandbox: true,
        };
        let permission_snapshot = PermissionProfileSnapshot::read_only();
        self.spawn_background_prepared(
            request,
            &permission_snapshot,
            &assessment,
            SandboxPermissions::RequireEscalated,
            work_order_id,
            options,
        )
    }

    pub fn spawn_background_work_order(
        &self,
        work_order: &WorkOrder,
        assessment: &PolicyAssessment,
        sandbox_permissions: SandboxPermissions,
        options: SpawnBackgroundOptions,
    ) -> Result<ManagedProcessSnapshot, LocalProcessRuntimeError> {
        self.spawn_background_prepared(
            &work_order.request,
            &work_order.permission_snapshot,
            assessment,
            sandbox_permissions,
            work_order.id.clone(),
            options,
        )
    }

    fn spawn_background_prepared(
        &self,
        request: &CommandRequest,
        permission_snapshot: &PermissionProfileSnapshot,
        assessment: &PolicyAssessment,
        sandbox_permissions: SandboxPermissions,
        work_order_id: WorkOrderId,
        options: SpawnBackgroundOptions,
    ) -> Result<ManagedProcessSnapshot, LocalProcessRuntimeError> {
        let config = self.config.clone();
        let network_proxy = self.network_proxy.clone();
        let request = request.clone();
        let permission_snapshot = permission_snapshot.clone();
        let assessment = assessment.clone();
        let state = Arc::clone(&self.state);
        let runtime = Arc::clone(&self.runtime);
        let event_sink = self.event_sink.clone();

        runtime.block_on(async move {
            let launch = prepare_launch(
                &config,
                &request,
                &permission_snapshot,
                &assessment,
                sandbox_permissions,
                network_proxy.as_deref(),
            )?;
            let spawned = match options.mode {
                ManagedProcessMode::Pipe => {
                    spawn_pipe_process(
                        &launch.program,
                        &launch.args,
                        launch.cwd.as_path(),
                        &launch.env,
                        &launch.arg0,
                    )
                    .await
                }
                ManagedProcessMode::Pty => {
                    spawn_pty_process(
                        &launch.program,
                        &launch.args,
                        launch.cwd.as_path(),
                        &launch.env,
                        &launch.arg0,
                        options.terminal_size,
                    )
                    .await
                }
            }
            .map_err(|source| LocalProcessRuntimeError::Spawn {
                message: source.to_string(),
            })?;
            let SpawnedProcess {
                session,
                stdout_rx,
                stderr_rx,
                exit_rx,
            } = spawned;

            let mut guard = state
                .lock()
                .map_err(|_| LocalProcessRuntimeError::ProcessStorePoisoned)?;
            guard.next_process += 1;
            let process_id = ProcessId(format!("proc-{}", guard.next_process));
            let record = ManagedProcessRecord::new(
                process_id.clone(),
                work_order_id,
                request,
                session,
                options.mode,
                config.output_bytes_cap,
            );
            let snapshot = record.snapshot();
            guard.processes.insert(process_id.0.clone(), record);
            drop(guard);

            spawn_background_watchers(
                tokio::runtime::Handle::current(),
                Arc::clone(&state),
                process_id,
                stdout_rx,
                stderr_rx,
                exit_rx,
                event_sink,
            );
            Ok(snapshot)
        })
    }

    pub fn list(&self) -> Result<Vec<ManagedProcessSnapshot>, LocalProcessRuntimeError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| LocalProcessRuntimeError::ProcessStorePoisoned)?;
        Ok(guard
            .processes
            .values()
            .map(ManagedProcessRecord::snapshot)
            .collect())
    }

    pub fn get(
        &self,
        process_id: &ProcessId,
    ) -> Result<ManagedProcessSnapshot, LocalProcessRuntimeError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| LocalProcessRuntimeError::ProcessStorePoisoned)?;
        guard
            .processes
            .get(&process_id.0)
            .map(ManagedProcessRecord::snapshot)
            .ok_or_else(|| LocalProcessRuntimeError::UnknownProcess(process_id.0.clone()))
    }

    pub fn read_output(
        &self,
        process_id: &ProcessId,
    ) -> Result<ManagedProcessOutput, LocalProcessRuntimeError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| LocalProcessRuntimeError::ProcessStorePoisoned)?;
        guard
            .processes
            .get(&process_id.0)
            .map(ManagedProcessRecord::output)
            .ok_or_else(|| LocalProcessRuntimeError::UnknownProcess(process_id.0.clone()))
    }

    pub fn write_stdin(
        &self,
        process_id: &ProcessId,
        bytes: Vec<u8>,
    ) -> Result<(), LocalProcessRuntimeError> {
        let sender = {
            let guard = self
                .state
                .lock()
                .map_err(|_| LocalProcessRuntimeError::ProcessStorePoisoned)?;
            let record = guard
                .processes
                .get(&process_id.0)
                .ok_or_else(|| LocalProcessRuntimeError::UnknownProcess(process_id.0.clone()))?;
            if record.status != ManagedProcessStatus::Running {
                return Err(LocalProcessRuntimeError::ProcessNotRunning(
                    process_id.0.clone(),
                ));
            }
            record.handle.writer_sender()
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(LocalProcessRuntimeError::CreateRuntime)?;
        runtime
            .block_on(sender.send(bytes))
            .map_err(|_| LocalProcessRuntimeError::WriteStdin(process_id.0.clone()))
    }

    pub fn close_stdin(&self, process_id: &ProcessId) -> Result<(), LocalProcessRuntimeError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| LocalProcessRuntimeError::ProcessStorePoisoned)?;
        let record = guard
            .processes
            .get(&process_id.0)
            .ok_or_else(|| LocalProcessRuntimeError::UnknownProcess(process_id.0.clone()))?;
        record.handle.close_stdin();
        Ok(())
    }

    pub fn resize(
        &self,
        process_id: &ProcessId,
        size: TerminalSize,
    ) -> Result<(), LocalProcessRuntimeError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| LocalProcessRuntimeError::ProcessStorePoisoned)?;
        let record = guard
            .processes
            .get(&process_id.0)
            .ok_or_else(|| LocalProcessRuntimeError::UnknownProcess(process_id.0.clone()))?;
        if record.mode != ManagedProcessMode::Pty {
            return Err(LocalProcessRuntimeError::NotPty(process_id.0.clone()));
        }
        record
            .handle
            .resize(size)
            .map_err(|source| LocalProcessRuntimeError::Resize {
                process_id: process_id.0.clone(),
                message: source.to_string(),
            })
    }

    pub fn terminate(
        &self,
        process_id: &ProcessId,
    ) -> Result<ManagedProcessSnapshot, LocalProcessRuntimeError> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| LocalProcessRuntimeError::ProcessStorePoisoned)?;
        let record = guard
            .processes
            .get_mut(&process_id.0)
            .ok_or_else(|| LocalProcessRuntimeError::UnknownProcess(process_id.0.clone()))?;
        record.handle.terminate();
        record.status = ManagedProcessStatus::Terminated;
        record.exit_code = record.exit_code.or(Some(130));
        let snapshot = record.snapshot();
        let event = self.event_sink.as_ref().map(|sink| {
            let event = ManagedProcessEvent {
                process_id: snapshot.id.clone(),
                work_order_id: snapshot.work_order_id.clone(),
                payload: ManagedProcessEventPayload::ProcessState {
                    state: "terminated".to_string(),
                },
            };
            (Arc::clone(sink), event)
        });
        drop(guard);
        if let Some((sink, event)) = event {
            sink(event);
        }
        Ok(snapshot)
    }

    pub fn interrupt(
        &self,
        process_id: &ProcessId,
    ) -> Result<ManagedProcessSnapshot, LocalProcessRuntimeError> {
        let (snapshot, event) = {
            let guard = self
                .state
                .lock()
                .map_err(|_| LocalProcessRuntimeError::ProcessStorePoisoned)?;
            let record = guard
                .processes
                .get(&process_id.0)
                .ok_or_else(|| LocalProcessRuntimeError::UnknownProcess(process_id.0.clone()))?;
            if record.status != ManagedProcessStatus::Running {
                return Err(LocalProcessRuntimeError::ProcessNotRunning(
                    process_id.0.clone(),
                ));
            }
            record
                .handle
                .signal(ProcessSignal::Interrupt)
                .map_err(|source| LocalProcessRuntimeError::Signal {
                    process_id: process_id.0.clone(),
                    signal: "interrupt",
                    message: source.to_string(),
                })?;
            let snapshot = record.snapshot();
            let event = self.event_sink.as_ref().map(|sink| {
                let event = ManagedProcessEvent {
                    process_id: snapshot.id.clone(),
                    work_order_id: snapshot.work_order_id.clone(),
                    payload: ManagedProcessEventPayload::ProcessState {
                        state: "interrupted".to_string(),
                    },
                };
                (Arc::clone(sink), event)
            });
            (snapshot, event)
        };
        if let Some((sink, event)) = event {
            sink(event);
        }
        Ok(snapshot)
    }
}

#[derive(Debug, Default)]
struct ProcessManagerState {
    next_process: u64,
    processes: HashMap<String, ManagedProcessRecord>,
}

#[derive(Debug)]
struct ManagedProcessRecord {
    id: ProcessId,
    work_order_id: WorkOrderId,
    command: CommandRequest,
    handle: ProcessHandle,
    mode: ManagedProcessMode,
    status: ManagedProcessStatus,
    exit_code: Option<i32>,
    output_cap: usize,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    stdout_truncated: bool,
    stderr_truncated: bool,
}

impl ManagedProcessRecord {
    fn new(
        id: ProcessId,
        work_order_id: WorkOrderId,
        command: CommandRequest,
        handle: ProcessHandle,
        mode: ManagedProcessMode,
        output_cap: usize,
    ) -> Self {
        Self {
            id,
            work_order_id,
            command,
            handle,
            mode,
            status: ManagedProcessStatus::Running,
            exit_code: None,
            output_cap,
            stdout: Vec::new(),
            stderr: Vec::new(),
            stdout_truncated: false,
            stderr_truncated: false,
        }
    }

    fn snapshot(&self) -> ManagedProcessSnapshot {
        ManagedProcessSnapshot {
            id: self.id.clone(),
            work_order_id: self.work_order_id.clone(),
            argv: self.command.argv.clone(),
            cwd: self.command.cwd.clone(),
            mode: self.mode,
            status: self.status,
            exit_code: self.exit_code,
            output_truncated: self.stdout_truncated || self.stderr_truncated,
        }
    }

    fn output(&self) -> ManagedProcessOutput {
        ManagedProcessOutput {
            stdout: String::from_utf8_lossy(&self.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&self.stderr).into_owned(),
            output_truncated: self.stdout_truncated || self.stderr_truncated,
        }
    }

    fn append_output(&mut self, stream: OutputStream, chunk: &[u8]) {
        let (bytes, truncated) = match stream {
            OutputStream::Stdout => (&mut self.stdout, &mut self.stdout_truncated),
            OutputStream::Stderr => (&mut self.stderr, &mut self.stderr_truncated),
        };
        append_capped(bytes, truncated, chunk, self.output_cap);
    }
}

#[derive(Debug, Clone, Copy, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ManagedProcessMode {
    Pipe,
    Pty,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct SpawnBackgroundOptions {
    pub mode: ManagedProcessMode,
    pub terminal_size: TerminalSize,
}

impl Default for SpawnBackgroundOptions {
    fn default() -> Self {
        Self {
            mode: ManagedProcessMode::Pipe,
            terminal_size: TerminalSize::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ManagedProcessStatus {
    Running,
    Exited,
    Terminated,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ManagedProcessSnapshot {
    pub id: ProcessId,
    pub work_order_id: WorkOrderId,
    pub argv: Vec<String>,
    pub cwd: AbsolutePathBuf,
    pub mode: ManagedProcessMode,
    pub status: ManagedProcessStatus,
    pub exit_code: Option<i32>,
    pub output_truncated: bool,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct ManagedProcessOutput {
    pub stdout: String,
    pub stderr: String,
    pub output_truncated: bool,
}

impl ExecutionRuntime for LocalProcessRuntime {
    type Error = LocalProcessRuntimeError;

    fn execute(
        &self,
        work_order: &WorkOrder,
        assessment: &PolicyAssessment,
        sandbox_permissions: SandboxPermissions,
    ) -> Result<RuntimeExecution, Self::Error> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(LocalProcessRuntimeError::CreateRuntime)?;
        runtime.block_on(Self::execute_async(
            self.config.clone(),
            self.network_proxy.clone(),
            work_order.clone(),
            assessment.clone(),
            sandbox_permissions,
        ))
    }
}

#[derive(Debug, Error)]
pub enum LocalProcessRuntimeError {
    #[error("command request argv cannot be empty")]
    MissingProgram,
    #[error("failed to create tokio runtime: {0}")]
    CreateRuntime(std::io::Error),
    #[error("failed to spawn process: {message}")]
    Spawn { message: String },
    #[error("failed to prepare sandboxed process: {0}")]
    SandboxTransform(#[from] SandboxTransformError),
    #[error("failed to join output collection task: {0}")]
    JoinOutput(#[from] JoinError),
    #[error("process store mutex was poisoned")]
    ProcessStorePoisoned,
    #[error("unknown process id: {0}")]
    UnknownProcess(String),
    #[error("process is not running: {0}")]
    ProcessNotRunning(String),
    #[error("failed to write stdin for process: {0}")]
    WriteStdin(String),
    #[error("process is not attached to a PTY: {0}")]
    NotPty(String),
    #[error("failed to resize process {process_id}: {message}")]
    Resize { process_id: String, message: String },
    #[error("failed to send {signal} signal to process {process_id}: {message}")]
    Signal {
        process_id: String,
        signal: &'static str,
        message: String,
    },
}

#[derive(Debug, Clone, Eq, PartialEq)]
struct PreparedLaunch {
    program: String,
    args: Vec<String>,
    cwd: AbsolutePathBuf,
    env: HashMap<String, String>,
    arg0: Option<String>,
    sandbox: SandboxType,
}

#[derive(Debug, Clone, Eq, PartialEq)]
struct CollectedOutput {
    text: String,
    truncated: bool,
}

async fn collect_stream(
    mut rx: mpsc::Receiver<Vec<u8>>,
    output_bytes_cap: usize,
) -> CollectedOutput {
    let mut bytes = Vec::new();
    let mut truncated = false;

    while let Some(chunk) = rx.recv().await {
        if bytes.len() >= output_bytes_cap {
            truncated = true;
            continue;
        }

        let remaining = output_bytes_cap - bytes.len();
        if chunk.len() > remaining {
            bytes.extend_from_slice(&chunk[..remaining]);
            truncated = true;
        } else {
            bytes.extend_from_slice(&chunk);
        }
    }

    CollectedOutput {
        text: String::from_utf8_lossy(&bytes).into_owned(),
        truncated,
    }
}

async fn join_output(
    task: tokio::task::JoinHandle<CollectedOutput>,
) -> Result<CollectedOutput, LocalProcessRuntimeError> {
    task.await.map_err(LocalProcessRuntimeError::JoinOutput)
}

fn build_command_env(
    command_request: &CommandRequest,
    inherit_parent_env: bool,
) -> HashMap<String, String> {
    let mut env = if inherit_parent_env {
        std::env::vars().collect()
    } else {
        HashMap::new()
    };
    env.extend(command_request.env.clone());
    env
}

fn prepare_launch(
    config: &LocalProcessRuntimeConfig,
    request: &CommandRequest,
    permission_snapshot: &PermissionProfileSnapshot,
    assessment: &PolicyAssessment,
    sandbox_permissions: SandboxPermissions,
    network_proxy: Option<&NetworkProxy>,
) -> Result<PreparedLaunch, LocalProcessRuntimeError> {
    let (program, args) = request
        .argv
        .split_first()
        .ok_or(LocalProcessRuntimeError::MissingProgram)?;
    let mut raw = PreparedLaunch {
        program: program.clone(),
        args: args.to_vec(),
        cwd: request.cwd.clone(),
        env: build_command_env(request, config.inherit_parent_env),
        arg0: None,
        sandbox: SandboxType::None,
    };
    if let Some(network_proxy) = network_proxy {
        network_proxy.apply_to_env(&mut raw.env);
    }

    if !config.sandbox.enabled
        || sandbox_permissions.requires_escalated_permissions()
        || assessment.bypass_sandbox
    {
        return Ok(raw);
    }

    let manager = SandboxManager::new();
    let (file_system_policy, network_policy) =
        permission_snapshot.effective.to_runtime_permissions();
    let sandbox = manager.select_initial(
        &file_system_policy,
        network_policy,
        SandboxablePreference::Auto,
        config.sandbox.windows_sandbox_level,
        network_proxy.is_some(),
    );

    if sandbox == SandboxType::None {
        return Ok(raw);
    }

    let cwd_uri = PathUri::from_abs_path(&request.cwd);
    let additional_permissions = if sandbox_permissions.uses_additional_permissions()
        && !permission_snapshot.additional.is_empty()
    {
        Some(permission_snapshot.additional.clone())
    } else {
        None
    };
    let transformed = manager.transform(SandboxTransformRequest {
        command: SandboxCommand {
            program: program.clone().into(),
            args: args.to_vec(),
            cwd: cwd_uri.clone(),
            env: raw.env,
            additional_permissions,
        },
        permissions: &permission_snapshot.effective,
        sandbox,
        enforce_managed_network: network_proxy.is_some(),
        network: network_proxy,
        sandbox_policy_cwd: &cwd_uri,
        codex_linux_sandbox_exe: config
            .sandbox
            .codex_linux_sandbox_exe
            .as_ref()
            .map(AbsolutePathBuf::as_path),
        use_legacy_landlock: config.sandbox.use_legacy_landlock,
        windows_sandbox_level: config.sandbox.windows_sandbox_level,
        windows_sandbox_private_desktop: config.sandbox.windows_sandbox_private_desktop,
    })?;
    let (program, args) = transformed
        .command
        .split_first()
        .ok_or(LocalProcessRuntimeError::MissingProgram)?;

    Ok(PreparedLaunch {
        program: program.clone(),
        args: args.to_vec(),
        cwd: transformed.cwd,
        env: transformed.env,
        arg0: transformed.arg0,
        sandbox: transformed.sandbox,
    })
}

fn append_capped(bytes: &mut Vec<u8>, truncated: &mut bool, chunk: &[u8], cap: usize) {
    if bytes.len() >= cap {
        *truncated = true;
        return;
    }

    let remaining = cap - bytes.len();
    if chunk.len() > remaining {
        bytes.extend_from_slice(&chunk[..remaining]);
        *truncated = true;
    } else {
        bytes.extend_from_slice(chunk);
    }
}

fn spawn_background_watchers(
    handle: tokio::runtime::Handle,
    state: Arc<Mutex<ProcessManagerState>>,
    process_id: ProcessId,
    mut stdout_rx: mpsc::Receiver<Vec<u8>>,
    mut stderr_rx: mpsc::Receiver<Vec<u8>>,
    exit_rx: tokio::sync::oneshot::Receiver<i32>,
    event_sink: Option<ManagedProcessEventSink>,
) {
    let stdout_state = Arc::clone(&state);
    let stdout_process_id = process_id.clone();
    let stdout_sink = event_sink.clone();
    handle.spawn(async move {
        while let Some(chunk) = stdout_rx.recv().await {
            append_process_output(
                &stdout_state,
                &stdout_process_id,
                OutputStream::Stdout,
                &chunk,
            );
            emit_output_event(
                &stdout_state,
                &stdout_process_id,
                OutputStream::Stdout,
                &chunk,
                &stdout_sink,
            );
        }
    });

    let stderr_state = Arc::clone(&state);
    let stderr_process_id = process_id.clone();
    let stderr_sink = event_sink.clone();
    handle.spawn(async move {
        while let Some(chunk) = stderr_rx.recv().await {
            append_process_output(
                &stderr_state,
                &stderr_process_id,
                OutputStream::Stderr,
                &chunk,
            );
            emit_output_event(
                &stderr_state,
                &stderr_process_id,
                OutputStream::Stderr,
                &chunk,
                &stderr_sink,
            );
        }
    });

    handle.spawn(async move {
        let exit_code = exit_rx.await.unwrap_or(-1);
        let mut event = None;
        if let Ok(mut guard) = state.lock()
            && let Some(record) = guard.processes.get_mut(&process_id.0)
            && record.status == ManagedProcessStatus::Running
        {
            record.status = ManagedProcessStatus::Exited;
            record.exit_code = Some(exit_code);
            event = Some(ManagedProcessEvent {
                process_id: process_id.clone(),
                work_order_id: record.work_order_id.clone(),
                payload: ManagedProcessEventPayload::Exited { exit_code },
            });
        }
        if let (Some(sink), Some(event)) = (event_sink, event) {
            sink(event);
        }
    });
}

fn append_process_output(
    state: &Arc<Mutex<ProcessManagerState>>,
    process_id: &ProcessId,
    stream: OutputStream,
    chunk: &[u8],
) {
    if let Ok(mut guard) = state.lock()
        && let Some(record) = guard.processes.get_mut(&process_id.0)
    {
        record.append_output(stream, chunk);
    }
}

fn emit_output_event(
    state: &Arc<Mutex<ProcessManagerState>>,
    process_id: &ProcessId,
    stream: OutputStream,
    chunk: &[u8],
    event_sink: &Option<ManagedProcessEventSink>,
) {
    let Some(sink) = event_sink else {
        return;
    };
    let work_order_id = {
        let Ok(guard) = state.lock() else {
            return;
        };
        let Some(record) = guard.processes.get(&process_id.0) else {
            return;
        };
        record.work_order_id.clone()
    };
    sink(ManagedProcessEvent {
        process_id: process_id.clone(),
        work_order_id,
        payload: ManagedProcessEventPayload::OutputDelta {
            stream,
            text: String::from_utf8_lossy(chunk).into_owned(),
        },
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use aer_exec_policy::ApprovalMode;
    use aer_execution_orchestrator::ExecutionOrchestrator;
    use aer_execution_orchestrator::ExecutionRequest;
    use aer_work_order::CommandRequest;
    use aer_work_order::ExecutionMode;
    use aer_work_order::InMemoryWorkOrderStore;
    use aer_work_order::PermissionProfileSnapshot;
    use aer_work_order::WorkOrderId;
    use aer_work_order::WorkOrderStatus;
    use codex_execpolicy::Policy;
    use codex_network_proxy::ConfigReloader;
    use codex_network_proxy::ConfigReloaderFuture;
    use codex_network_proxy::ConfigState;
    use codex_network_proxy::NetworkProxyConfig;
    use codex_network_proxy::NetworkProxyConstraints;
    use codex_network_proxy::NetworkProxyState;
    use codex_network_proxy::PROXY_ACTIVE_ENV_KEY;
    use codex_network_proxy::build_config_state;
    use codex_utils_absolute_path::AbsolutePathBuf;
    use std::net::SocketAddr;
    use std::sync::Mutex;

    struct StaticReloader {
        state: ConfigState,
    }

    impl ConfigReloader for StaticReloader {
        fn source_label(&self) -> String {
            "test network proxy config".to_string()
        }

        fn maybe_reload(&self) -> ConfigReloaderFuture<'_, Option<ConfigState>> {
            Box::pin(async { Ok(None) })
        }

        fn reload_now(&self) -> ConfigReloaderFuture<'_, ConfigState> {
            Box::pin(async { Ok(self.state.clone()) })
        }
    }

    fn command(argv: &[&str]) -> Result<CommandRequest, Box<dyn std::error::Error>> {
        Ok(CommandRequest::new(
            "session-1",
            AbsolutePathBuf::try_from(std::env::current_dir()?)?,
            argv.iter().map(|part| (*part).to_string()).collect(),
            ExecutionMode::NonInteractive,
        ))
    }

    fn assessment(bypass_sandbox: bool) -> PolicyAssessment {
        PolicyAssessment {
            decision: aer_exec_policy::PolicyAssessmentDecision::Allow,
            reason: None,
            evaluated_commands: Vec::new(),
            used_complex_parsing: false,
            bypass_sandbox,
        }
    }

    fn test_network_proxy() -> Result<Arc<NetworkProxy>, Box<dyn std::error::Error>> {
        let state = build_config_state(
            serde_json::from_str::<NetworkProxyConfig>(r#"{"network":{"enabled":true}}"#)?,
            NetworkProxyConstraints::default(),
        )?;
        let reloader = Arc::new(StaticReloader {
            state: state.clone(),
        });
        let proxy_state = Arc::new(NetworkProxyState::with_reloader(state, reloader));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        Ok(Arc::new(
            runtime.block_on(
                NetworkProxy::builder()
                    .state(proxy_state)
                    .managed_by_codex(false)
                    .http_addr("127.0.0.1:18080".parse::<SocketAddr>()?)
                    .socks_addr("127.0.0.1:18081".parse::<SocketAddr>()?)
                    .build(),
            )?,
        ))
    }

    #[test]
    fn prepare_launch_defaults_to_raw_command() -> Result<(), Box<dyn std::error::Error>> {
        let request = command(&["/bin/echo", "raw"])?;
        let launch = prepare_launch(
            &LocalProcessRuntimeConfig::default(),
            &request,
            &PermissionProfileSnapshot::read_only(),
            &assessment(false),
            SandboxPermissions::UseDefault,
            None,
        )?;

        assert_eq!(launch.program, "/bin/echo");
        assert_eq!(launch.args, ["raw"]);
        assert_eq!(launch.cwd, request.cwd);
        assert_eq!(launch.sandbox, SandboxType::None);
        assert!(launch.arg0.is_none());
        Ok(())
    }

    #[test]
    fn prepare_launch_honors_bypass_sandbox_assessment() -> Result<(), Box<dyn std::error::Error>> {
        let request = command(&["/bin/echo", "bypass"])?;
        let launch = prepare_launch(
            &LocalProcessRuntimeConfig {
                sandbox: LocalProcessSandboxConfig {
                    enabled: true,
                    ..LocalProcessSandboxConfig::default()
                },
                ..LocalProcessRuntimeConfig::default()
            },
            &request,
            &PermissionProfileSnapshot::read_only(),
            &assessment(true),
            SandboxPermissions::UseDefault,
            None,
        )?;

        assert_eq!(launch.program, "/bin/echo");
        assert_eq!(launch.args, ["bypass"]);
        assert_eq!(launch.sandbox, SandboxType::None);
        Ok(())
    }

    #[test]
    fn prepare_launch_applies_network_proxy_env() -> Result<(), Box<dyn std::error::Error>> {
        let request = command(&["/bin/echo", "network"])?;
        let proxy = test_network_proxy()?;
        let launch = prepare_launch(
            &LocalProcessRuntimeConfig::default(),
            &request,
            &PermissionProfileSnapshot::read_only(),
            &assessment(false),
            SandboxPermissions::UseDefault,
            Some(proxy.as_ref()),
        )?;

        assert_eq!(
            launch.env.get(PROXY_ACTIVE_ENV_KEY).map(String::as_str),
            Some("1")
        );
        assert_eq!(
            launch.env.get("HTTP_PROXY").map(String::as_str),
            Some("http://127.0.0.1:18080")
        );
        assert_eq!(
            launch.env.get("ALL_PROXY").map(String::as_str),
            Some("socks5h://127.0.0.1:18081")
        );
        Ok(())
    }

    #[test]
    fn prepare_launch_honors_escalated_sandbox_request() -> Result<(), Box<dyn std::error::Error>> {
        let request = command(&["/bin/echo", "escalated"])?;
        let launch = prepare_launch(
            &LocalProcessRuntimeConfig {
                sandbox: LocalProcessSandboxConfig {
                    enabled: true,
                    ..LocalProcessSandboxConfig::default()
                },
                ..LocalProcessRuntimeConfig::default()
            },
            &request,
            &PermissionProfileSnapshot::read_only(),
            &assessment(false),
            SandboxPermissions::RequireEscalated,
            None,
        )?;

        assert_eq!(launch.program, "/bin/echo");
        assert_eq!(launch.args, ["escalated"]);
        assert_eq!(launch.sandbox, SandboxType::None);
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn prepare_launch_uses_macos_seatbelt_when_enabled() -> Result<(), Box<dyn std::error::Error>> {
        let request = command(&["/bin/echo", "sandboxed"])?;
        let launch = prepare_launch(
            &LocalProcessRuntimeConfig {
                sandbox: LocalProcessSandboxConfig {
                    enabled: true,
                    ..LocalProcessSandboxConfig::default()
                },
                ..LocalProcessRuntimeConfig::default()
            },
            &request,
            &PermissionProfileSnapshot::read_only(),
            &assessment(false),
            SandboxPermissions::UseDefault,
            None,
        )?;

        assert_eq!(launch.program, "/usr/bin/sandbox-exec");
        assert_eq!(launch.sandbox, SandboxType::MacosSeatbelt);
        assert!(launch.args.iter().any(|arg| arg == "/bin/echo"));
        Ok(())
    }

    #[test]
    fn local_runtime_executes_command_and_collects_output() -> Result<(), Box<dyn std::error::Error>>
    {
        let orchestrator = ExecutionOrchestrator::new(
            InMemoryWorkOrderStore::default(),
            Policy::empty(),
            LocalProcessRuntime::default(),
        );
        let mut request = ExecutionRequest::new(
            command(&["/bin/echo", "hello"])?,
            PermissionProfileSnapshot::read_only(),
        );
        request.approval_mode = ApprovalMode::OnRequest;
        let submission = orchestrator.submit(request)?;

        assert_eq!(submission.work_order.status, WorkOrderStatus::Completed);
        let runtime = submission
            .runtime
            .ok_or("allowed command should execute through runtime")?;
        assert_eq!(runtime.exit_code, 0);
        assert_eq!(runtime.stdout, "hello\n");
        assert_eq!(runtime.stderr, "");
        assert!(!runtime.output_truncated);
        Ok(())
    }

    #[test]
    fn local_runtime_reports_non_zero_exit() -> Result<(), Box<dyn std::error::Error>> {
        let orchestrator = ExecutionOrchestrator::new(
            InMemoryWorkOrderStore::default(),
            Policy::empty(),
            LocalProcessRuntime::default(),
        );
        let submission = orchestrator.submit(ExecutionRequest::new(
            command(&["/bin/sh", "-c", "echo nope >&2; exit 7"])?,
            PermissionProfileSnapshot::read_only(),
        ))?;

        assert_eq!(submission.work_order.status, WorkOrderStatus::Failed);
        let runtime = submission
            .runtime
            .ok_or("allowed command should execute through runtime")?;
        assert_eq!(runtime.exit_code, 7);
        assert_eq!(runtime.stderr, "nope\n");
        Ok(())
    }

    #[test]
    fn local_runtime_caps_output() -> Result<(), Box<dyn std::error::Error>> {
        let runtime = LocalProcessRuntime::new(LocalProcessRuntimeConfig {
            output_bytes_cap: 4,
            ..LocalProcessRuntimeConfig::default()
        });
        let orchestrator =
            ExecutionOrchestrator::new(InMemoryWorkOrderStore::default(), Policy::empty(), runtime);
        let submission = orchestrator.submit(ExecutionRequest::new(
            command(&["/bin/echo", "abcdef"])?,
            PermissionProfileSnapshot::read_only(),
        ))?;

        let runtime = submission
            .runtime
            .ok_or("allowed command should execute through runtime")?;
        assert_eq!(runtime.stdout, "abcd");
        assert!(runtime.output_truncated);
        Ok(())
    }

    #[test]
    fn manager_spawns_and_lists_background_process() -> Result<(), Box<dyn std::error::Error>> {
        let manager = LocalProcessManager::new(LocalProcessRuntimeConfig::default())?;
        let snapshot = manager.spawn_background(
            &command(&["/bin/echo", "hello"])?,
            WorkOrderId("wo-test".to_string()),
        )?;

        assert_eq!(snapshot.status, ManagedProcessStatus::Running);
        assert_eq!(manager.list()?.len(), 1);

        wait_until(|| {
            let exited = manager
                .get(&snapshot.id)
                .is_ok_and(|snapshot| snapshot.status == ManagedProcessStatus::Exited);
            let output_ready = manager
                .read_output(&snapshot.id)
                .is_ok_and(|output| output.stdout == "hello\n");
            exited && output_ready
        });
        let output = manager.read_output(&snapshot.id)?;
        assert_eq!(output.stdout, "hello\n");
        Ok(())
    }

    #[test]
    fn manager_emits_background_process_events() -> Result<(), Box<dyn std::error::Error>> {
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink_events = Arc::clone(&events);
        let manager = LocalProcessManager::new_with_event_sink(
            LocalProcessRuntimeConfig::default(),
            Some(Arc::new(move |event| {
                sink_events.lock().expect("event mutex").push(event);
            })),
        )?;
        let snapshot = manager.spawn_background(
            &command(&["/bin/echo", "evented"])?,
            WorkOrderId("wo-test".to_string()),
        )?;

        wait_until(|| {
            events.lock().expect("event mutex").iter().any(|event| {
                event.process_id == snapshot.id
                    && matches!(
                        &event.payload,
                        ManagedProcessEventPayload::OutputDelta { text, .. }
                            if text.contains("evented")
                    )
            })
        });
        wait_until(|| {
            events.lock().expect("event mutex").iter().any(|event| {
                event.process_id == snapshot.id
                    && matches!(
                        event.payload,
                        ManagedProcessEventPayload::Exited { exit_code: 0 }
                    )
            })
        });
        Ok(())
    }

    #[test]
    fn manager_writes_stdin_to_background_process() -> Result<(), Box<dyn std::error::Error>> {
        let manager = LocalProcessManager::new(LocalProcessRuntimeConfig::default())?;
        let snapshot = manager
            .spawn_background(&command(&["/bin/cat"])?, WorkOrderId("wo-test".to_string()))?;

        manager.write_stdin(&snapshot.id, b"hello\n".to_vec())?;
        manager.close_stdin(&snapshot.id)?;

        wait_until(|| {
            manager
                .read_output(&snapshot.id)
                .is_ok_and(|output| output.stdout.contains("hello"))
        });
        wait_until(|| {
            manager
                .get(&snapshot.id)
                .is_ok_and(|snapshot| snapshot.status == ManagedProcessStatus::Exited)
        });
        let output = manager.read_output(&snapshot.id)?;
        assert_eq!(output.stdout, "hello\n");
        Ok(())
    }

    #[test]
    fn manager_terminates_background_process() -> Result<(), Box<dyn std::error::Error>> {
        let manager = LocalProcessManager::new(LocalProcessRuntimeConfig::default())?;
        let snapshot = manager.spawn_background(
            &command(&["/bin/sh", "-c", "sleep 5"])?,
            WorkOrderId("wo-test".to_string()),
        )?;

        let terminated = manager.terminate(&snapshot.id)?;
        assert_eq!(terminated.status, ManagedProcessStatus::Terminated);
        Ok(())
    }

    #[test]
    fn manager_spawns_pty_process_and_resizes() -> Result<(), Box<dyn std::error::Error>> {
        let manager = LocalProcessManager::new(LocalProcessRuntimeConfig::default())?;
        let snapshot = manager.spawn_background_with_options(
            &command(&["/bin/sh"])?,
            WorkOrderId("wo-test".to_string()),
            SpawnBackgroundOptions {
                mode: ManagedProcessMode::Pty,
                terminal_size: TerminalSize { rows: 12, cols: 40 },
            },
        )?;

        assert_eq!(snapshot.mode, ManagedProcessMode::Pty);
        manager.resize(&snapshot.id, TerminalSize { rows: 20, cols: 80 })?;
        manager.write_stdin(&snapshot.id, b"printf pty-ok\\n\nexit\n".to_vec())?;

        wait_until(|| {
            manager
                .read_output(&snapshot.id)
                .is_ok_and(|output| output.stdout.contains("pty-ok"))
        });
        let output = manager.read_output(&snapshot.id)?;
        assert!(output.stdout.contains("pty-ok"));
        Ok(())
    }

    #[test]
    fn manager_rejects_resize_for_pipe_process() -> Result<(), Box<dyn std::error::Error>> {
        let manager = LocalProcessManager::new(LocalProcessRuntimeConfig::default())?;
        let snapshot = manager
            .spawn_background(&command(&["/bin/cat"])?, WorkOrderId("wo-test".to_string()))?;

        let err = manager
            .resize(&snapshot.id, TerminalSize { rows: 20, cols: 80 })
            .err();
        assert!(matches!(err, Some(LocalProcessRuntimeError::NotPty(_))));
        manager.terminate(&snapshot.id)?;
        Ok(())
    }

    #[test]
    fn manager_interrupts_background_process() -> Result<(), Box<dyn std::error::Error>> {
        let manager = LocalProcessManager::new(LocalProcessRuntimeConfig::default())?;
        let snapshot = manager.spawn_background(
            &command(&["/bin/sh", "-c", "while true; do sleep 1; done"])?,
            WorkOrderId("wo-test".to_string()),
        )?;

        let interrupted = manager.interrupt(&snapshot.id)?;
        assert_eq!(interrupted.status, ManagedProcessStatus::Running);
        wait_until(|| {
            manager
                .get(&snapshot.id)
                .is_ok_and(|snapshot| snapshot.status == ManagedProcessStatus::Exited)
        });
        let snapshot = manager.get(&snapshot.id)?;
        assert_ne!(snapshot.exit_code, Some(0));
        Ok(())
    }

    fn wait_until(mut condition: impl FnMut() -> bool) {
        for _ in 0..50 {
            if condition() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}
