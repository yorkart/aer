use codex_execpolicy::Policy;
use codex_execpolicy::PolicyParser;
use codex_protocol::models::PermissionProfile;
use codex_protocol::models::SandboxPermissions;

use crate::ApprovalMode;
use crate::PolicyAssessment;
use crate::PolicyAssessmentDecision;
use crate::PolicyAssessmentRequest;
use crate::assess_exec_policy;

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
