mod support;

use aer_events::ApprovalDecision;
use aer_protocol::ApprovalMode;
use aer_protocol::CommandRequest;
use aer_protocol::DiffSessionId;
use aer_protocol::ExecCommandResponse;
use aer_protocol::ProcessSpawnOptions;
use aer_protocol::ProtocolTerminalSize;
use aer_protocol::ResolveApprovalResponse;
use aer_protocol::SessionDiffSnapshot;
use aer_protocol::SpawnProcessResponse;
use aer_protocol::WorkOrderEventsResponse;
use aer_protocol::WorkOrderResponse;
use aer_work_order::ExecutionMode;
use aer_work_order::WorkOrderStatus;
use codex_protocol::models::SandboxPermissions;
use codex_utils_absolute_path::AbsolutePathBuf;
use serde_json::json;
use support::mock_agent::ApplyPatchToolResponse;
use support::mock_agent::MockAgentSession;
use support::mock_agent::ToolCall;

fn command_json(
    session: &MockAgentSession,
    argv: &[&str],
    execution_mode: ExecutionMode,
) -> CommandRequest {
    session.command(argv, execution_mode)
}

fn exec_request_json(
    session: &MockAgentSession,
    argv: &[&str],
    approval_mode: ApprovalMode,
) -> serde_json::Value {
    json!({
        "command": command_json(session, argv, ExecutionMode::NonInteractive),
        "permission_snapshot": session.permission_snapshot(),
        "approval_mode": approval_mode,
        "sandbox_permissions": SandboxPermissions::UseDefault,
    })
}

fn spawn_request_json(
    session: &MockAgentSession,
    argv: &[&str],
    approval_mode: ApprovalMode,
) -> serde_json::Value {
    json!({
        "command": command_json(session, argv, ExecutionMode::NonInteractive),
        "permission_snapshot": session.permission_snapshot(),
        "approval_mode": approval_mode,
        "sandbox_permissions": SandboxPermissions::UseDefault,
        "options": ProcessSpawnOptions {
            mode: aer_protocol::ManagedProcessMode::Pipe,
            terminal_size: ProtocolTerminalSize::default(),
        },
    })
}

fn session_snapshot(agent: &MockAgentSession) -> SessionDiffSnapshot {
    agent
        .diff_ledger()
        .session_snapshot(&DiffSessionId::from("agent-session-1"))
        .expect("session diff snapshot exists")
}

#[test]
fn mock_agent_routes_apply_patch_and_records_session_diff() -> Result<(), Box<dyn std::error::Error>>
{
    let tempdir = tempfile::tempdir()?;
    let cwd = AbsolutePathBuf::try_from(tempdir.path().to_path_buf())?;
    let mut agent = MockAgentSession::new(cwd)?;

    let turn_1 = agent.run_turn(
        "turn-1",
        vec![ToolCall::new(
            "apply_patch",
            json!({
                "patch": "*** Begin Patch\n*** Add File: notes.txt\n+alpha\n*** End Patch\n",
            }),
        )],
    )?;
    let turn_1_result: ApplyPatchToolResponse = serde_json::from_value(turn_1[0].clone())?;
    assert!(
        turn_1_result
            .turn_diff
            .contains("diff --git a/notes.txt b/notes.txt")
    );
    assert!(turn_1_result.turn_diff.contains("+alpha"));

    let turn_2 = agent.run_turn(
        "turn-2",
        vec![ToolCall::new(
            "apply_patch",
            json!({
                "patch": "*** Begin Patch\n*** Update File: notes.txt\n@@\n-alpha\n+alpha\n+beta\n*** End Patch\n",
            }),
        )],
    )?;
    let turn_2_result: ApplyPatchToolResponse = serde_json::from_value(turn_2[0].clone())?;
    assert!(turn_2_result.turn_diff.contains("+beta"));

    let snapshot = session_snapshot(&agent);
    assert_eq!(snapshot.turns.len(), 2);
    let net_diff = snapshot.net_diff.expect("session net diff exists");
    assert!(net_diff.contains("+alpha"));
    assert!(net_diff.contains("+beta"));
    Ok(())
}

#[test]
fn mock_agent_rejects_unknown_tool_call() -> Result<(), Box<dyn std::error::Error>> {
    let tempdir = tempfile::tempdir()?;
    let cwd = AbsolutePathBuf::try_from(tempdir.path().to_path_buf())?;
    let mut agent = MockAgentSession::new(cwd)?;

    let error = agent
        .run_turn("turn-1", vec![ToolCall::new("not_a_real_tool", json!({}))])
        .expect_err("unknown tools should be rejected");
    assert!(error.to_string().contains("unsupported tool call"));
    Ok(())
}

