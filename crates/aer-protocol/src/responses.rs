use aer_exec_policy::PolicyAssessment;
use aer_execution::ApprovalRecord;
use aer_execution::Execution;
use aer_execution::ExecutionStoreSnapshot;
use aer_execution::ProcessAuditRecord;
use aer_execution_orchestrator::ExecutionSubmission;
use aer_execution_orchestrator::RuntimeExecution;
use aer_process_runtime::ManagedProcessOutput;
use aer_process_runtime::ManagedProcessSnapshot;
use agent_execution_runtime::ManagedSpawnSubmission;
use agent_execution_runtime::TerminalInfo;
use serde::Deserialize;
use serde::Serialize;

use crate::RuntimeEvent;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecCommandResponse {
    pub execution: Execution,
    pub assessment: PolicyAssessment,
    pub runtime: Option<RuntimeExecution>,
}

impl From<ExecutionSubmission> for ExecCommandResponse {
    fn from(value: ExecutionSubmission) -> Self {
        Self {
            execution: value.execution,
            assessment: value.assessment,
            runtime: value.runtime,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpawnProcessResponse {
    pub execution: Execution,
    pub assessment: PolicyAssessment,
    pub process: Option<ManagedProcessSnapshot>,
}

impl From<ManagedSpawnSubmission> for SpawnProcessResponse {
    fn from(value: ManagedSpawnSubmission) -> Self {
        Self {
            execution: value.execution,
            assessment: value.assessment,
            process: value.process,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessOutputResponse {
    pub output: ManagedProcessOutput,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessSnapshotResponse {
    pub process: ManagedProcessSnapshot,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListProcessesResponse {
    pub processes: Vec<ManagedProcessSnapshot>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListTerminalsResponse {
    pub terminals: Vec<TerminalInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeSnapshotResponse {
    pub executions: Vec<Execution>,
    pub processes: Vec<ManagedProcessSnapshot>,
    pub terminals: Vec<TerminalInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionResponse {
    pub execution: Execution,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListExecutionsResponse {
    pub executions: Vec<Execution>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionEventsResponse {
    pub events: Vec<RuntimeEvent>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionStoreSnapshotResponse {
    pub snapshot: ExecutionStoreSnapshot,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovalRecordsResponse {
    pub records: Vec<ApprovalRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessAuditRecordsResponse {
    pub records: Vec<ProcessAuditRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolveApprovalResponse {
    pub execution: Execution,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
pub struct AckResponse {
    pub ok: bool,
}

impl AckResponse {
    pub const OK: Self = Self { ok: true };
}
