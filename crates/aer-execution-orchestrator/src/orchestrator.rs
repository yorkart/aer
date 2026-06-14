use aer_exec_policy::PolicyAssessment;
use aer_exec_policy::PolicyAssessmentDecision;
use aer_exec_policy::PolicyAssessmentRequest;
use aer_exec_policy::assess_exec_policy;
use aer_execution::ExecutionId;
use aer_execution::InMemoryExecutionStore;
use codex_execpolicy::Policy;

use crate::ExecutionOrchestratorError;
use crate::ExecutionRequest;
use crate::ExecutionRuntime;
use crate::ExecutionSubmission;

#[derive(Debug, Clone)]
pub struct ExecutionOrchestrator<R> {
    store: InMemoryExecutionStore,
    policy: Policy,
    runtime: R,
}

impl<R> ExecutionOrchestrator<R> {
    pub fn new(store: InMemoryExecutionStore, policy: Policy, runtime: R) -> Self {
        Self {
            store,
            policy,
            runtime,
        }
    }

    pub fn store(&self) -> &InMemoryExecutionStore {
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
        let execution = self.store.create_with_sandbox_permissions(
            request.command,
            request.permission_snapshot.clone(),
            request.sandbox_permissions,
        )?;
        let assessment = assess_exec_policy(PolicyAssessmentRequest {
            command: &execution.request.argv,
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
                let execution = self.store.deny(&execution.id, reason)?;
                Ok(ExecutionSubmission {
                    execution,
                    assessment,
                    runtime: None,
                })
            }
            PolicyAssessmentDecision::Prompt => {
                let reason = assessment
                    .reason
                    .clone()
                    .unwrap_or_else(|| "approval required by execution policy".to_string());
                let execution = self.store.request_approval(&execution.id, reason)?;
                Ok(ExecutionSubmission {
                    execution,
                    assessment,
                    runtime: None,
                })
            }
            PolicyAssessmentDecision::Allow => {
                self.store.start(&execution.id)?;
                let runtime =
                    match self
                        .runtime
                        .execute(&execution, &assessment, request.sandbox_permissions)
                    {
                        Ok(runtime) => runtime,
                        Err(source) => {
                            let _ = self.store.fail(&execution.id, Some(source.to_string()));
                            return Err(ExecutionOrchestratorError::Runtime(Box::new(source)));
                        }
                    };
                let execution = if runtime.exit_code == 0 {
                    self.store
                        .complete(&execution.id, runtime.message.clone())?
                } else {
                    self.store.fail(&execution.id, runtime.message.clone())?
                };
                Ok(ExecutionSubmission {
                    execution,
                    assessment,
                    runtime: Some(runtime),
                })
            }
        }
    }

    pub fn run_approved(
        &self,
        id: &ExecutionId,
    ) -> Result<ExecutionSubmission, ExecutionOrchestratorError> {
        let execution = self.store.get(id)?;
        let assessment = PolicyAssessment {
            decision: PolicyAssessmentDecision::Allow,
            reason: None,
            evaluated_commands: vec![execution.request.argv.clone()],
            used_complex_parsing: false,
            bypass_sandbox: false,
        };

        self.store.start(&execution.id)?;
        let runtime =
            match self
                .runtime
                .execute(&execution, &assessment, execution.sandbox_permissions)
            {
                Ok(runtime) => runtime,
                Err(source) => {
                    let _ = self.store.fail(&execution.id, Some(source.to_string()));
                    return Err(ExecutionOrchestratorError::Runtime(Box::new(source)));
                }
            };
        let execution = if runtime.exit_code == 0 {
            self.store
                .complete(&execution.id, runtime.message.clone())?
        } else {
            self.store.fail(&execution.id, runtime.message.clone())?
        };

        Ok(ExecutionSubmission {
            execution,
            assessment,
            runtime: Some(runtime),
        })
    }
}
