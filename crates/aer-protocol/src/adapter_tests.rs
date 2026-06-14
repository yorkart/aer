use aer_work_order::ExecutionMode;
use agent_execution_runtime::AgentExecutionRuntime;
use agent_execution_runtime::RuntimeError;
use codex_utils_absolute_path::AbsolutePathBuf;

use crate::AckResponse;
use crate::ApprovalDecision;
use crate::ApprovalMode;
use crate::CommandRequest;
use crate::ExecCommandRequest;
use crate::PermissionProfileSnapshot;
use crate::ProcessId;
use crate::ProcessSpawnOptions;
use crate::ResolveApprovalRequest;
use crate::RunApprovedProcessRequest;
use crate::RuntimeProtocolAdapter;
use crate::WorkOrderIdRequest;
use crate::WorkOrderStoreSnapshotRequest;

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
fn adapter_executes_command_request() -> Result<(), RuntimeError> {
    let runtime = AgentExecutionRuntime::default_local()?;
    let adapter = RuntimeProtocolAdapter::new(&runtime);
    let mut request = ExecCommandRequest::new(
        CommandRequest::new(
            "session-1",
            AbsolutePathBuf::try_from(std::env::current_dir().expect("current dir is available"))
                .expect("current dir is absolute"),
            vec![
                "/bin/sh".to_string(),
                "-c".to_string(),
                "printf protocol-adapter".to_string(),
            ],
            ExecutionMode::NonInteractive,
        ),
        PermissionProfileSnapshot::read_only(),
    );
    request.approval_mode = ApprovalMode::Never;

    let response = adapter.exec_command(request)?;

    assert_eq!(
        response
            .runtime
            .as_ref()
            .map(|runtime| runtime.stdout.as_str()),
        Some("protocol-adapter")
    );
    Ok(())
}

#[test]
fn adapter_lists_and_gets_work_orders() -> Result<(), RuntimeError> {
    let runtime = AgentExecutionRuntime::default_local()?;
    let adapter = RuntimeProtocolAdapter::new(&runtime);
    let mut request = ExecCommandRequest::new(command(), PermissionProfileSnapshot::read_only());
    request.approval_mode = ApprovalMode::Never;

    let created = adapter.exec_command(request)?;
    let listed = adapter.list_work_orders()?;
    let fetched = adapter.get_work_order(WorkOrderIdRequest {
        work_order_id: created.work_order.id.clone(),
    })?;

    assert_eq!(listed.work_orders.len(), 1);
    assert_eq!(listed.work_orders[0].id, created.work_order.id);
    assert_eq!(fetched.work_order.id, created.work_order.id);
    Ok(())
}

#[test]
fn adapter_returns_runtime_snapshot() -> Result<(), RuntimeError> {
    let runtime = AgentExecutionRuntime::default_local()?;
    let adapter = RuntimeProtocolAdapter::new(&runtime);
    let mut request = ExecCommandRequest::new(command(), PermissionProfileSnapshot::read_only());
    request.approval_mode = ApprovalMode::Never;
    let created = adapter.exec_command(request)?;

    let snapshot = adapter.snapshot()?;

    assert_eq!(snapshot.work_orders.len(), 1);
    assert_eq!(snapshot.work_orders[0].id, created.work_order.id);
    assert!(snapshot.processes.is_empty());
    assert!(snapshot.background_terminals.is_empty());
    Ok(())
}

#[test]
fn adapter_exports_and_replaces_store_snapshot() -> Result<(), RuntimeError> {
    let runtime = AgentExecutionRuntime::default_local()?;
    let adapter = RuntimeProtocolAdapter::new(&runtime);
    let mut request = ExecCommandRequest::new(command(), PermissionProfileSnapshot::read_only());
    request.approval_mode = ApprovalMode::Never;
    let created = adapter.exec_command(request)?;

    let exported = adapter.work_order_store_snapshot()?;
    let restored = AgentExecutionRuntime::default_local()?;
    let restored_adapter = RuntimeProtocolAdapter::new(&restored);
    let ack =
        restored_adapter.replace_work_order_store_snapshot(WorkOrderStoreSnapshotRequest {
            snapshot: exported.snapshot,
        })?;
    let fetched = restored_adapter.get_work_order(WorkOrderIdRequest {
        work_order_id: created.work_order.id.clone(),
    })?;

    assert_eq!(ack, AckResponse::OK);
    assert_eq!(fetched.work_order.id, created.work_order.id);
    Ok(())
}

