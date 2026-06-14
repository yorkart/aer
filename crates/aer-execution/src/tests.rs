use aer_events::ApprovalDecision;
use aer_events::RuntimeEventPayload;
use codex_utils_absolute_path::AbsolutePathBuf;

use crate::CommandRequest;
use crate::ExecutionError;
use crate::ExecutionId;
use crate::ExecutionMode;
use crate::ExecutionStatus;
use crate::InMemoryExecutionStore;
use crate::PermissionProfileSnapshot;

fn request() -> Result<CommandRequest, Box<dyn std::error::Error>> {
    Ok(CommandRequest::new(
        "session-1",
        AbsolutePathBuf::try_from(std::env::current_dir()?)?,
        vec!["echo".to_string(), "hello".to_string()],
        ExecutionMode::NonInteractive,
    ))
}

#[test]
fn create_stores_immutable_request_snapshot_and_begin_event()
-> Result<(), Box<dyn std::error::Error>> {
    let store = InMemoryExecutionStore::default();
    let execution = store.create(request()?, PermissionProfileSnapshot::read_only())?;

    assert_eq!(execution.status, ExecutionStatus::Created);
    assert_eq!(execution.request.argv, ["echo", "hello"]);

    let events = store.events(&execution.id)?;
    assert_eq!(events.len(), 1);
    assert!(matches!(
        events[0].payload,
        RuntimeEventPayload::Begin { .. }
    ));
    Ok(())
}

#[test]
fn approval_flow_records_decision_and_events() -> Result<(), Box<dyn std::error::Error>> {
    let store = InMemoryExecutionStore::default();
    let execution = store.create(request()?, PermissionProfileSnapshot::read_only())?;

    let awaiting = store.request_approval(&execution.id, "needs write access")?;
    assert_eq!(awaiting.status, ExecutionStatus::AwaitingApproval);

    let approved = store.resolve_approval(&execution.id, ApprovalDecision::Approved, None)?;
    assert_eq!(approved.status, ExecutionStatus::Approved);

    let approvals = store.approval_records(&execution.id)?;
    assert_eq!(approvals.len(), 1);
    assert_eq!(approvals[0].decision, ApprovalDecision::Approved);

    let events = store.events(&execution.id)?;
    assert_eq!(events.len(), 3);
    assert!(matches!(
        events[1].payload,
        RuntimeEventPayload::ApprovalRequested { .. }
    ));
    assert!(matches!(
        events[2].payload,
        RuntimeEventPayload::ApprovalResolved { .. }
    ));
    Ok(())
}

#[test]
fn process_events_can_be_recorded() -> Result<(), Box<dyn std::error::Error>> {
    let store = InMemoryExecutionStore::default();
    let execution = store.create(request()?, PermissionProfileSnapshot::read_only())?;
    store.start(&execution.id)?;
    let process_id = aer_events::ProcessId("proc-test".to_string());

    store.record_output_delta(
        &execution.id,
        process_id.clone(),
        aer_events::OutputStream::Stdout,
        "hello",
    )?;
    let completed = store.finish_running_process(&execution.id, process_id, 0)?;

    assert_eq!(completed.status, ExecutionStatus::Completed);
    let events = store.events(&execution.id)?;
    assert!(
        events
            .iter()
            .any(|event| matches!(event.payload, RuntimeEventPayload::OutputDelta { .. }))
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event.payload, RuntimeEventPayload::End { .. }))
    );
    Ok(())
}

#[test]
fn process_records_are_derived_from_events() -> Result<(), Box<dyn std::error::Error>> {
    let store = InMemoryExecutionStore::default();
    let execution = store.create(request()?, PermissionProfileSnapshot::read_only())?;
    store.start(&execution.id)?;
    let process_id = aer_events::ProcessId("proc-test".to_string());

    store.record_output_delta(
        &execution.id,
        process_id.clone(),
        aer_events::OutputStream::Stdout,
        "hello",
    )?;
    store.record_output_delta(
        &execution.id,
        process_id.clone(),
        aer_events::OutputStream::Stderr,
        "warn",
    )?;
    store.finish_running_process(&execution.id, process_id.clone(), 7)?;

    let records = store.process_records(&execution.id)?;

    assert_eq!(records.len(), 1);
    assert_eq!(records[0].process_id, process_id);
    assert_eq!(records[0].last_state.as_deref(), Some("exited:7"));
    assert_eq!(records[0].exit_code, Some(7));
    assert_eq!(records[0].stdout, "hello");
    assert_eq!(records[0].stderr, "warn");
    assert_eq!(records[0].output_delta_count, 2);
    Ok(())
}

