use aer_exec_policy::PolicyAssessment;
use aer_exec_policy::PolicyAssessmentDecision;
use aer_exec_policy::PolicyAssessmentRequest;
use aer_exec_policy::assess_exec_policy;
use aer_work_order::InMemoryWorkOrderStore;
use aer_work_order::WorkOrderId;
use codex_execpolicy::Policy;

use crate::ExecutionOrchestratorError;
use crate::ExecutionRequest;
use crate::ExecutionRuntime;
use crate::ExecutionSubmission;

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
