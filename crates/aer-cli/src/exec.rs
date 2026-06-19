use std::collections::HashMap;
use std::process::Command;
use std::process::Stdio;

use aer_exec_policy::PolicyAssessmentDecision;
use aer_exec_policy::PolicyAssessmentRequest;
use aer_exec_policy::assess_exec_policy;
use anyhow::Context;
use anyhow::Result;
use codex_protocol::config_types::WindowsSandboxLevel;
use codex_protocol::models::PermissionProfile;
use codex_protocol::models::SandboxPermissions;
use codex_sandboxing::SandboxCommand;
use codex_sandboxing::SandboxManager;
use codex_sandboxing::SandboxTransformRequest;
use codex_sandboxing::SandboxType;
use codex_sandboxing::SandboxablePreference;
use codex_utils_absolute_path::AbsolutePathBuf;
use codex_utils_path_uri::PathUri;

use crate::cli::Cli;
use crate::cli::Command as CliCommand;
use crate::cli::ExecArgs;
use crate::file::run_file;
use crate::profile::load_permission_profile;
use crate::pty::spawn_pty;
use crate::rules::load_policy_from_dir;

const EXIT_NEEDS_ESCALATION: u8 = 77;
const EXIT_FORBIDDEN: u8 = 126;

pub fn run_cli(cli: Cli) -> Result<u8> {
    match cli.command {
        CliCommand::Exec(args) => run_exec(args),
        CliCommand::File(args) => run_file(args),
    }
}

fn run_exec(args: ExecArgs) -> Result<u8> {
    let cwd = AbsolutePathBuf::from_absolute_path(&args.cwd)
        .with_context(|| format!("failed to resolve cwd {}", args.cwd.display()))?;
    let policy = load_policy_from_dir(&args.rules)?;
    let permission_profile = load_permission_profile(&args.profile, args.profile_file.as_deref())?;
    let env = resolve_env(&args.env, args.clear_env)?;

    let assessment = assess_exec_policy(PolicyAssessmentRequest {
        command: &args.command,
        policy: &policy,
        permission_profile: &permission_profile,
        sandbox_permissions: SandboxPermissions::UseDefault,
    });

    match assessment.decision {
        PolicyAssessmentDecision::Prompt => {
            let reason = assessment
                .reason
                .unwrap_or_else(|| "command requires broader permissions".to_string());
            eprintln!("needs escalation: {reason}");
            return Ok(EXIT_NEEDS_ESCALATION);
        }
        PolicyAssessmentDecision::Forbidden => {
            let reason = assessment
                .reason
                .unwrap_or_else(|| "command rejected by policy".to_string());
            eprintln!("{reason}");
            return Ok(EXIT_FORBIDDEN);
        }
        PolicyAssessmentDecision::Allow => {}
    }

    let launch = prepare_launch(
        &args.command,
        cwd,
        env,
        &permission_profile,
        assessment.bypass_sandbox,
    )?;
    if args.pty {
        spawn_pty(launch)
    } else {
        spawn_transparent(launch)
    }
}

#[derive(Debug)]
pub(crate) struct LaunchPlan {
    pub(crate) program: String,
    pub(crate) args: Vec<String>,
    pub(crate) cwd: AbsolutePathBuf,
    pub(crate) env: HashMap<String, String>,
    pub(crate) arg0: Option<String>,
}

