use codex_execpolicy::Decision;
use codex_execpolicy::Policy;
use codex_protocol::models::PermissionProfile;
use codex_protocol::models::SandboxPermissions;
use serde::Deserialize;
use serde::Serialize;

#[derive(Debug, Clone, Copy, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalMode {
    Never,
    OnRequest,
    OnFailure,
    UnlessTrusted,
}

#[derive(Debug, Clone, Copy, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyAssessmentDecision {
    Allow,
    Prompt,
    Forbidden,
}

impl From<Decision> for PolicyAssessmentDecision {
    fn from(value: Decision) -> Self {
        match value {
            Decision::Allow => Self::Allow,
            Decision::Prompt => Self::Prompt,
            Decision::Forbidden => Self::Forbidden,
        }
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct PolicyAssessment {
    pub decision: PolicyAssessmentDecision,
    pub reason: Option<String>,
    pub evaluated_commands: Vec<Vec<String>>,
    pub used_complex_parsing: bool,
    pub bypass_sandbox: bool,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub(crate) struct ExecPolicyCommands {
    pub(crate) commands: Vec<Vec<String>>,
    pub(crate) used_complex_parsing: bool,
}

#[derive(Debug, Clone)]
pub struct PolicyAssessmentRequest<'a> {
    pub command: &'a [String],
    pub policy: &'a Policy,
    pub approval_mode: ApprovalMode,
    pub permission_profile: &'a PermissionProfile,
    pub sandbox_permissions: SandboxPermissions,
}
