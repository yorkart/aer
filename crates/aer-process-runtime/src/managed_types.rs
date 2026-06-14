use std::sync::Arc;

use aer_events::OutputStream;
use aer_events::ProcessId;
use aer_work_order::WorkOrderId;
use codex_utils_absolute_path::AbsolutePathBuf;
pub use codex_utils_pty::ProcessSignal;
pub use codex_utils_pty::TerminalSize;
use serde::Deserialize;
use serde::Serialize;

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
