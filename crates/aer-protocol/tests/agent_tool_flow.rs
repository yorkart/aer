#[cfg(unix)]
mod unix {
    use aer_events::RuntimeEventPayload;
    use aer_protocol::ApprovalDecision;
    use aer_protocol::ApprovalMode;
    use aer_protocol::ExecCommandRequest;
    use aer_protocol::FileDeltaSet;
    use aer_protocol::ManagedProcessMode;
    use aer_protocol::PermissionProfileSnapshot;
    use aer_protocol::ProcessIdRequest;
    use aer_protocol::ProcessSpawnOptions;
    use aer_protocol::ProtocolTerminalSize;
    use aer_protocol::ResolveApprovalRequest;
    use aer_protocol::RunApprovedProcessRequest;
    use aer_protocol::RuntimeProtocolAdapter;
    use aer_protocol::SessionDiffLedger;
    use aer_protocol::SpawnProcessRequest;
    use aer_protocol::TurnId;
    use aer_protocol::WorkOrderIdRequest;
    use aer_protocol::WriteStdinRequest;
    use aer_work_order::CommandRequest;
    use aer_work_order::ExecutionMode;
    use aer_work_order::SessionId;
    use aer_work_order::WorkOrderStatus;
    use agent_execution_runtime::AgentExecutionRuntime;
    use agent_execution_runtime::RuntimeConfig;
    use agent_execution_runtime::RuntimeError;
    use codex_apply_patch::apply_patch;
    use codex_exec_server::LOCAL_FS;
    use codex_execpolicy::PolicyParser;
    use codex_protocol::models::SandboxPermissions;
    use codex_utils_absolute_path::AbsolutePathBuf;

    struct SimulatedAgent {
        runtime: AgentExecutionRuntime,
        permission_snapshot: PermissionProfileSnapshot,
        session_id: SessionId,
        cwd: AbsolutePathBuf,
        diff_ledger: SessionDiffLedger,
    }

    impl SimulatedAgent {
        fn new(cwd: AbsolutePathBuf) -> Result<Self, Box<dyn std::error::Error>> {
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

        fn adapter(&self) -> RuntimeProtocolAdapter<'_> {
            RuntimeProtocolAdapter::new(&self.runtime)
        }

        fn command(&self, argv: &[&str], execution_mode: ExecutionMode) -> CommandRequest {
            CommandRequest::new(
                self.session_id.0.clone(),
                self.cwd.clone(),
                argv.iter().map(|arg| (*arg).to_string()).collect(),
                execution_mode,
            )
        }

        fn exec(
            &self,
            argv: &[&str],
            approval_mode: ApprovalMode,
        ) -> Result<aer_protocol::ExecCommandResponse, RuntimeError> {
            let mut request = ExecCommandRequest::new(
                self.command(argv, ExecutionMode::NonInteractive),
                self.permission_snapshot.clone(),
            );
            request.approval_mode = approval_mode;
            request.sandbox_permissions = SandboxPermissions::UseDefault;
            self.adapter().exec_command(request)
        }

        fn spawn_pipe(
            &self,
            argv: &[&str],
            approval_mode: ApprovalMode,
        ) -> Result<aer_protocol::SpawnProcessResponse, RuntimeError> {
            let mut request = SpawnProcessRequest::new(
                self.command(argv, ExecutionMode::NonInteractive),
                self.permission_snapshot.clone(),
            );
            request.approval_mode = approval_mode;
            request.sandbox_permissions = SandboxPermissions::UseDefault;
            request.options = ProcessSpawnOptions {
                mode: ManagedProcessMode::Pipe,
                terminal_size: ProtocolTerminalSize::default(),
            };
            self.adapter().spawn_process(request)
        }

        fn approve(
            &self,
            work_order_id: aer_protocol::WorkOrderId,
        ) -> Result<aer_protocol::ResolveApprovalResponse, RuntimeError> {
            self.adapter().resolve_approval(ResolveApprovalRequest {
                work_order_id,
                decision: ApprovalDecision::Approved,
                reason: Some("simulated user approval".to_string()),
            })
        }

        async fn apply_patch_tool(
            &mut self,
            turn_id: &str,
            patch: &str,
        ) -> Result<String, Box<dyn std::error::Error>> {
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            let delta = apply_patch(
                patch,
                &self.cwd,
                &mut stdout,
                &mut stderr,
                LOCAL_FS.as_ref(),
                None,
            )
            .await
            .map_err(|failure| failure.into_parts().0)?;
            let delta = FileDeltaSet::from(delta);
            self.diff_ledger
                .record_delta("agent-session-1", turn_id, "local", &delta);
            self.diff_ledger
                .turn_diff(
                    &aer_protocol::DiffSessionId::from("agent-session-1"),
                    &TurnId::from(turn_id),
                )
                .ok_or_else(|| "turn diff was not recorded".into())
        }
    }

