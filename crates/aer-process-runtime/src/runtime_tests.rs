use aer_exec_policy::ApprovalMode;
use aer_execution_orchestrator::ExecutionOrchestrator;
use aer_execution_orchestrator::ExecutionRequest;
use aer_work_order::InMemoryWorkOrderStore;
use aer_work_order::PermissionProfileSnapshot;
use aer_work_order::WorkOrderStatus;
use codex_execpolicy::Policy;
use codex_network_proxy::PROXY_ACTIVE_ENV_KEY;
use codex_protocol::models::SandboxPermissions;
use codex_sandboxing::SandboxType;

use crate::LocalProcessRuntime;
use crate::LocalProcessRuntimeConfig;
use crate::LocalProcessSandboxConfig;
use crate::runtime::prepare_launch;
use crate::tests::test_support::assessment;
use crate::tests::test_support::command;
use crate::tests::test_support::test_network_proxy;

#[test]
fn prepare_launch_defaults_to_raw_command() -> Result<(), Box<dyn std::error::Error>> {
    let request = command(&["/bin/echo", "raw"])?;
    let launch = prepare_launch(
        &LocalProcessRuntimeConfig::default(),
        &request,
        &PermissionProfileSnapshot::read_only(),
        &assessment(false),
        SandboxPermissions::UseDefault,
        None,
    )?;

    assert_eq!(launch.program, "/bin/echo");
    assert_eq!(launch.args, ["raw"]);
    assert_eq!(launch.cwd, request.cwd);
    assert_eq!(launch.sandbox, SandboxType::None);
    assert!(launch.arg0.is_none());
    Ok(())
}

#[test]
fn prepare_launch_honors_bypass_sandbox_assessment() -> Result<(), Box<dyn std::error::Error>> {
    let request = command(&["/bin/echo", "bypass"])?;
    let launch = prepare_launch(
        &LocalProcessRuntimeConfig {
            sandbox: LocalProcessSandboxConfig {
                enabled: true,
                ..LocalProcessSandboxConfig::default()
            },
            ..LocalProcessRuntimeConfig::default()
        },
        &request,
        &PermissionProfileSnapshot::read_only(),
        &assessment(true),
        SandboxPermissions::UseDefault,
        None,
    )?;

    assert_eq!(launch.program, "/bin/echo");
    assert_eq!(launch.args, ["bypass"]);
    assert_eq!(launch.sandbox, SandboxType::None);
    Ok(())
}

#[test]
fn prepare_launch_applies_network_proxy_env() -> Result<(), Box<dyn std::error::Error>> {
    let request = command(&["/bin/echo", "network"])?;
    let proxy = test_network_proxy()?;
    let launch = prepare_launch(
        &LocalProcessRuntimeConfig::default(),
        &request,
        &PermissionProfileSnapshot::read_only(),
        &assessment(false),
        SandboxPermissions::UseDefault,
        Some(proxy.as_ref()),
    )?;

    assert_eq!(
        launch.env.get(PROXY_ACTIVE_ENV_KEY).map(String::as_str),
        Some("1")
    );
    assert_eq!(
        launch.env.get("HTTP_PROXY").map(String::as_str),
        Some("http://127.0.0.1:18080")
    );
    assert_eq!(
        launch.env.get("ALL_PROXY").map(String::as_str),
        Some("socks5h://127.0.0.1:18081")
    );
    Ok(())
}

#[test]
fn prepare_launch_honors_escalated_sandbox_request() -> Result<(), Box<dyn std::error::Error>> {
    let request = command(&["/bin/echo", "escalated"])?;
    let launch = prepare_launch(
        &LocalProcessRuntimeConfig {
            sandbox: LocalProcessSandboxConfig {
                enabled: true,
                ..LocalProcessSandboxConfig::default()
            },
            ..LocalProcessRuntimeConfig::default()
        },
        &request,
        &PermissionProfileSnapshot::read_only(),
        &assessment(false),
        SandboxPermissions::RequireEscalated,
        None,
    )?;

    assert_eq!(launch.program, "/bin/echo");
    assert_eq!(launch.args, ["escalated"]);
    assert_eq!(launch.sandbox, SandboxType::None);
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
fn prepare_launch_uses_macos_seatbelt_when_enabled() -> Result<(), Box<dyn std::error::Error>> {
    let request = command(&["/bin/echo", "sandboxed"])?;
    let launch = prepare_launch(
        &LocalProcessRuntimeConfig {
            sandbox: LocalProcessSandboxConfig {
                enabled: true,
                ..LocalProcessSandboxConfig::default()
            },
            ..LocalProcessRuntimeConfig::default()
        },
        &request,
        &PermissionProfileSnapshot::read_only(),
        &assessment(false),
        SandboxPermissions::UseDefault,
        None,
    )?;

    assert_eq!(launch.program, "/usr/bin/sandbox-exec");
    assert_eq!(launch.sandbox, SandboxType::MacosSeatbelt);
    assert!(launch.args.iter().any(|arg| arg == "/bin/echo"));
    Ok(())
}

#[test]
fn local_runtime_executes_command_and_collects_output() -> Result<(), Box<dyn std::error::Error>> {
    let orchestrator = ExecutionOrchestrator::new(
        InMemoryWorkOrderStore::default(),
        Policy::empty(),
        LocalProcessRuntime::default(),
    );
    let mut request = ExecutionRequest::new(
        command(&["/bin/echo", "hello"])?,
        PermissionProfileSnapshot::read_only(),
    );
    request.approval_mode = ApprovalMode::OnRequest;
    let submission = orchestrator.submit(request)?;

    assert_eq!(submission.work_order.status, WorkOrderStatus::Completed);
    let runtime = submission
        .runtime
        .ok_or("allowed command should execute through runtime")?;
    assert_eq!(runtime.exit_code, 0);
    assert_eq!(runtime.stdout, "hello\n");
    assert_eq!(runtime.stderr, "");
    assert!(!runtime.output_truncated);
    Ok(())
}

#[test]
fn local_runtime_reports_non_zero_exit() -> Result<(), Box<dyn std::error::Error>> {
    let orchestrator = ExecutionOrchestrator::new(
        InMemoryWorkOrderStore::default(),
        Policy::empty(),
        LocalProcessRuntime::default(),
    );
    let submission = orchestrator.submit(ExecutionRequest::new(
        command(&["/bin/sh", "-c", "echo nope >&2; exit 7"])?,
        PermissionProfileSnapshot::read_only(),
    ))?;

    assert_eq!(submission.work_order.status, WorkOrderStatus::Failed);
    let runtime = submission
        .runtime
        .ok_or("allowed command should execute through runtime")?;
    assert_eq!(runtime.exit_code, 7);
    assert_eq!(runtime.stderr, "nope\n");
    Ok(())
}

#[test]
fn local_runtime_caps_output() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = LocalProcessRuntime::new(LocalProcessRuntimeConfig {
        output_bytes_cap: 4,
        ..LocalProcessRuntimeConfig::default()
    });
    let orchestrator =
        ExecutionOrchestrator::new(InMemoryWorkOrderStore::default(), Policy::empty(), runtime);
    let submission = orchestrator.submit(ExecutionRequest::new(
        command(&["/bin/echo", "abcdef"])?,
        PermissionProfileSnapshot::read_only(),
    ))?;

    let runtime = submission
        .runtime
        .ok_or("allowed command should execute through runtime")?;
    assert_eq!(runtime.stdout, "abcd");
    assert!(runtime.output_truncated);
    Ok(())
}
