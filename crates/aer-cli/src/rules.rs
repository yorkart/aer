use std::fs;
use std::path::Path;
use std::path::PathBuf;

use anyhow::Context;
use anyhow::Result;
use codex_execpolicy::Policy;
use codex_execpolicy::load_policies;

pub fn load_policy_from_dir(dir: &Path) -> Result<Policy> {
    let mut rule_paths = collect_rule_files(dir)?;
    rule_paths.sort();
    load_policies(&rule_paths)
}

fn collect_rule_files(dir: &Path) -> Result<Vec<PathBuf>> {
    let metadata = fs::metadata(dir)
        .with_context(|| format!("failed to read rules directory {}", dir.display()))?;
    if !metadata.is_dir() {
        anyhow::bail!("rules path is not a directory: {}", dir.display());
    }

    let mut paths = Vec::new();
    for entry in fs::read_dir(dir)
        .with_context(|| format!("failed to list rules directory {}", dir.display()))?
    {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) == Some("rules") {
            paths.push(path);
        }
    }

    if paths.is_empty() {
        anyhow::bail!("no `*.rules` files found in {}", dir.display());
    }

    Ok(paths)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use anyhow::Result;
    use tempfile::tempdir;

    use super::collect_rule_files;

    #[test]
    fn collects_only_rules_files() -> Result<()> {
        let temp = tempdir()?;
        fs::write(temp.path().join("a.rules"), "allow = []")?;
        fs::write(temp.path().join("ignore.txt"), "x")?;

        let mut paths = collect_rule_files(temp.path())?;
        paths.sort();

        assert_eq!(paths.len(), 1);
        assert_eq!(
            paths[0].file_name().and_then(|name| name.to_str()),
            Some("a.rules")
        );
        Ok(())
    }
}
