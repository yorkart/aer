use std::sync::Arc;
use std::time::Duration;

use aer_exec_policy::PolicyAssessment;
use aer_execution_orchestrator::ExecutionRuntime;
use aer_execution_orchestrator::RuntimeExecution;
use aer_work_order::WorkOrder;
use codex_network_proxy::NetworkProxy;
use codex_sandboxing::SandboxTransformError;
use tokio::task::JoinError;

use crate::LocalProcessRuntimeConfig;

pub(crate) use crate::runtime_launch::prepare_launch;
pub(crate) use crate::runtime_output::append_capped;
use crate::runtime_output::collect_stream;
use crate::runtime_output::join_output;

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
        sandbox_permissions: codex_protocol::models::SandboxPermissions,
    ) -> Result<RuntimeExecution, LocalProcessRuntimeError> {
        let launch = prepare_launch(
            &config,
            &work_order.request,
            &work_order.permission_snapshot,
            &assessment,
            sandbox_permissions,
            network_proxy.as_deref(),
        )?;
        let spawned = codex_utils_pty::spawn_pipe_process_no_stdin(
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

impl ExecutionRuntime for LocalProcessRuntime {
    type Error = LocalProcessRuntimeError;

    fn execute(
        &self,
        work_order: &WorkOrder,
        assessment: &PolicyAssessment,
        sandbox_permissions: codex_protocol::models::SandboxPermissions,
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

#[derive(Debug, thiserror::Error)]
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
