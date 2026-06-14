use std::fmt;
use std::sync::Arc;
use std::sync::Mutex;

use aer_events::ProcessId;
use aer_exec_policy::PolicyAssessment;
use aer_work_order::CommandRequest;
use aer_work_order::PermissionProfileSnapshot;
use aer_work_order::WorkOrder;
use aer_work_order::WorkOrderId;
use codex_network_proxy::NetworkProxy;
use codex_protocol::models::SandboxPermissions;
use codex_utils_pty::SpawnedProcess;

use crate::LocalProcessRuntimeConfig;
use crate::LocalProcessRuntimeError;
use crate::managed_state::ManagedProcessRecord;
use crate::managed_state::ProcessManagerState;
use crate::managed_state::spawn_background_watchers;
use crate::managed_types::ManagedProcessEvent;
use crate::managed_types::ManagedProcessEventPayload;
use crate::managed_types::ManagedProcessEventSink;
use crate::managed_types::ManagedProcessMode;
use crate::managed_types::ManagedProcessOutput;
use crate::managed_types::ManagedProcessSnapshot;
use crate::managed_types::ManagedProcessStatus;
use crate::managed_types::ProcessSignal;
use crate::managed_types::SpawnBackgroundOptions;
use crate::managed_types::TerminalSize;
use crate::runtime::prepare_launch;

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
                    codex_utils_pty::spawn_pipe_process(
                        &launch.program,
                        &launch.args,
                        launch.cwd.as_path(),
                        &launch.env,
                        &launch.arg0,
                    )
                    .await
                }
                ManagedProcessMode::Pty => {
                    codex_utils_pty::spawn_pty_process(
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
