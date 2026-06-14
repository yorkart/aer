use aer_exec_policy::PolicyAssessment;
use aer_execution_orchestrator::ExecutionSubmission;
use aer_execution_orchestrator::RuntimeExecution;
use aer_process_runtime::ManagedProcessOutput;
use aer_process_runtime::ManagedProcessSnapshot;
use aer_work_order::ApprovalRecord;
use aer_work_order::ProcessAuditRecord;
use aer_work_order::WorkOrder;
use aer_work_order::WorkOrderStoreSnapshot;
use agent_execution_runtime::BackgroundSpawnSubmission;
use agent_execution_runtime::BackgroundTerminalInfo;
use serde::Deserialize;
use serde::Serialize;

use crate::RuntimeEvent;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecCommandResponse {
    pub work_order: WorkOrder,
    pub assessment: PolicyAssessment,
    pub runtime: Option<RuntimeExecution>,
}

impl From<ExecutionSubmission> for ExecCommandResponse {
    fn from(value: ExecutionSubmission) -> Self {
        Self {
            work_order: value.work_order,
            assessment: value.assessment,
            runtime: value.runtime,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpawnProcessResponse {
    pub work_order: WorkOrder,
    pub assessment: PolicyAssessment,
    pub process: Option<ManagedProcessSnapshot>,
}

impl From<BackgroundSpawnSubmission> for SpawnProcessResponse {
    fn from(value: BackgroundSpawnSubmission) -> Self {
        Self {
            work_order: value.work_order,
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
pub struct ListBackgroundTerminalsResponse {
    pub terminals: Vec<BackgroundTerminalInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeSnapshotResponse {
    pub work_orders: Vec<WorkOrder>,
    pub processes: Vec<ManagedProcessSnapshot>,
    pub background_terminals: Vec<BackgroundTerminalInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkOrderResponse {
    pub work_order: WorkOrder,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListWorkOrdersResponse {
    pub work_orders: Vec<WorkOrder>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkOrderEventsResponse {
    pub events: Vec<RuntimeEvent>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkOrderStoreSnapshotResponse {
    pub snapshot: WorkOrderStoreSnapshot,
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
    pub work_order: WorkOrder,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
pub struct AckResponse {
    pub ok: bool,
}

impl AckResponse {
    pub const OK: Self = Self { ok: true };
}
