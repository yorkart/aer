use aer_exec_policy::ApprovalMode;
use aer_exec_policy::PolicyAssessment;
use aer_exec_policy::PolicyAssessmentDecision;
use aer_exec_policy::PolicyAssessmentRequest;
use aer_exec_policy::assess_exec_policy;
use aer_work_order::CommandRequest;
use aer_work_order::InMemoryWorkOrderStore;
use aer_work_order::PermissionProfileSnapshot;
use aer_work_order::WorkOrder;
use aer_work_order::WorkOrderError;
use aer_work_order::WorkOrderId;
use codex_execpolicy::Policy;
use codex_protocol::models::SandboxPermissions;
use serde::Deserialize;
use serde::Serialize;
use thiserror::Error;

#[derive(Debug, Clone)]
pub struct ExecutionOrchestrator<R> {
    store: InMemoryWorkOrderStore,
    policy: Policy,
    runtime: R,
}

impl<R> ExecutionOrchestrator<R> {
    pub fn new(store: InMemoryWorkOrderStore, policy: Policy, runtime: R) -> Self {
        Self {
            store,
            policy,
            runtime,
        }
    }

    pub fn store(&self) -> &InMemoryWorkOrderStore {
        &self.store
    }

    pub fn policy(&self) -> &Policy {
        &self.policy
    }

    pub fn runtime(&self) -> &R {
        &self.runtime
    }
}

impl<R> ExecutionOrchestrator<R>
where
    R: ExecutionRuntime,
{
    pub fn submit(
        &self,
        request: ExecutionRequest,
    ) -> Result<ExecutionSubmission, ExecutionOrchestratorError> {
        let work_order = self.store.create_with_sandbox_permissions(
            request.command,
            request.permission_snapshot.clone(),
            request.sandbox_permissions,
        )?;
        let assessment = assess_exec_policy(PolicyAssessmentRequest {
            command: &work_order.request.argv,
            policy: &self.policy,
            approval_mode: request.approval_mode,
            permission_profile: &request.permission_snapshot.effective,
            sandbox_permissions: request.sandbox_permissions,
        });

        match assessment.decision {
            PolicyAssessmentDecision::Forbidden => {
                let reason = assessment
                    .reason
                    .clone()
                    .unwrap_or_else(|| "blocked by execution policy".to_string());
                let work_order = self.store.deny(&work_order.id, reason)?;
                Ok(ExecutionSubmission {
                    work_order,
                    assessment,
                    runtime: None,
                })
            }
            PolicyAssessmentDecision::Prompt => {
                let reason = assessment
                    .reason
                    .clone()
                    .unwrap_or_else(|| "approval required by execution policy".to_string());
                let work_order = self.store.request_approval(&work_order.id, reason)?;
                Ok(ExecutionSubmission {
                    work_order,
                    assessment,
                    runtime: None,
                })
            }
            PolicyAssessmentDecision::Allow => {
                self.store.start(&work_order.id)?;
                let runtime = match self.runtime.execute(
                    &work_order,
                    &assessment,
                    request.sandbox_permissions,
                ) {
                    Ok(runtime) => runtime,
                    Err(source) => {
                        let _ = self.store.fail(&work_order.id, Some(source.to_string()));
                        return Err(ExecutionOrchestratorError::Runtime(Box::new(source)));
                    }
                };
                let work_order = if runtime.exit_code == 0 {
                    self.store
                        .complete(&work_order.id, runtime.message.clone())?
                } else {
                    self.store.fail(&work_order.id, runtime.message.clone())?
                };
                Ok(ExecutionSubmission {
                    work_order,
                    assessment,
                    runtime: Some(runtime),
                })
            }
        }
    }

    pub fn run_approved(
        &self,
        id: &WorkOrderId,
    ) -> Result<ExecutionSubmission, ExecutionOrchestratorError> {
        let work_order = self.store.get(id)?;
        let assessment = PolicyAssessment {
            decision: PolicyAssessmentDecision::Allow,
            reason: None,
            evaluated_commands: vec![work_order.request.argv.clone()],
            used_complex_parsing: false,
            bypass_sandbox: false,
        };

        self.store.start(&work_order.id)?;
        let runtime =
            match self
                .runtime
                .execute(&work_order, &assessment, work_order.sandbox_permissions)
            {
                Ok(runtime) => runtime,
                Err(source) => {
                    let _ = self.store.fail(&work_order.id, Some(source.to_string()));
                    return Err(ExecutionOrchestratorError::Runtime(Box::new(source)));
                }
            };
        let work_order = if runtime.exit_code == 0 {
            self.store
                .complete(&work_order.id, runtime.message.clone())?
        } else {
            self.store.fail(&work_order.id, runtime.message.clone())?
        };

        Ok(ExecutionSubmission {
            work_order,
            assessment,
            runtime: Some(runtime),
        })
    }
}

