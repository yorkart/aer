use aer_exec_policy::PolicyAssessment;
use aer_exec_policy::PolicyAssessmentDecision;
use aer_work_order::CommandRequest;
use aer_work_order::ExecutionMode;
use aer_work_order::PermissionProfileSnapshot;
use aer_work_order::WorkOrder;
use aer_work_order::WorkOrderStatus;
use codex_execpolicy::Policy;
use codex_execpolicy::PolicyParser;
use codex_protocol::models::SandboxPermissions;
use codex_utils_absolute_path::AbsolutePathBuf;
use thiserror::Error;

use crate::ExecutionOrchestrator;
use crate::ExecutionOrchestratorError;
use crate::ExecutionRequest;
use crate::ExecutionRuntime;
use crate::NoopRuntime;
use crate::RuntimeExecution;
use aer_work_order::InMemoryWorkOrderStore;

fn command(argv: &[&str]) -> Result<CommandRequest, Box<dyn std::error::Error>> {
    Ok(CommandRequest::new(
        "session-1",
        AbsolutePathBuf::try_from(std::env::current_dir()?)?,
        argv.iter().map(|part| (*part).to_string()).collect(),
        ExecutionMode::NonInteractive,
    ))
}

fn policy(source: &str) -> Result<Policy, codex_execpolicy::Error> {
    let mut parser = PolicyParser::new();
    parser.parse("test.rules", source)?;
    Ok(parser.build())
}

#[derive(Debug, Clone, Copy)]
struct FailingRuntime;

#[derive(Debug, Error)]
#[error("runtime unavailable")]
struct FailingRuntimeError;

impl ExecutionRuntime for FailingRuntime {
    type Error = FailingRuntimeError;

    fn execute(
        &self,
        _work_order: &WorkOrder,
        _assessment: &PolicyAssessment,
        _sandbox_permissions: SandboxPermissions,
    ) -> Result<RuntimeExecution, Self::Error> {
        Err(FailingRuntimeError)
    }
}

#[test]
fn allowed_command_runs_runtime_and_completes() -> Result<(), Box<dyn std::error::Error>> {
    let orchestrator = ExecutionOrchestrator::new(
        InMemoryWorkOrderStore::default(),
        policy(r#"prefix_rule(pattern = ["echo"], decision = "allow")"#)?,
        NoopRuntime,
    );
    let submission = orchestrator.submit(ExecutionRequest::new(
        command(&["echo", "hello"])?,
        PermissionProfileSnapshot::read_only(),
    ))?;

    assert_eq!(submission.work_order.status, WorkOrderStatus::Completed);
    assert_eq!(submission.runtime.map(|runtime| runtime.exit_code), Some(0));
    assert_eq!(
        submission.assessment.decision,
        PolicyAssessmentDecision::Allow
    );
    Ok(())
}

#[test]
fn submit_marks_work_order_failed_when_runtime_errors() -> Result<(), Box<dyn std::error::Error>> {
    let orchestrator = ExecutionOrchestrator::new(
        InMemoryWorkOrderStore::default(),
        policy(r#"prefix_rule(pattern = ["echo"], decision = "allow")"#)?,
        FailingRuntime,
    );

    let error = orchestrator
        .submit(ExecutionRequest::new(
            command(&["echo", "hello"])?,
            PermissionProfileSnapshot::read_only(),
        ))
        .unwrap_err();

    assert!(matches!(error, ExecutionOrchestratorError::Runtime(_)));
    let work_orders = orchestrator.store().list()?;
    assert_eq!(work_orders.len(), 1);
    assert_eq!(work_orders[0].status, WorkOrderStatus::Failed);
    Ok(())
}

#[test]
fn run_approved_marks_work_order_failed_when_runtime_errors()
-> Result<(), Box<dyn std::error::Error>> {
    let store = InMemoryWorkOrderStore::default();
    let work_order = store.create(
        command(&["echo", "hello"])?,
        PermissionProfileSnapshot::read_only(),
    )?;
    store.request_approval(&work_order.id, "needs approval")?;
    store.resolve_approval(&work_order.id, aer_events::ApprovalDecision::Approved, None)?;
    let orchestrator = ExecutionOrchestrator::new(store.clone(), Policy::empty(), FailingRuntime);

    let error = orchestrator.run_approved(&work_order.id).unwrap_err();

    assert!(matches!(error, ExecutionOrchestratorError::Runtime(_)));
    assert_eq!(store.get(&work_order.id)?.status, WorkOrderStatus::Failed);
    Ok(())
}

#[test]
fn forbidden_command_becomes_denied_work_order() -> Result<(), Box<dyn std::error::Error>> {
    let orchestrator = ExecutionOrchestrator::new(
        InMemoryWorkOrderStore::default(),
        policy(r#"prefix_rule(pattern = ["rm", "-rf"], decision = "forbidden")"#)?,
        NoopRuntime,
    );
    let submission = orchestrator.submit(ExecutionRequest::new(
        command(&["rm", "-rf", "/tmp/example"])?,
        PermissionProfileSnapshot::read_only(),
    ))?;

    assert_eq!(submission.work_order.status, WorkOrderStatus::Denied);
    assert!(submission.runtime.is_none());
    assert_eq!(
        submission.assessment.decision,
        PolicyAssessmentDecision::Forbidden
    );
    Ok(())
}

#[test]
fn prompt_command_waits_for_approval() -> Result<(), Box<dyn std::error::Error>> {
    let orchestrator = ExecutionOrchestrator::new(
        InMemoryWorkOrderStore::default(),
        policy(r#"prefix_rule(pattern = ["git", "push"], decision = "prompt")"#)?,
        NoopRuntime,
    );
    let submission = orchestrator.submit(ExecutionRequest::new(
        command(&["git", "push"])?,
        PermissionProfileSnapshot::read_only(),
    ))?;

    assert_eq!(
        submission.work_order.status,
        WorkOrderStatus::AwaitingApproval
    );
    assert!(submission.runtime.is_none());
    assert_eq!(
        submission.assessment.decision,
        PolicyAssessmentDecision::Prompt
    );
    Ok(())
}
