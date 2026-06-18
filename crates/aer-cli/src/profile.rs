use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use anyhow::Context;
use anyhow::Result;
use codex_protocol::models::BUILT_IN_PERMISSION_PROFILE_DANGER_FULL_ACCESS;
use codex_protocol::models::BUILT_IN_PERMISSION_PROFILE_READ_ONLY;
use codex_protocol::models::BUILT_IN_PERMISSION_PROFILE_WORKSPACE;
use codex_protocol::models::PermissionProfile;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct PermissionProfilesFile {
    profiles: BTreeMap<String, PermissionProfile>,
}

pub fn load_permission_profile(
    profile_name: &str,
    profile_file: Option<&Path>,
) -> Result<PermissionProfile> {
    if let Some(profile) = builtin_profile(profile_name) {
        return Ok(profile);
    }

    let profile_file = profile_file.with_context(|| {
        format!("profile `{profile_name}` is not built in; `--profile-file` is required")
    })?;
    let profiles = load_profiles_file(profile_file)?;
    profiles
        .profiles
        .get(profile_name)
        .cloned()
        .with_context(|| {
            format!(
                "profile `{profile_name}` was not found in {}",
                profile_file.display()
            )
        })
}

fn builtin_profile(profile_name: &str) -> Option<PermissionProfile> {
    match profile_name {
        "read-only" | BUILT_IN_PERMISSION_PROFILE_READ_ONLY => Some(PermissionProfile::read_only()),
        "workspace" | BUILT_IN_PERMISSION_PROFILE_WORKSPACE => {
            Some(PermissionProfile::workspace_write())
        }
        "danger-full-access" | BUILT_IN_PERMISSION_PROFILE_DANGER_FULL_ACCESS => {
            Some(PermissionProfile::Disabled)
        }
        _ => None,
    }
}

fn load_profiles_file(path: &Path) -> Result<PermissionProfilesFile> {
    let contents = fs::read_to_string(path)
        .with_context(|| format!("failed to read profile file at {}", path.display()))?;
    match path.extension().and_then(|ext| ext.to_str()) {
        Some("toml") => toml::from_str(&contents)
            .with_context(|| format!("failed to parse TOML profile file {}", path.display())),
        _ => serde_json::from_str(&contents)
            .with_context(|| format!("failed to parse JSON profile file {}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use anyhow::Result;

    use super::load_permission_profile;

    #[test]
    fn loads_builtin_profile_alias() -> Result<()> {
        let profile = load_permission_profile("read-only", None)?;
        assert_eq!(
            profile,
            codex_protocol::models::PermissionProfile::read_only()
        );
        Ok(())
    }
}
