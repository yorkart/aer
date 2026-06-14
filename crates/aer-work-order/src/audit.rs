use std::collections::BTreeMap;

use aer_events::OutputStream;
use aer_events::RuntimeEvent;
use aer_events::RuntimeEventPayload;

use crate::error::WorkOrderError;
use crate::models::ProcessAuditRecord;
use crate::models::WorkOrderId;
use crate::models::WorkOrderStatus;

pub(crate) fn parse_prefixed_u64(value: &str, prefix: &str) -> Option<u64> {
    value.strip_prefix(prefix)?.parse().ok()
}

pub(crate) fn process_records_from_events(
    id: &WorkOrderId,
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
                            work_order_id: id.clone(),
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
                            work_order_id: id.clone(),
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
    from: WorkOrderStatus,
    to: WorkOrderStatus,
) -> Result<(), WorkOrderError> {
    if from.is_terminal() {
        return Err(WorkOrderError::Terminal(from));
    }

    let allowed = matches!(
        (from, to),
        (WorkOrderStatus::Created, WorkOrderStatus::AwaitingApproval)
            | (WorkOrderStatus::Created, WorkOrderStatus::Running)
            | (WorkOrderStatus::Created, WorkOrderStatus::Denied)
            | (WorkOrderStatus::Created, WorkOrderStatus::Cancelled)
            | (WorkOrderStatus::Created, WorkOrderStatus::Failed)
            | (WorkOrderStatus::AwaitingApproval, WorkOrderStatus::Approved)
            | (WorkOrderStatus::AwaitingApproval, WorkOrderStatus::Denied)
            | (
                WorkOrderStatus::AwaitingApproval,
                WorkOrderStatus::Cancelled
            )
            | (WorkOrderStatus::Approved, WorkOrderStatus::Running)
            | (WorkOrderStatus::Approved, WorkOrderStatus::Denied)
            | (WorkOrderStatus::Approved, WorkOrderStatus::Cancelled)
            | (WorkOrderStatus::Approved, WorkOrderStatus::Failed)
            | (WorkOrderStatus::Running, WorkOrderStatus::Completed)
            | (WorkOrderStatus::Running, WorkOrderStatus::Denied)
            | (WorkOrderStatus::Running, WorkOrderStatus::Cancelled)
            | (WorkOrderStatus::Running, WorkOrderStatus::Failed)
    );

    if allowed {
        Ok(())
    } else {
        Err(WorkOrderError::InvalidTransition { from, to })
    }
}