    #[test]
    fn command_approval_and_background_process_flow() -> Result<(), Box<dyn std::error::Error>> {
        let tempdir = tempfile::tempdir()?;
        let cwd = AbsolutePathBuf::try_from(tempdir.path().to_path_buf())?;
        let agent = SimulatedAgent::new(cwd)?;

        let allowed = agent.exec(
            &["/bin/sh", "-c", "printf tool-call-ok"],
            ApprovalMode::Never,
        )?;
        assert_eq!(allowed.work_order.status, WorkOrderStatus::Completed);
        assert_eq!(
            allowed
                .runtime
                .as_ref()
                .map(|runtime| runtime.stdout.as_str()),
            Some("tool-call-ok")
        );

        let pending = agent.exec(&["/bin/echo", "needs-approval"], ApprovalMode::OnRequest)?;
        assert_eq!(pending.work_order.status, WorkOrderStatus::AwaitingApproval);
        assert!(pending.runtime.is_none());

        let approved = agent.approve(pending.work_order.id.clone())?;
        assert_eq!(approved.work_order.status, WorkOrderStatus::Approved);
        let rerun = agent.adapter().run_approved_command(WorkOrderIdRequest {
            work_order_id: pending.work_order.id.clone(),
        })?;
        assert_eq!(rerun.work_order.status, WorkOrderStatus::Completed);
        assert_eq!(
            rerun
                .runtime
                .as_ref()
                .map(|runtime| runtime.stdout.as_str()),
            Some("needs-approval\n")
        );

        let events = agent.adapter().work_order_events(WorkOrderIdRequest {
            work_order_id: pending.work_order.id,
        })?;
        assert!(events.events.iter().any(|event| {
            matches!(event.payload, RuntimeEventPayload::ApprovalRequested { .. })
        }));
        assert!(events.events.iter().any(|event| {
            matches!(event.payload, RuntimeEventPayload::ApprovalResolved { .. })
        }));

        let spawned = agent.spawn_pipe(
            &[
                "/bin/sh",
                "-c",
                "read line; printf \"background:%s\" \"$line\"",
            ],
            ApprovalMode::Never,
        )?;
        let process = spawned.process.expect("background process is spawned");
        agent.adapter().write_stdin(WriteStdinRequest {
            process_id: process.id.clone(),
            bytes: b"tool-input\n".to_vec(),
        })?;
        agent.adapter().close_stdin(ProcessIdRequest {
            process_id: process.id.clone(),
        })?;

        let mut output = String::new();
        for _ in 0..50 {
            output = agent
                .adapter()
                .read_process_output(ProcessIdRequest {
                    process_id: process.id.clone(),
                })?
                .output
                .stdout;
            if output.contains("background:tool-input") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(output.contains("background:tool-input"));

        let audit = agent
            .adapter()
            .work_order_process_records(WorkOrderIdRequest {
                work_order_id: spawned.work_order.id,
            })?;
        assert_eq!(audit.records.len(), 1);
        assert!(audit.records[0].stdout.contains("background:tool-input"));
        Ok(())
    }

    #[test]
    fn approved_background_process_flow() -> Result<(), Box<dyn std::error::Error>> {
        let tempdir = tempfile::tempdir()?;
        let cwd = AbsolutePathBuf::try_from(tempdir.path().to_path_buf())?;
        let agent = SimulatedAgent::new(cwd)?;

        let pending = agent.spawn_pipe(&["/bin/echo", "approved-bg"], ApprovalMode::OnRequest)?;
        assert_eq!(pending.work_order.status, WorkOrderStatus::AwaitingApproval);
        assert!(pending.process.is_none());

        agent.approve(pending.work_order.id.clone())?;
        let started = agent
            .adapter()
            .run_approved_process(RunApprovedProcessRequest {
                work_order_id: pending.work_order.id,
                options: ProcessSpawnOptions {
                    mode: ManagedProcessMode::Pipe,
                    terminal_size: ProtocolTerminalSize::default(),
                },
            })?;

        let process = started.process.expect("approved process is spawned");
        let mut output = String::new();
        for _ in 0..50 {
            output = agent
                .adapter()
                .read_process_output(ProcessIdRequest {
                    process_id: process.id.clone(),
                })?
                .output
                .stdout;
            if output.contains("approved-bg") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(output.contains("approved-bg"));
        Ok(())
    }

    #[test]
    fn file_patch_tool_call_records_turn_and_session_diff() -> Result<(), Box<dyn std::error::Error>>
    {
        let tokio = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let tempdir = tempfile::tempdir()?;
        let cwd = AbsolutePathBuf::try_from(tempdir.path().to_path_buf())?;
        let mut agent = SimulatedAgent::new(cwd)?;

        let turn_1_diff = tokio.block_on(agent.apply_patch_tool(
            "turn-1",
            r#"*** Begin Patch
*** Add File: notes.txt
+alpha
*** End Patch
"#,
        ))?;
        assert!(turn_1_diff.contains("diff --git a/notes.txt b/notes.txt"));
        assert!(turn_1_diff.contains("+alpha"));

        let turn_2_diff = tokio.block_on(agent.apply_patch_tool(
            "turn-2",
            r#"*** Begin Patch
*** Update File: notes.txt
@@
-alpha
+alpha
+beta
*** End Patch
"#,
        ))?;
        assert!(turn_2_diff.contains("+beta"));

        let session_id = aer_protocol::DiffSessionId::from("agent-session-1");
        let snapshot = agent
            .diff_ledger
            .session_snapshot(&session_id)
            .expect("session diff snapshot exists");
        assert_eq!(snapshot.turns.len(), 2);
        let net_diff = snapshot.net_diff.expect("session net diff exists");
        assert!(net_diff.contains("+alpha"));
        assert!(net_diff.contains("+beta"));
        Ok(())
    }
}