fn prepare_launch(
    argv: &[String],
    cwd: AbsolutePathBuf,
    env: HashMap<String, String>,
    permission_profile: &PermissionProfile,
    bypass_sandbox: bool,
) -> Result<LaunchPlan> {
    let (program, args) = argv.split_first().context("missing command to execute")?;

    if bypass_sandbox {
        return Ok(LaunchPlan {
            program: program.clone(),
            args: args.to_vec(),
            cwd,
            env,
            arg0: None,
        });
    }

    let manager = SandboxManager::new();
    let (file_system_policy, network_policy) = permission_profile.to_runtime_permissions();
    let sandbox = manager.select_initial(
        &file_system_policy,
        network_policy,
        SandboxablePreference::Auto,
        WindowsSandboxLevel::Disabled,
        false,
    );

    if sandbox == SandboxType::None {
        return Ok(LaunchPlan {
            program: program.clone(),
            args: args.to_vec(),
            cwd,
            env,
            arg0: None,
        });
    }

    let cwd_uri = PathUri::from_abs_path(&cwd);
    let codex_linux_sandbox_exe = resolve_linux_sandbox_exe();
    let transformed = manager.transform(SandboxTransformRequest {
        command: SandboxCommand {
            program: program.clone().into(),
            args: args.to_vec(),
            cwd: cwd_uri.clone(),
            env,
            additional_permissions: None,
        },
        permissions: permission_profile,
        sandbox,
        enforce_managed_network: false,
        network: None,
        sandbox_policy_cwd: &cwd_uri,
        codex_linux_sandbox_exe: codex_linux_sandbox_exe.as_deref(),
        use_legacy_landlock: false,
        windows_sandbox_level: WindowsSandboxLevel::Disabled,
        windows_sandbox_private_desktop: false,
    })?;
    let (program, args) = transformed
        .command
        .split_first()
        .context("sandbox transform produced an empty command")?;

    Ok(LaunchPlan {
        program: program.clone(),
        args: args.to_vec(),
        cwd: transformed.cwd,
        env: transformed.env,
        arg0: transformed.arg0,
    })
}

fn resolve_env(entries: &[String], clear_env: bool) -> Result<HashMap<String, String>> {
    let mut env = if clear_env {
        HashMap::new()
    } else {
        std::env::vars().collect()
    };

    for entry in entries {
        let (key, value) = entry
            .split_once('=')
            .with_context(|| format!("invalid env override `{entry}`, expected KEY=VALUE"))?;
        env.insert(key.to_string(), value.to_string());
    }

    Ok(env)
}

fn spawn_transparent(launch: LaunchPlan) -> Result<u8> {
    let mut command = Command::new(&launch.program);
    #[cfg(unix)]
    if let Some(arg0) = &launch.arg0 {
        use std::os::unix::process::CommandExt;
        command.arg0(arg0);
    }

    let status = command
        .args(&launch.args)
        .current_dir(launch.cwd.as_path())
        .env_clear()
        .envs(&launch.env)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()
        .with_context(|| format!("failed to spawn {}", launch.program))?;

    if let Some(code) = status.code() {
        return Ok(exit_code_to_u8(code));
    }

    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;

        if let Some(signal) = status.signal() {
            return Ok(exit_code_to_u8(128 + signal));
        }
    }

    Ok(1)
}

fn exit_code_to_u8(code: i32) -> u8 {
    u8::try_from(code).unwrap_or(1)
}

fn resolve_linux_sandbox_exe() -> Option<std::path::PathBuf> {
    #[cfg(not(target_os = "linux"))]
    {
        None
    }

    #[cfg(target_os = "linux")]
    {
        use codex_install_context::InstallContext;

        let install_context = InstallContext::current();
        if let Some(package_layout) = &install_context.package_layout {
            let candidate = package_layout.bin_dir.join("codex-linux-sandbox");
            if candidate.is_file() {
                return Some(candidate.into_path_buf());
            }
        }

        if let Ok(current_exe) = std::env::current_exe()
            && let Some(bin_dir) = current_exe.parent()
        {
            let candidate = bin_dir.join("codex-linux-sandbox");
            if candidate.is_file() {
                return Some(candidate);
            }
        }

        which::which("codex-linux-sandbox").ok()
    }
}

#[cfg(test)]
mod tests {
    use anyhow::Result;

    use super::resolve_env;

    #[test]
    fn parses_env_overrides() -> Result<()> {
        let env = resolve_env(&["A=B".to_string()], true)?;
        assert_eq!(env.get("A").map(String::as_str), Some("B"));
        Ok(())
    }
}
