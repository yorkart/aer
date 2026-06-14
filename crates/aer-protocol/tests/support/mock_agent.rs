use std::error::Error;

use aer_protocol::ApprovalRecordsResponse;
use aer_protocol::ExecCommandRequest;
use aer_protocol::ExecCommandResponse;
use aer_protocol::FileDeltaSet;
use aer_protocol::PermissionProfileSnapshot;
use aer_protocol::ProcessAuditRecordsResponse;
use aer_protocol::ProcessIdRequest;
use aer_protocol::ResolveApprovalRequest;
use aer_protocol::ResolveApprovalResponse;
use aer_protocol::RunApprovedProcessRequest;
use aer_protocol::RuntimeProtocolAdapter;
use aer_protocol::SessionDiffLedger;
use aer_protocol::SpawnProcessRequest;
use aer_protocol::SpawnProcessResponse;
use aer_protocol::TurnId;
use aer_protocol::WorkOrderEventsResponse;
use aer_protocol::WorkOrderIdRequest;
use aer_protocol::WorkOrderResponse;
use aer_protocol::WriteStdinRequest;
use aer_work_order::CommandRequest;
use aer_work_order::ExecutionMode;
use aer_work_order::SessionId;
use agent_execution_runtime::AgentExecutionRuntime;
use agent_execution_runtime::RuntimeConfig;
use codex_apply_patch::apply_patch;
use codex_exec_server::LOCAL_FS;
use codex_execpolicy::PolicyParser;
use codex_utils_absolute_path::AbsolutePathBuf;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone)]
pub struct ToolCall {
    pub name: String,
    pub arguments: Value,
}

impl ToolCall {
    pub fn new(name: impl Into<String>, arguments: Value) -> Self {
        Self {
            name: name.into(),
            arguments,
        }
    }
}

pub struct MockAgentSession {
    runtime: AgentExecutionRuntime,
    permission_snapshot: PermissionProfileSnapshot,
    session_id: SessionId,
    cwd: AbsolutePathBuf,
    diff_ledger: SessionDiffLedger,
}

impl MockAgentSession {
    pub fn new(cwd: AbsolutePathBuf) -> Result<Self, Box<dyn Error>> {
        let mut parser = PolicyParser::new();
        parser.parse(
            "agent.rules",
            r#"prefix_rule(pattern = ["/bin/echo"], decision = "prompt")"#,
        )?;
        let runtime = AgentExecutionRuntime::new(RuntimeConfig {
            policy: parser.build(),
            ..RuntimeConfig::default()
        })?;
        let session_id = SessionId("agent-session-1".to_string());
        let diff_ledger = SessionDiffLedger::with_environment_display_roots([(
            "local".to_string(),
            cwd.to_path_buf(),
        )]);

        Ok(Self {
            runtime,
            permission_snapshot: PermissionProfileSnapshot::read_only(),
            session_id,
            cwd,
            diff_ledger,
        })
    }

    pub fn command(&self, argv: &[&str], execution_mode: ExecutionMode) -> CommandRequest {
        CommandRequest::new(
            self.session_id.0.clone(),
            self.cwd.clone(),
            argv.iter().map(|arg| (*arg).to_string()).collect(),
            execution_mode,
        )
    }

    pub fn permission_snapshot(&self) -> &PermissionProfileSnapshot {
        &self.permission_snapshot
    }

    pub fn diff_ledger(&self) -> &SessionDiffLedger {
        &self.diff_ledger
    }

    pub fn run_turn(
        &mut self,
        turn_id: &str,
        calls: Vec<ToolCall>,
    ) -> Result<Vec<Value>, Box<dyn Error>> {
        calls
            .into_iter()
            .map(|call| self.invoke_tool(turn_id, call))
            .collect()
    }