#[test]
fn adapter_returns_process_audit_records() -> Result<(), RuntimeError> {
    let runtime = AgentExecutionRuntime::default_local()?;
    let pending = runtime
        .store()
        .create(command(), PermissionProfileSnapshot::read_only())?;
    runtime.store().start(&pending.id)?;
    let process_id = ProcessId("proc-protocol".to_string());
    runtime.store().record_output_delta(
        &pending.id,
        process_id.clone(),
        aer_events::OutputStream::Stdout,
        "protocol-output",
    )?;
    runtime
        .store()
        .finish_running_process(&pending.id, process_id, 0)?;
    let adapter = RuntimeProtocolAdapter::new(&runtime);

    let scoped = adapter.work_order_process_records(WorkOrderIdRequest {
        work_order_id: pending.id,
    })?;
    let listed = adapter.list_process_records()?;

    let record = scoped
        .records
        .iter()
        .find(|record| record.stdout == "protocol-output")
        .expect("target process audit record is present");
    assert_eq!(record.exit_code, Some(0));
    assert_eq!(listed.records.len(), scoped.records.len());
    Ok(())
}

#[test]
fn adapter_resolves_approval_request() -> Result<(), RuntimeError> {
    let runtime = AgentExecutionRuntime::default_local()?;
    let pending = runtime
        .store()
        .create(command(), PermissionProfileSnapshot::read_only())?;
    runtime
        .store()
        .request_approval(&pending.id, "approval required")?;
    let adapter = RuntimeProtocolAdapter::new(&runtime);

    let before = adapter.approval_records(WorkOrderIdRequest {
        work_order_id: pending.id.clone(),
    })?;
    assert!(before.records.is_empty());

    let response = adapter.resolve_approval(ResolveApprovalRequest {
        work_order_id: pending.id.clone(),
        decision: ApprovalDecision::Denied,
        reason: Some("denied in protocol test".to_string()),
    })?;
    let after = adapter.approval_records(WorkOrderIdRequest {
        work_order_id: pending.id,
    })?;

    assert_eq!(
        response.work_order.status,
        aer_work_order::WorkOrderStatus::Denied
    );
    assert_eq!(after.records.len(), 1);
    assert_eq!(after.records[0].decision, ApprovalDecision::Denied);
    Ok(())
}

#[test]
fn adapter_runs_approved_command() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = AgentExecutionRuntime::default_local()?;
    let pending = runtime.store().create_with_sandbox_permissions(
        CommandRequest::new(
            "session-1",
            AbsolutePathBuf::try_from(std::env::current_dir().expect("current dir is available"))
                .expect("current dir is absolute"),
            vec![
                "/bin/sh".to_string(),
                "-c".to_string(),
                "printf protocol-approved".to_string(),
            ],
            ExecutionMode::NonInteractive,
        ),
        PermissionProfileSnapshot::read_only(),
        codex_protocol::models::SandboxPermissions::UseDefault,
    )?;
    runtime
        .store()
        .request_approval(&pending.id, "approval required")?;
    let adapter = RuntimeProtocolAdapter::new(&runtime);
    adapter.resolve_approval(ResolveApprovalRequest {
        work_order_id: pending.id.clone(),
        decision: ApprovalDecision::Approved,
        reason: Some("approved in adapter test".to_string()),
    })?;

    let response = adapter.run_approved_command(WorkOrderIdRequest {
        work_order_id: pending.id,
    })?;

    assert_eq!(
        response
            .runtime
            .as_ref()
            .map(|runtime| runtime.stdout.as_str()),
        Some("protocol-approved")
    );
    Ok(())
}

#[test]
fn adapter_runs_approved_process() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = AgentExecutionRuntime::default_local()?;
    let pending = runtime.store().create_with_sandbox_permissions(
        CommandRequest::new(
            "session-1",
            AbsolutePathBuf::try_from(std::env::current_dir().expect("current dir is available"))
                .expect("current dir is absolute"),
            vec!["/bin/echo".to_string(), "process-approved".to_string()],
            ExecutionMode::NonInteractive,
        ),
        PermissionProfileSnapshot::read_only(),
        codex_protocol::models::SandboxPermissions::UseDefault,
    )?;
    runtime
        .store()
        .request_approval(&pending.id, "approval required")?;
    let adapter = RuntimeProtocolAdapter::new(&runtime);
    adapter.resolve_approval(ResolveApprovalRequest {
        work_order_id: pending.id.clone(),
        decision: ApprovalDecision::Approved,
        reason: Some("approved in process adapter test".to_string()),
    })?;

    let response = adapter.run_approved_process(RunApprovedProcessRequest {
        work_order_id: pending.id,
        options: ProcessSpawnOptions::default(),
    })?;

    assert!(response.process.is_some());
    assert!(matches!(
        response.work_order.status,
        aer_work_order::WorkOrderStatus::Running | aer_work_order::WorkOrderStatus::Completed
    ));
    Ok(())
}
