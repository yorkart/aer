pub use aer_events as events;
pub use aer_exec_policy as exec_policy;
pub use aer_execution_orchestrator as orchestrator;
pub use aer_process_runtime as process_runtime;
pub use aer_work_order as work_order;
pub use codex_protocol as permission_profile;

pub mod prelude {
    pub use aer_events::ApprovalDecision;
    pub use aer_events::KernelEvent;
    pub use aer_exec_policy::ApprovalMode;
    pub use aer_exec_policy::PolicyAssessment;
    pub use aer_exec_policy::PolicyAssessmentDecision;
    pub use aer_execution_orchestrator::ExecutionOrchestrator;
    pub use aer_execution_orchestrator::NoopRuntime;
    pub use aer_execution_orchestrator::RuntimeExecution;
    pub use aer_process_runtime::LocalProcessManager;
    pub use aer_process_runtime::LocalProcessRuntime;
    pub use aer_process_runtime::LocalProcessRuntimeConfig;
    pub use aer_process_runtime::ManagedProcessMode;
    pub use aer_process_runtime::ManagedProcessOutput;
    pub use aer_process_runtime::ManagedProcessSnapshot;
    pub use aer_process_runtime::ManagedProcessStatus;
    pub use aer_process_runtime::SpawnBackgroundOptions;
    pub use aer_process_runtime::TerminalSize;
    pub use aer_work_order::CommandRequest;
    pub use aer_work_order::InMemoryWorkOrderStore;
    pub use aer_work_order::PermissionProfileSnapshot;
    pub use aer_work_order::WorkOrder;
    pub use aer_work_order::WorkOrderStatus;
}