#[test]
fn snapshot_round_trips_executions_events_and_approvals() -> Result<(), Box<dyn std::error::Error>>
{
    let store = InMemoryExecutionStore::default();
    let execution = store.create(request()?, PermissionProfileSnapshot::read_only())?;
    store.request_approval(&execution.id, "needs approval")?;
    store.resolve_approval(
        &execution.id,
        ApprovalDecision::Approved,
        Some("approved".to_string()),
    )?;

    let restored = InMemoryExecutionStore::from_snapshot(store.snapshot()?)?;

    assert_eq!(
        restored.get(&execution.id)?.status,
        ExecutionStatus::Approved
    );
    assert_eq!(restored.events(&execution.id)?.len(), 3);
    assert_eq!(restored.approval_records(&execution.id)?.len(), 1);

    let next = restored.create(request()?, PermissionProfileSnapshot::read_only())?;
    assert_eq!(next.id, ExecutionId("exec-2".to_string()));
    Ok(())
}

#[test]
fn restore_rejects_mismatched_event_owner() -> Result<(), Box<dyn std::error::Error>> {
    let store = InMemoryExecutionStore::default();
    let execution = store.create(request()?, PermissionProfileSnapshot::read_only())?;
    let mut snapshot = store.snapshot()?;
    snapshot.executions[0].events[0].execution_id = Some(ExecutionId("exec-other".to_string()));

    let error = InMemoryExecutionStore::from_snapshot(snapshot).unwrap_err();

    assert!(error.to_string().contains(&format!(
        "event execution_id mismatch for {}",
        execution.id.0
    )));
    Ok(())
}

#[test]
fn restored_snapshot_preserves_process_records() -> Result<(), Box<dyn std::error::Error>> {
    let store = InMemoryExecutionStore::default();
    let execution = store.create(request()?, PermissionProfileSnapshot::read_only())?;
    let process_id = aer_events::ProcessId("proc-test".to_string());
    store.start(&execution.id)?;
    store.record_output_delta(
        &execution.id,
        process_id.clone(),
        aer_events::OutputStream::Stdout,
        "persisted",
    )?;
    store.finish_running_process(&execution.id, process_id, 0)?;

    let restored = InMemoryExecutionStore::from_snapshot(store.snapshot()?)?;
    let records = restored.process_records(&execution.id)?;

    assert_eq!(records.len(), 1);
    assert_eq!(records[0].stdout, "persisted");
    assert_eq!(records[0].exit_code, Some(0));
    assert_eq!(restored.list_process_records()?.len(), 1);
    Ok(())
}

#[test]
fn denied_approval_is_terminal() -> Result<(), Box<dyn std::error::Error>> {
    let store = InMemoryExecutionStore::default();
    let execution = store.create(request()?, PermissionProfileSnapshot::read_only())?;
    store.request_approval(&execution.id, "dangerous command")?;

    let denied = store.resolve_approval(
        &execution.id,
        ApprovalDecision::Denied,
        Some("not allowed".to_string()),
    )?;
    assert_eq!(denied.status, ExecutionStatus::Denied);

    let err = store.start(&execution.id).err();
    assert!(matches!(err, Some(ExecutionError::Terminal(_))));
    Ok(())
}

#[test]
fn invalid_transition_is_rejected() -> Result<(), Box<dyn std::error::Error>> {
    let store = InMemoryExecutionStore::default();
    let execution = store.create(request()?, PermissionProfileSnapshot::read_only())?;

    let err = store.complete(&execution.id, None).err();
    assert!(matches!(
        err,
        Some(ExecutionError::InvalidTransition {
            from: ExecutionStatus::Created,
            to: ExecutionStatus::Completed,
        })
    ));
    Ok(())
}

#[test]
fn policy_denial_is_terminal_and_records_end_event() -> Result<(), Box<dyn std::error::Error>> {
    let store = InMemoryExecutionStore::default();
    let execution = store.create(request()?, PermissionProfileSnapshot::read_only())?;

    let denied = store.deny(&execution.id, "blocked by policy".to_string())?;
    assert_eq!(denied.status, ExecutionStatus::Denied);

    let events = store.events(&execution.id)?;
    assert!(matches!(
        events.last().map(|event| &event.payload),
        Some(RuntimeEventPayload::End { .. })
    ));
    Ok(())
}

#[test]
fn empty_command_is_rejected() -> Result<(), Box<dyn std::error::Error>> {
    let store = InMemoryExecutionStore::default();
    let mut request = request()?;
    request.argv.clear();

    let err = store
        .create(request, PermissionProfileSnapshot::read_only())
        .err();
    assert!(matches!(err, Some(ExecutionError::EmptyCommand)));
    Ok(())
}
