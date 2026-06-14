use std::collections::HashMap;

use aer_exec_policy::PolicyAssessment;
use aer_work_order::CommandRequest;
use aer_work_order::PermissionProfileSnapshot;
use codex_network_proxy::NetworkProxy;
use codex_protocol::models::SandboxPermissions;
use codex_sandboxing::SandboxCommand;
use codex_sandboxing::SandboxManager;
use codex_sandboxing::SandboxType;
use codex_sandboxing::SandboxablePreference;
use codex_utils_absolute_path::AbsolutePathBuf;
use codex_utils_path_uri::PathUri;

use crate::LocalProcessRuntimeConfig;
use crate::LocalProcessRuntimeError;

#[derive(Debug, Clone, Eq, PartialEq)]
pub(crate) struct PreparedLaunch {
    pub(crate) program: String,
    pub(crate) args: Vec<String>,
    pub(crate) cwd: AbsolutePathBuf,
    pub(crate) env: HashMap<String, String>,
    pub(crate) arg0: Option<String>,
    pub(crate) sandbox: SandboxType,
}

fn build_command_env(
    command_request: &CommandRequest,
    inherit_parent_env: bool,
) -> HashMap<String, String> {
    let mut env = if inherit_parent_env {
        std::env::vars().collect()
    } else {
        HashMap::new()
    };
    env.extend(command_request.env.clone());
    env
}

pub(crate) fn prepare_launch(
    config: &LocalProcessRuntimeConfig,
    request: &CommandRequest,
    permission_snapshot: &PermissionProfileSnapshot,
    assessment: &PolicyAssessment,
    sandbox_permissions: SandboxPermissions,
    network_proxy: Option<&NetworkProxy>,
) -> Result<PreparedLaunch, LocalProcessRuntimeError> {
    let (program, args) = request
        .argv
        .split_first()
        .ok_or(LocalProcessRuntimeError::MissingProgram)?;
    let mut raw = PreparedLaunch {
        program: program.clone(),
        args: args.to_vec(),
        cwd: request.cwd.clone(),
        env: build_command_env(request, config.inherit_parent_env),
        arg0: None,
        sandbox: SandboxType::None,
    };
    if let Some(network_proxy) = network_proxy {
        network_proxy.apply_to_env(&mut raw.env);
    }

    if !config.sandbox.enabled
        || sandbox_permissions.requires_escalated_permissions()
        || assessment.bypass_sandbox
    {
        return Ok(raw);
    }

    let manager = SandboxManager::new();
    let (file_system_policy, network_policy) =
        permission_snapshot.effective.to_runtime_permissions();
    let sandbox = manager.select_initial(
        &file_system_policy,
        network_policy,
        SandboxablePreference::Auto,
        config.sandbox.windows_sandbox_level,
        network_proxy.is_some(),
    );

    if sandbox == SandboxType::None {
        return Ok(raw);
    }

    let cwd_uri = PathUri::from_abs_path(&request.cwd);
    let additional_permissions = if sandbox_permissions.uses_additional_permissions()
        && !permission_snapshot.additional.is_empty()
    {
        Some(permission_snapshot.additional.clone())
    } else {
        None
    };
    let transformed = manager.transform(codex_sandboxing::SandboxTransformRequest {
        command: SandboxCommand {
            program: program.clone().into(),
            args: args.to_vec(),
            cwd: cwd_uri.clone(),
            env: raw.env,
            additional_permissions,
        },
        permissions: &permission_snapshot.effective,
        sandbox,
        enforce_managed_network: network_proxy.is_some(),
        network: network_proxy,
        sandbox_policy_cwd: &cwd_uri,
        codex_linux_sandbox_exe: config
            .sandbox
            .codex_linux_sandbox_exe
            .as_ref()
            .map(AbsolutePathBuf::as_path),
        use_legacy_landlock: config.sandbox.use_legacy_landlock,
        windows_sandbox_level: config.sandbox.windows_sandbox_level,
        windows_sandbox_private_desktop: config.sandbox.windows_sandbox_private_desktop,
    })?;
    let (program, args) = transformed
        .command
        .split_first()
        .ok_or(LocalProcessRuntimeError::MissingProgram)?;

    Ok(PreparedLaunch {
        program: program.clone(),
        args: args.to_vec(),
        cwd: transformed.cwd,
        env: transformed.env,
        arg0: transformed.arg0,
        sandbox: transformed.sandbox,
    })
}
