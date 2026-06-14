use std::collections::BTreeMap;

use aer_events::OutputStream;
use aer_events::RuntimeEvent;
use aer_events::RuntimeEventPayload;

use crate::error::ExecutionError;
use crate::models::ExecutionId;
use crate::models::ExecutionStatus;
use crate::models::ProcessAuditRecord;

pub(crate) fn parse_prefixed_u64(value: &str, prefix: &str) -> Option<u64> {
    value.strip_prefix(prefix)?.parse().ok()
}

pub(crate) fn process_records_from_events(
    id: &ExecutionId,
    events: &[RuntimeEvent],
) -> Vec<ProcessAuditRecord> {
    let mut records = BTreeMap::<String, ProcessAuditRecord>::new();
    for event in events {
        match &event.payload {
            RuntimeEventPayload::ProcessState { process_id, state } => {
                let record =
                    records
                        .entry(process_id.0.clone())
                        .or_insert_with(|| ProcessAuditRecord {
                            execution_id: id.clone(),
                            process_id: process_id.clone(),
                            last_state: None,
                            exit_code: None,
                            stdout: String::new(),
                            stderr: String::new(),
                            output_delta_count: 0,
                        });
                record.last_state = Some(state.clone());
                record.exit_code = state
                    .strip_prefix("exited:")
                    .and_then(|exit_code| exit_code.parse().ok())
                    .or(record.exit_code);
            }
            RuntimeEventPayload::OutputDelta {
                process_id,
                stream,
                text,
            } => {
                let record =
                    records
                        .entry(process_id.0.clone())
                        .or_insert_with(|| ProcessAuditRecord {
                            execution_id: id.clone(),
                            process_id: process_id.clone(),
                            last_state: None,
                            exit_code: None,
                            stdout: String::new(),
                            stderr: String::new(),
                            output_delta_count: 0,
                        });
                match stream {
                    OutputStream::Stdout => record.stdout.push_str(text),
                    OutputStream::Stderr => record.stderr.push_str(text),
                }
                record.output_delta_count += 1;
            }
            _ => {}
        }
    }
    records.into_values().collect()
}

pub(crate) fn validate_transition(
    from: ExecutionStatus,
    to: ExecutionStatus,
) -> Result<(), ExecutionError> {
    if from.is_terminal() {
        return Err(ExecutionError::Terminal(from));
    }

    let allowed = matches!(
        (from, to),
        (ExecutionStatus::Created, ExecutionStatus::AwaitingApproval)
            | (ExecutionStatus::Created, ExecutionStatus::Running)
            | (ExecutionStatus::Created, ExecutionStatus::Denied)
            | (ExecutionStatus::Created, ExecutionStatus::Cancelled)
            | (ExecutionStatus::Created, ExecutionStatus::Failed)
            | (ExecutionStatus::AwaitingApproval, ExecutionStatus::Approved)
            | (ExecutionStatus::AwaitingApproval, ExecutionStatus::Denied)
            | (
                ExecutionStatus::AwaitingApproval,
                ExecutionStatus::Cancelled
            )
            | (ExecutionStatus::Approved, ExecutionStatus::Running)
            | (ExecutionStatus::Approved, ExecutionStatus::Denied)
            | (ExecutionStatus::Approved, ExecutionStatus::Cancelled)
            | (ExecutionStatus::Approved, ExecutionStatus::Failed)
            | (ExecutionStatus::Running, ExecutionStatus::Completed)
            | (ExecutionStatus::Running, ExecutionStatus::Denied)
            | (ExecutionStatus::Running, ExecutionStatus::Cancelled)
            | (ExecutionStatus::Running, ExecutionStatus::Failed)
    );

    if allowed {
        Ok(())
    } else {
        Err(ExecutionError::InvalidTransition { from, to })
    }
}