#[derive(Debug, Clone)]
pub struct ExecutionRequest {
    pub command: CommandRequest,
    pub permission_snapshot: PermissionProfileSnapshot,
    pub approval_mode: ApprovalMode,
    pub sandbox_permissions: SandboxPermissions,
}

impl ExecutionRequest {
    pub fn new(command: CommandRequest, permission_snapshot: PermissionProfileSnapshot) -> Self {
        Self {
            command,
            permission_snapshot,
            approval_mode: ApprovalMode::OnRequest,
            sandbox_permissions: SandboxPermissions::UseDefault,
        }
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct RuntimeExecution {
    pub exit_code: i32,
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub stdout: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub stderr: String,
    pub output_truncated: bool,
}

pub trait ExecutionRuntime {
    type Error: std::error::Error + Send + Sync + 'static;

    fn execute(
        &self,
        work_order: &WorkOrder,
        assessment: &PolicyAssessment,
        sandbox_permissions: SandboxPermissions,
    ) -> Result<RuntimeExecution, Self::Error>;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct NoopRuntime;

impl ExecutionRuntime for NoopRuntime {
    type Error = std::convert::Infallible;

    fn execute(
        &self,
        _work_order: &WorkOrder,
        _assessment: &PolicyAssessment,
        _sandbox_permissions: SandboxPermissions,
    ) -> Result<RuntimeExecution, Self::Error> {
        Ok(RuntimeExecution {
            exit_code: 0,
            message: Some("no-op runtime completed".to_string()),
            stdout: String::new(),
            stderr: String::new(),
            output_truncated: false,
        })
    }
}

#[derive(Debug, Clone)]
pub struct ExecutionSubmission {
    pub work_order: WorkOrder,
    pub assessment: PolicyAssessment,
    pub runtime: Option<RuntimeExecution>,
}

#[derive(Debug, Error)]
pub enum ExecutionOrchestratorError {
    #[error(transparent)]
    WorkOrder(#[from] WorkOrderError),
    #[error("runtime failed: {0}")]
    Runtime(Box<dyn std::error::Error + Send + Sync>),
}

#[cfg(test)]
mod tests {
    use super::*;
    use aer_work_order::ExecutionMode;
    use aer_work_order::WorkOrderStatus;
    use codex_execpolicy::PolicyParser;
    use codex_utils_absolute_path::AbsolutePathBuf;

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
    fn submit_marks_work_order_failed_when_runtime_errors() -> Result<(), Box<dyn std::error::Error>>
    {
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
        let orchestrator =
            ExecutionOrchestrator::new(store.clone(), Policy::empty(), FailingRuntime);

        let error = orchestrator.run_approved(&work_order.id).unwrap_err();

        assert!(matches!(error, ExecutionOrchestratorError::Runtime(_)));
        assert_eq!(store.get(&work_order.id)?.status, WorkOrderStatus::Failed);
        Ok(())
    }
}
