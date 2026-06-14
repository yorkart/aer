use serde::Deserialize;
use serde::Serialize;

#[derive(Debug, Clone, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub struct EventId(pub String);

#[derive(Debug, Clone, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub struct WorkOrderId(pub String);

#[derive(Debug, Clone, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub struct ProcessId(pub String);

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct RuntimeEvent {
    pub id: EventId,
    pub sequence: u64,
    pub timestamp_ms: u128,
    pub work_order_id: Option<WorkOrderId>,
    pub payload: RuntimeEventPayload,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RuntimeEventPayload {
    Begin {
        status: String,
    },
    StatusChanged {
        status: String,
    },
    ApprovalRequested {
        reason: String,
    },
    ApprovalResolved {
        decision: ApprovalDecision,
        reason: Option<String>,
    },
    ProcessState {
        process_id: ProcessId,
        state: String,
    },
    OutputDelta {
        process_id: ProcessId,
        stream: OutputStream,
        text: String,
    },
    End {
        status: String,
        message: Option<String>,
    },
    Denied {
        reason: String,
    },
    Timeout,
    ResourceLimit {
        resource: String,
        limit: String,
    },
    Cancelled {
        reason: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalDecision {
    Approved,
    Denied,
}

#[derive(Debug, Clone, Copy, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputStream {
    Stdout,
    Stderr,
}

pub fn unix_timestamp_ms() -> u128 {
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(duration) => duration.as_millis(),
        Err(_) => 0,
    }
}
