use std::collections::HashMap;
use std::time::Duration;

use aer_exec_policy::PolicyAssessment;
use aer_execution_orchestrator::ExecutionRuntime;
use aer_execution_orchestrator::RuntimeExecution;
use aer_work_order::WorkOrder;
use codex_utils_pty::DEFAULT_OUTPUT_BYTES_CAP;
use codex_utils_pty::spawn_pipe_process_no_stdin;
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
}

impl Default for LocalProcessRuntimeConfig {
    fn default() -> Self {
        Self {
            timeout_ms: 30_000,
            output_bytes_cap: DEFAULT_OUTPUT_BYTES_CAP,
            inherit_parent_env: true,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct LocalProcessRuntime {
    config: LocalProcessRuntimeConfig,
}

impl LocalProcessRuntime {
    pub fn new(config: LocalProcessRuntimeConfig) -> Self {
        Self { config }
    }

    pub fn config(&self) -> &LocalProcessRuntimeConfig {
        &self.config
    }

    async fn execute_async(
        config: LocalProcessRuntimeConfig,
        work_order: WorkOrder,
    ) -> Result<RuntimeExecution, LocalProcessRuntimeError> {
        let (program, args) = work_order
            .request
            .argv
            .split_first()
            .ok_or(LocalProcessRuntimeError::MissingProgram)?;
        let env = build_env(&work_order, config.inherit_parent_env);
        let spawned = spawn_pipe_process_no_stdin(
            program,
            args,
            work_order.request.cwd.as_path(),
            &env,
            &None,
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
        _assessment: &PolicyAssessment,
    ) -> Result<RuntimeExecution, Self::Error> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(LocalProcessRuntimeError::CreateRuntime)?;
        runtime.block_on(Self::execute_async(self.config.clone(), work_order.clone()))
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
    #[error("failed to join output collection task: {0}")]
    JoinOutput(#[from] JoinError),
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

fn build_env(work_order: &WorkOrder, inherit_parent_env: bool) -> HashMap<String, String> {
    let mut env = if inherit_parent_env {
        std::env::vars().collect()
    } else {
        HashMap::new()
    };
    env.extend(work_order.request.env.clone());
    env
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
    use aer_work_order::WorkOrderStatus;
    use codex_execpolicy::Policy;
    use codex_utils_absolute_path::AbsolutePathBuf;

    fn command(argv: &[&str]) -> Result<CommandRequest, Box<dyn std::error::Error>> {
        Ok(CommandRequest::new(
            "session-1",
            AbsolutePathBuf::try_from(std::env::current_dir()?)?,
            argv.iter().map(|part| (*part).to_string()).collect(),
            ExecutionMode::NonInteractive,
        ))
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
}
