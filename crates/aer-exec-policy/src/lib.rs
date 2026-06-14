use codex_execpolicy::Decision;
use codex_execpolicy::Evaluation;
use codex_execpolicy::MatchOptions;
use codex_execpolicy::Policy;
use codex_execpolicy::RuleMatch;
use codex_protocol::models::PermissionProfile;
use codex_protocol::models::SandboxPermissions;
use codex_protocol::permissions::FileSystemSandboxKind;
use codex_shell_command::bash::parse_shell_lc_plain_commands;
use codex_shell_command::bash::parse_shell_lc_single_command_prefix;
use codex_shell_command::is_dangerous_command::command_might_be_dangerous;
use codex_shell_command::is_safe_command::is_known_safe_command;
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
struct ExecPolicyCommands {
    commands: Vec<Vec<String>>,
    used_complex_parsing: bool,
}

#[derive(Debug, Clone)]
pub struct PolicyAssessmentRequest<'a> {
    pub command: &'a [String],
    pub policy: &'a Policy,
    pub approval_mode: ApprovalMode,
    pub permission_profile: &'a PermissionProfile,
    pub sandbox_permissions: SandboxPermissions,
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use codex_execpolicy::PolicyParser;

    fn assess(command: &[&str], policy: &Policy, approval_mode: ApprovalMode) -> PolicyAssessment {
        let command = command
            .iter()
            .map(|part| (*part).to_string())
            .collect::<Vec<_>>();
        assess_exec_policy(PolicyAssessmentRequest {
            command: &command,
            policy,
            approval_mode,
            permission_profile: &PermissionProfile::read_only(),
            sandbox_permissions: SandboxPermissions::UseDefault,
        })
    }

    fn policy(source: &str) -> Result<Policy, codex_execpolicy::Error> {
        let mut parser = PolicyParser::new();
        parser.parse("test.rules", source)?;
        Ok(parser.build())
    }

    #[test]
    fn empty_policy_allows_unknown_commands_when_sandbox_can_enforce() {
        let assessment = assess(
            &["python3", "-c", "print('hello')"],
            &Policy::empty(),
            ApprovalMode::OnRequest,
        );

        assert_eq!(assessment.decision, PolicyAssessmentDecision::Allow);
        assert!(!assessment.bypass_sandbox);
    }

    #[test]
    fn unless_trusted_prompts_for_unknown_command() {
        let assessment = assess(&["python3"], &Policy::empty(), ApprovalMode::UnlessTrusted);

        assert_eq!(assessment.decision, PolicyAssessmentDecision::Prompt);
    }

    #[test]
    fn explicit_forbidden_rule_wins() -> Result<(), codex_execpolicy::Error> {
        let policy = policy(r#"prefix_rule(pattern = ["rm", "-rf"], decision = "forbidden")"#)?;
        let assessment = assess(
            &["rm", "-rf", "/tmp/example"],
            &policy,
            ApprovalMode::OnRequest,
        );

        assert_eq!(assessment.decision, PolicyAssessmentDecision::Forbidden);
        assert_eq!(
            assessment.reason.as_deref(),
            Some("`rm -rf /tmp/example` rejected: policy forbids commands starting with `rm -rf`")
        );
        Ok(())
    }

    #[test]
    fn prompt_rule_has_human_reason() -> Result<(), codex_execpolicy::Error> {
        let policy = policy(r#"prefix_rule(pattern = ["git", "push"], decision = "prompt")"#)?;
        let assessment = assess(&["git", "push"], &policy, ApprovalMode::OnRequest);

        assert_eq!(assessment.decision, PolicyAssessmentDecision::Prompt);
        assert_eq!(
            assessment.reason.as_deref(),
            Some("`git push` requires approval by policy")
        );
        Ok(())
    }

    #[test]
    fn shell_plain_commands_are_evaluated_individually() -> Result<(), codex_execpolicy::Error> {
        let policy = policy(r#"prefix_rule(pattern = ["rm", "-rf"], decision = "forbidden")"#)?;
        let assessment = assess(
            &["bash", "-lc", "echo hello && rm -rf /tmp/example"],
            &policy,
            ApprovalMode::OnRequest,
        );

        assert_eq!(assessment.decision, PolicyAssessmentDecision::Forbidden);
        assert_eq!(
            assessment.evaluated_commands,
            vec![
                vec!["echo".to_string(), "hello".to_string()],
                vec![
                    "rm".to_string(),
                    "-rf".to_string(),
                    "/tmp/example".to_string()
                ],
            ]
        );
        Ok(())
    }

    #[test]
    fn explicit_allow_rule_can_bypass_sandbox() -> Result<(), codex_execpolicy::Error> {
        let policy = policy(r#"prefix_rule(pattern = ["cargo", "test"], decision = "allow")"#)?;
        let assessment = assess(&["cargo", "test"], &policy, ApprovalMode::OnRequest);

        assert_eq!(assessment.decision, PolicyAssessmentDecision::Allow);
        assert!(assessment.bypass_sandbox);
        Ok(())
    }
}
