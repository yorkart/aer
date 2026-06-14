use aer_execution::ExecutionMode;
use agent_execution_runtime::CommandExecutionRequest;
use codex_utils_absolute_path::AbsolutePathBuf;

use crate::ApprovalDecision;
use crate::ApprovalMode;
use crate::CommandRequest;
use crate::ExecCommandRequest;
use crate::ExecutionId;
use crate::ExecutionStoreSnapshotResponse;
use crate::PermissionProfileSnapshot;
use crate::ProcessAuditRecord;
use crate::ProcessAuditRecordsResponse;
use crate::ProcessId;
use crate::ProcessSpawnOptions;
use crate::ProtocolTerminalSize;
use crate::ResolveApprovalRequest;
use crate::RunApprovedProcessRequest;
use crate::SpawnProcessRequest;

fn command() -> CommandRequest {
    CommandRequest::new(
        "session-1",
        AbsolutePathBuf::try_from(std::env::current_dir().expect("current dir is available"))
            .expect("current dir is absolute"),
        vec!["/bin/echo".to_string(), "hello".to_string()],
        ExecutionMode::NonInteractive,
    )
}

#[test]
fn exec_request_converts_to_runtime_request() {
    let request = ExecCommandRequest::new(command(), PermissionProfileSnapshot::read_only());
    let runtime_request = CommandExecutionRequest::from(request);
    assert_eq!(runtime_request.command.argv, ["/bin/echo", "hello"]);
    assert_eq!(runtime_request.approval_mode, ApprovalMode::OnRequest);
}

#[test]
fn spawn_request_converts_to_runtime_request() {
    let request = SpawnProcessRequest::new(command(), PermissionProfileSnapshot::read_only());
    let runtime_request = agent_execution_runtime::ManagedSpawnRequest::from(request);
    assert_eq!(runtime_request.command.argv, ["/bin/echo", "hello"]);
    assert_eq!(runtime_request.approval_mode, ApprovalMode::OnRequest);
}

#[test]
fn dto_requests_round_trip_through_json() -> Result<(), Box<dyn std::error::Error>> {
    let exec_request = ExecCommandRequest::new(command(), PermissionProfileSnapshot::read_only());
    let encoded = serde_json::to_string(&exec_request)?;
    let decoded: ExecCommandRequest = serde_json::from_str(&encoded)?;
    assert_eq!(decoded.command.argv, ["/bin/echo", "hello"]);

    let spawn_request = SpawnProcessRequest::new(command(), PermissionProfileSnapshot::read_only());
    let encoded = serde_json::to_string(&spawn_request)?;
    let decoded: SpawnProcessRequest = serde_json::from_str(&encoded)?;
    assert_eq!(
        decoded.options.terminal_size,
        ProtocolTerminalSize::default()
    );
    Ok(())
}

#[test]
fn approval_request_round_trips_through_json() -> Result<(), Box<dyn std::error::Error>> {
    let request = ResolveApprovalRequest {
        execution_id: ExecutionId("exec-approval".to_string()),
        decision: ApprovalDecision::Approved,
        reason: Some("approved in protocol test".to_string()),
    };

    let encoded = serde_json::to_string(&request)?;
    let decoded: ResolveApprovalRequest = serde_json::from_str(&encoded)?;

    assert_eq!(decoded, request);
    Ok(())
}

#[test]
fn run_approved_process_request_round_trips_through_json() -> Result<(), Box<dyn std::error::Error>>
{
    let request = RunApprovedProcessRequest {
        execution_id: ExecutionId("exec-process".to_string()),
        options: ProcessSpawnOptions::default(),
    };

    let encoded = serde_json::to_string(&request)?;
    let decoded: RunApprovedProcessRequest = serde_json::from_str(&encoded)?;

    assert_eq!(decoded, request);
    Ok(())
}

#[test]
fn store_snapshot_response_round_trips_through_json() -> Result<(), Box<dyn std::error::Error>> {
    let store = aer_execution::InMemoryExecutionStore::default();
    store.create(command(), PermissionProfileSnapshot::read_only())?;
    let response = ExecutionStoreSnapshotResponse {
        snapshot: store.snapshot()?,
    };

    let encoded = serde_json::to_string(&response)?;
    let decoded: ExecutionStoreSnapshotResponse = serde_json::from_str(&encoded)?;

    assert_eq!(decoded.snapshot.executions.len(), 1);
    Ok(())
}

#[test]
fn process_audit_records_response_round_trips_through_json()
-> Result<(), Box<dyn std::error::Error>> {
    let record = ProcessAuditRecord {
        execution_id: ExecutionId("exec-1".to_string()),
        process_id: ProcessId("proc-1".to_string()),
        last_state: Some("exited:0".to_string()),
        exit_code: Some(0),
        stdout: "ok".to_string(),
        stderr: String::new(),
        output_delta_count: 1,
    };
    let response = ProcessAuditRecordsResponse {
        records: vec![record],
    };

    let encoded = serde_json::to_string(&response)?;
    let decoded: ProcessAuditRecordsResponse = serde_json::from_str(&encoded)?;

    assert_eq!(decoded.records.len(), 1);
    assert_eq!(decoded.records[0].stdout, "ok");
    Ok(())
}
