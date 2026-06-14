use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;

use aer_events::OutputStream;
use aer_events::ProcessId;
use aer_work_order::CommandRequest;
use aer_work_order::WorkOrderId;
use codex_utils_pty::ProcessHandle;
use tokio::sync::mpsc;

use crate::managed_types::ManagedProcessEvent;
use crate::managed_types::ManagedProcessEventPayload;
use crate::managed_types::ManagedProcessEventSink;
use crate::managed_types::ManagedProcessMode;
use crate::managed_types::ManagedProcessOutput;
use crate::managed_types::ManagedProcessSnapshot;
use crate::managed_types::ManagedProcessStatus;
use crate::runtime::append_capped;

#[derive(Debug, Default)]
pub(crate) struct ProcessManagerState {
    pub(crate) next_process: u64,
    pub(crate) processes: HashMap<String, ManagedProcessRecord>,
}

#[derive(Debug)]
pub(crate) struct ManagedProcessRecord {
    pub(crate) id: ProcessId,
    pub(crate) work_order_id: WorkOrderId,
    pub(crate) command: CommandRequest,
    pub(crate) handle: ProcessHandle,
    pub(crate) mode: ManagedProcessMode,
    pub(crate) status: ManagedProcessStatus,
    pub(crate) exit_code: Option<i32>,
    pub(crate) output_cap: usize,
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr: Vec<u8>,
    pub(crate) stdout_truncated: bool,
    pub(crate) stderr_truncated: bool,
}

impl ManagedProcessRecord {
    pub(crate) fn new(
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

    pub(crate) fn snapshot(&self) -> ManagedProcessSnapshot {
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

    pub(crate) fn output(&self) -> ManagedProcessOutput {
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

pub(crate) fn spawn_managed_process_watchers(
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
