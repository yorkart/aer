use codex_execpolicy::Decision;
use codex_execpolicy::Evaluation;
use codex_execpolicy::MatchOptions;
use codex_execpolicy::RuleMatch;
use codex_protocol::models::PermissionProfile;
use codex_protocol::models::SandboxPermissions;
use codex_protocol::permissions::FileSystemSandboxKind;
use codex_shell_command::bash::parse_shell_lc_plain_commands;
use codex_shell_command::bash::parse_shell_lc_single_command_prefix;
use codex_shell_command::is_dangerous_command::command_might_be_dangerous;
use codex_shell_command::is_safe_command::is_known_safe_command;

use crate::ApprovalMode;
use crate::PolicyAssessment;
use crate::PolicyAssessmentDecision;
use crate::PolicyAssessmentRequest;
use crate::types::ExecPolicyCommands;

pub fn assess_exec_policy(req: PolicyAssessmentRequest<'_>) -> PolicyAssessment {
    let commands = commands_for_exec_policy(req.command);
    let fallback = |command: &[String]| {
        decision_for_unmatched_command(
            command,
            req.approval_mode,
            req.permission_profile,
            req.sandbox_permissions,
            commands.used_complex_parsing,
        )
    };
    let match_options = MatchOptions {
        resolve_host_executables: true,
    };
    let evaluation =
        req.policy
            .check_multiple_with_options(commands.commands.iter(), &fallback, &match_options);

    let decision = PolicyAssessmentDecision::from(evaluation.decision);
    let reason = match evaluation.decision {
        Decision::Allow => None,
        Decision::Prompt => derive_prompt_reason(req.command, &evaluation),
        Decision::Forbidden => Some(derive_forbidden_reason(req.command, &evaluation)),
    };
    let bypass_sandbox = evaluation.decision == Decision::Allow
        && commands.commands.iter().all(|command| {
            req.policy
                .matches_for_command_with_options(command, None, &match_options)
                .iter()
                .any(|rule_match| {
                    is_policy_match(rule_match) && rule_match.decision() == Decision::Allow
                })
        });

    PolicyAssessment {
        decision,
        reason,
        evaluated_commands: commands.commands,
        used_complex_parsing: commands.used_complex_parsing,
        bypass_sandbox,
    }
}

fn decision_for_unmatched_command(
    command: &[String],
    approval_mode: ApprovalMode,
    permission_profile: &PermissionProfile,
    sandbox_permissions: SandboxPermissions,
    used_complex_parsing: bool,
) -> Decision {
    let file_system_sandbox_policy = permission_profile.file_system_sandbox_policy();

    if is_known_safe_command(command)
        && !used_complex_parsing
        && approval_mode == ApprovalMode::UnlessTrusted
    {
        return Decision::Allow;
    }

    if command_might_be_dangerous(command) {
        return match approval_mode {
            ApprovalMode::Never => {
                let sandbox_is_explicitly_disabled = matches!(
                    permission_profile,
                    PermissionProfile::Disabled | PermissionProfile::External { .. }
                );
                if sandbox_is_explicitly_disabled {
                    Decision::Allow
                } else {
                    Decision::Forbidden
                }
            }
            ApprovalMode::OnFailure | ApprovalMode::OnRequest | ApprovalMode::UnlessTrusted => {
                Decision::Prompt
            }
        };
    }

    match approval_mode {
        ApprovalMode::Never | ApprovalMode::OnFailure => Decision::Allow,
        ApprovalMode::UnlessTrusted => Decision::Prompt,
        ApprovalMode::OnRequest => match file_system_sandbox_policy.kind {
            FileSystemSandboxKind::Unrestricted | FileSystemSandboxKind::ExternalSandbox => {
                Decision::Allow
            }
            FileSystemSandboxKind::Restricted => {
                if sandbox_permissions.requests_sandbox_override() {
                    Decision::Prompt
                } else {
                    Decision::Allow
                }
            }
        },
    }
}

fn commands_for_exec_policy(command: &[String]) -> ExecPolicyCommands {
    if let Some(commands) = parse_shell_lc_plain_commands(command)
        && !commands.is_empty()
    {
        return ExecPolicyCommands {
            commands,
            used_complex_parsing: false,
        };
    }

    if let Some(single_command) = parse_shell_lc_single_command_prefix(command) {
        return ExecPolicyCommands {
            commands: vec![single_command],
            used_complex_parsing: true,
        };
    }

    ExecPolicyCommands {
        commands: vec![command.to_vec()],
        used_complex_parsing: false,
    }
}

fn is_policy_match(rule_match: &RuleMatch) -> bool {
    match rule_match {
        RuleMatch::PrefixRuleMatch { .. } => true,
        RuleMatch::HeuristicsRuleMatch { .. } => false,
    }
}

fn derive_prompt_reason(command_args: &[String], evaluation: &Evaluation) -> Option<String> {
    let command = render_shlex_command(command_args);
    let most_specific_prompt = evaluation
        .matched_rules
        .iter()
        .filter_map(|rule_match| match rule_match {
            RuleMatch::PrefixRuleMatch {
                matched_prefix,
                decision: Decision::Prompt,
                justification,
                ..
            } => Some((matched_prefix.len(), justification.as_deref())),
            _ => None,
        })
        .max_by_key(|(matched_prefix_len, _)| *matched_prefix_len);

    match most_specific_prompt {
        Some((_matched_prefix_len, Some(justification))) => {
            Some(format!("`{command}` requires approval: {justification}"))
        }
        Some((_matched_prefix_len, None)) => {
            Some(format!("`{command}` requires approval by policy"))
        }
        None => None,
    }
}

fn derive_forbidden_reason(command_args: &[String], evaluation: &Evaluation) -> String {
    let command = render_shlex_command(command_args);
    let most_specific_forbidden = evaluation
        .matched_rules
        .iter()
        .filter_map(|rule_match| match rule_match {
            RuleMatch::PrefixRuleMatch {
                matched_prefix,
                decision: Decision::Forbidden,
                justification,
                ..
            } => Some((matched_prefix, justification.as_deref())),
            _ => None,
        })
        .max_by_key(|(matched_prefix, _)| matched_prefix.len());

    match most_specific_forbidden {
        Some((_matched_prefix, Some(justification))) => {
            format!("`{command}` rejected: {justification}")
        }
        Some((matched_prefix, None)) => {
            let prefix = render_shlex_command(matched_prefix);
            format!("`{command}` rejected: policy forbids commands starting with `{prefix}`")
        }
        None => format!("`{command}` rejected: blocked by policy"),
    }
}

fn render_shlex_command(args: &[String]) -> String {
    shlex::try_join(args.iter().map(String::as_str)).unwrap_or_else(|_| args.join(" "))
}