    fn adapter(&self) -> RuntimeProtocolAdapter<'_> {
        RuntimeProtocolAdapter::new(&self.runtime)
    }

    fn invoke_tool(&mut self, turn_id: &str, call: ToolCall) -> Result<Value, Box<dyn Error>> {
        match call.name.as_str() {
            "exec_command" => self.route::<ExecCommandRequest, ExecCommandResponse, _>(
                call.arguments,
                |adapter, request| adapter.exec_command(request),
            ),
            "run_approved_command" => self.route::<WorkOrderIdRequest, ExecCommandResponse, _>(
                call.arguments,
                |adapter, request| adapter.run_approved_command(request),
            ),
            "spawn_process" => self.route::<SpawnProcessRequest, SpawnProcessResponse, _>(
                call.arguments,
                |adapter, request| adapter.spawn_process(request),
            ),
            "run_approved_process" => self
                .route::<RunApprovedProcessRequest, SpawnProcessResponse, _>(
                    call.arguments,
                    |adapter, request| adapter.run_approved_process(request),
                ),
            "resolve_approval" => self.route::<ResolveApprovalRequest, ResolveApprovalResponse, _>(
                call.arguments,
                |adapter, request| adapter.resolve_approval(request),
            ),
            "write_stdin" => self.route::<WriteStdinRequest, aer_protocol::AckResponse, _>(
                call.arguments,
                |adapter, request| adapter.write_stdin(request),
            ),
            "close_stdin" => self.route::<ProcessIdRequest, aer_protocol::AckResponse, _>(
                call.arguments,
                |adapter, request| adapter.close_stdin(request),
            ),
            "read_process_output" => self
                .route::<ProcessIdRequest, aer_protocol::ProcessOutputResponse, _>(
                    call.arguments,
                    |adapter, request| adapter.read_process_output(request),
                ),
            "get_work_order" => self.route::<WorkOrderIdRequest, WorkOrderResponse, _>(
                call.arguments,
                |adapter, request| adapter.get_work_order(request),
            ),
            "work_order_events" => self.route::<WorkOrderIdRequest, WorkOrderEventsResponse, _>(
                call.arguments,
                |adapter, request| adapter.work_order_events(request),
            ),
            "work_order_process_records" => self
                .route::<WorkOrderIdRequest, ProcessAuditRecordsResponse, _>(
                    call.arguments,
                    |adapter, request| adapter.work_order_process_records(request),
                ),
            "approval_records" => self.route::<WorkOrderIdRequest, ApprovalRecordsResponse, _>(
                call.arguments,
                |adapter, request| adapter.approval_records(request),
            ),
            "apply_patch" => self.apply_patch_tool(turn_id, call.arguments),
            other => Err(format!("unsupported tool call: {other}").into()),
        }
    }

    fn route<Req, Resp, F>(&self, arguments: Value, handler: F) -> Result<Value, Box<dyn Error>>
    where
        Req: for<'de> Deserialize<'de>,
        Resp: Serialize,
        F: FnOnce(
            RuntimeProtocolAdapter<'_>,
            Req,
        ) -> Result<Resp, agent_execution_runtime::RuntimeError>,
    {
        let request: Req = serde_json::from_value(arguments)?;
        let response = handler(self.adapter(), request)?;
        Ok(serde_json::to_value(response)?)
    }

    fn apply_patch_tool(
        &mut self,
        turn_id: &str,
        arguments: Value,
    ) -> Result<Value, Box<dyn Error>> {
        let request: ApplyPatchToolRequest = serde_json::from_value(arguments)?;
        let tokio = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let delta = tokio.block_on(async {
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            apply_patch(
                request.patch.as_str(),
                &self.cwd,
                &mut stdout,
                &mut stderr,
                LOCAL_FS.as_ref(),
                None,
            )
            .await
            .map_err(|failure| failure.into_parts().0)
        })?;
        let delta = FileDeltaSet::from(delta);
        self.diff_ledger
            .record_delta(self.session_id.0.as_str(), turn_id, "local", &delta);
        let turn_diff = self
            .diff_ledger
            .turn_diff(
                &aer_protocol::DiffSessionId::from(self.session_id.0.as_str()),
                &TurnId::from(turn_id),
            )
            .ok_or("turn diff was not recorded")?;
        Ok(serde_json::to_value(ApplyPatchToolResponse { turn_diff })?)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ApplyPatchToolRequest {
    patch: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplyPatchToolResponse {
    pub turn_diff: String,
}