#[cfg(unix)]
mod unix {
    use super::*;
    use aer_events::RuntimeEventPayload;
    use aer_protocol::ProcessAuditRecordsResponse;
    use aer_protocol::ProcessIdRequest;
    use aer_protocol::WriteStdinRequest;

    #[test]
    fn command_approval_and_background_process_flow() -> Result<(), Box<dyn std::error::Error>> {
        let tempdir = tempfile::tempdir()?;
        let cwd = AbsolutePathBuf::try_from(tempdir.path().to_path_buf())?;
        let mut agent = MockAgentSession::new(cwd)?;

        let results = agent.run_turn(
            "turn-1",
            vec![
                ToolCall::new(
                    "exec_command",
                    exec_request_json(
                        &agent,
                        &["/bin/sh", "-c", "printf tool-call-ok"],
                        ApprovalMode::Never,
                    ),
                ),
                ToolCall::new(
                    "exec_command",
                    exec_request_json(
                        &agent,
                        &["/bin/echo", "needs-approval"],
                        ApprovalMode::OnRequest,
                    ),
                ),
            ],
        )?;
        let allowed: ExecCommandResponse = serde_json::from_value(results[0].clone())?;
        assert_eq!(allowed.work_order.status, WorkOrderStatus::Completed);
        assert_eq!(
            allowed
                .runtime
                .as_ref()
                .map(|runtime| runtime.stdout.as_str()),
            Some("tool-call-ok")
        );

        let pending: ExecCommandResponse = serde_json::from_value(results[1].clone())?;
        assert_eq!(pending.work_order.status, WorkOrderStatus::AwaitingApproval);
        assert!(pending.runtime.is_none());

        let approval_results = agent.run_turn(
            "turn-2",
            vec![
                ToolCall::new(
                    "resolve_approval",
                    json!({
                        "work_order_id": pending.work_order.id,
                        "decision": ApprovalDecision::Approved,
                        "reason": "simulated user approval",
                    }),
                ),
                ToolCall::new(
                    "run_approved_command",
                    json!({
                        "work_order_id": pending.work_order.id,
                    }),
                ),
                ToolCall::new(
                    "work_order_events",
                    json!({
                        "work_order_id": pending.work_order.id,
                    }),
                ),
            ],
        )?;
        let approved: ResolveApprovalResponse =
            serde_json::from_value(approval_results[0].clone())?;
        assert_eq!(approved.work_order.status, WorkOrderStatus::Approved);

        let rerun: ExecCommandResponse = serde_json::from_value(approval_results[1].clone())?;
        assert_eq!(rerun.work_order.status, WorkOrderStatus::Completed);
        assert_eq!(
            rerun
                .runtime
                .as_ref()
                .map(|runtime| runtime.stdout.as_str()),
            Some("needs-approval\n")
        );

        let events: WorkOrderEventsResponse = serde_json::from_value(approval_results[2].clone())?;
        assert!(
            events.events.iter().any(|event| matches!(
                event.payload,
                RuntimeEventPayload::ApprovalRequested { .. }
            ))
        );
        assert!(
            events
                .events
                .iter()
                .any(|event| matches!(event.payload, RuntimeEventPayload::ApprovalResolved { .. }))
        );

        let process_results = agent.run_turn(
            "turn-3",
            vec![ToolCall::new(
                "spawn_process",
                spawn_request_json(
                    &agent,
                    &[
                        "/bin/sh",
                        "-c",
                        "read line; printf \"background:%s\" \"$line\"",
                    ],
                    ApprovalMode::Never,
                ),
            )],
        )?;
        let spawned: SpawnProcessResponse = serde_json::from_value(process_results[0].clone())?;
        let process = spawned.process.expect("background process is spawned");

        let stdin_results = agent.run_turn(
            "turn-4",
            vec![
                ToolCall::new(
                    "write_stdin",
                    serde_json::to_value(WriteStdinRequest {
                        process_id: process.id.clone(),
                        bytes: b"tool-input\n".to_vec(),
                    })?,
                ),
                ToolCall::new(
                    "close_stdin",
                    serde_json::to_value(ProcessIdRequest {
                        process_id: process.id.clone(),
                    })?,
                ),
            ],
        )?;
        assert_eq!(stdin_results.len(), 2);

        let mut output = String::new();
        let mut work_order = None;
        let mut audit = None;
        for _ in 0..50 {
            let turn_results = agent.run_turn(
                "turn-5",
                vec![
                    ToolCall::new(
                        "read_process_output",
                        serde_json::to_value(ProcessIdRequest {
                            process_id: process.id.clone(),
                        })?,
                    ),
                    ToolCall::new(
                        "get_work_order",
                        json!({
                            "work_order_id": spawned.work_order.id,
                        }),
                    ),
                    ToolCall::new(
                        "work_order_process_records",
                        json!({
                            "work_order_id": spawned.work_order.id,
                        }),
                    ),
                ],
            )?;
            let process_output: aer_protocol::ProcessOutputResponse =
                serde_json::from_value(turn_results[0].clone())?;
            output = process_output.output.stdout;
            let current_work_order: WorkOrderResponse =
                serde_json::from_value(turn_results[1].clone())?;
            let current_audit: ProcessAuditRecordsResponse =
                serde_json::from_value(turn_results[2].clone())?;
            if output.contains("background:tool-input")
                && current_work_order.work_order.status == WorkOrderStatus::Completed
                && current_audit
                    .records
                    .first()
                    .and_then(|record| record.exit_code)
                    == Some(0)
            {
                work_order = Some(current_work_order);
                audit = Some(current_audit);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }

        assert!(output.contains("background:tool-input"));
        let work_order = work_order.expect("background work order should complete");
        assert_eq!(work_order.work_order.status, WorkOrderStatus::Completed);
        let audit = audit.expect("background process audit should be available");
        assert_eq!(audit.records.len(), 1);
        assert!(audit.records[0].stdout.contains("background:tool-input"));
        assert_eq!(audit.records[0].exit_code, Some(0));
        assert_eq!(audit.records[0].last_state.as_deref(), Some("exited:0"));
        Ok(())
    }

    #[test]
    fn approved_background_process_flow() -> Result<(), Box<dyn std::error::Error>> {
        let tempdir = tempfile::tempdir()?;
        let cwd = AbsolutePathBuf::try_from(tempdir.path().to_path_buf())?;
        let mut agent = MockAgentSession::new(cwd)?;

        let results = agent.run_turn(
            "turn-1",
            vec![ToolCall::new(
                "spawn_process",
                spawn_request_json(
                    &agent,
                    &["/bin/echo", "approved-bg"],
                    ApprovalMode::OnRequest,
                ),
            )],
        )?;
        let pending: SpawnProcessResponse = serde_json::from_value(results[0].clone())?;
        assert_eq!(pending.work_order.status, WorkOrderStatus::AwaitingApproval);
        assert!(pending.process.is_none());

        let approval_results = agent.run_turn(
            "turn-2",
            vec![
                ToolCall::new(
                    "resolve_approval",
                    json!({
                        "work_order_id": pending.work_order.id,
                        "decision": ApprovalDecision::Approved,
                        "reason": "simulated user approval",
                    }),
                ),
                ToolCall::new(
                    "run_approved_process",
                    json!({
                        "work_order_id": pending.work_order.id,
                        "options": ProcessSpawnOptions {
                            mode: aer_protocol::ManagedProcessMode::Pipe,
                            terminal_size: ProtocolTerminalSize::default(),
                        },
                    }),
                ),
            ],
        )?;
        let approved: ResolveApprovalResponse =
            serde_json::from_value(approval_results[0].clone())?;
        assert_eq!(approved.work_order.status, WorkOrderStatus::Approved);
        let started: SpawnProcessResponse = serde_json::from_value(approval_results[1].clone())?;

        let process = started.process.expect("approved process is spawned");
        let mut output = String::new();
        let mut work_order = None;
        for _ in 0..50 {
            let turn_results = agent.run_turn(
                "turn-3",
                vec![
                    ToolCall::new(
                        "read_process_output",
                        serde_json::to_value(ProcessIdRequest {
                            process_id: process.id.clone(),
                        })?,
                    ),
                    ToolCall::new(
                        "get_work_order",
                        json!({
                            "work_order_id": started.work_order.id,
                        }),
                    ),
                ],
            )?;
            let process_output: aer_protocol::ProcessOutputResponse =
                serde_json::from_value(turn_results[0].clone())?;
            output = process_output.output.stdout;
            let current_work_order: WorkOrderResponse =
                serde_json::from_value(turn_results[1].clone())?;
            if output.contains("approved-bg")
                && current_work_order.work_order.status == WorkOrderStatus::Completed
            {
                work_order = Some(current_work_order);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(output.contains("approved-bg"));
        let work_order = work_order.expect("approved background work order should complete");
        assert_eq!(work_order.work_order.status, WorkOrderStatus::Completed);
        Ok(())
    }
}
