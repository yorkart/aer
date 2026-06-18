use std::fs;
use std::io;
use std::io::Write;
use std::path::Path;

use anyhow::Context;
use anyhow::Result;
use codex_protocol::permissions::FileSystemSandboxPolicy;
use codex_utils_absolute_path::AbsolutePathBuf;

use crate::cli::FileArgs;
use crate::cli::FileCommand;
use crate::profile::load_permission_profile;

pub fn run_file(args: FileArgs) -> Result<u8> {
    let cwd = AbsolutePathBuf::from_absolute_path(&args.cwd)
        .with_context(|| format!("failed to resolve cwd {}", args.cwd.display()))?;
    let permission_profile = load_permission_profile(&args.profile, args.profile_file.as_deref())?;
    let policy = permission_profile.file_system_sandbox_policy();

    match args.command {
        FileCommand::Read { path } => read_file(&cwd, &policy, &path),
        FileCommand::Write { path, content } => write_file(&cwd, &policy, &path, content),
        FileCommand::List { path } => list_dir(&cwd, &policy, &path),
        FileCommand::Mkdir { path, parents } => mkdir(&cwd, &policy, &path, parents),
        FileCommand::Remove { path, recursive } => remove(&cwd, &policy, &path, recursive),
        FileCommand::Move {
            source,
            destination,
        } => move_path(&cwd, &policy, &source, &destination),
        FileCommand::Stat { path } => stat(&cwd, &policy, &path),
    }
}

fn read_file(cwd: &AbsolutePathBuf, policy: &FileSystemSandboxPolicy, path: &Path) -> Result<u8> {
    let path = resolve_path(cwd, path);
    ensure_read_allowed(policy, path.as_path(), cwd.as_path())?;
    let bytes =
        fs::read(path.as_path()).with_context(|| format!("failed to read {}", path.display()))?;
    io::stdout()
        .write_all(&bytes)
        .context("failed to write file contents to stdout")?;
    Ok(0)
}

fn write_file(
    cwd: &AbsolutePathBuf,
    policy: &FileSystemSandboxPolicy,
    path: &Path,
    content: String,
) -> Result<u8> {
    let path = resolve_path(cwd, path);
    ensure_write_allowed(policy, path.as_path(), cwd.as_path())?;
    fs::write(path.as_path(), content)
        .with_context(|| format!("failed to write {}", path.display()))?;
    Ok(0)
}

fn list_dir(cwd: &AbsolutePathBuf, policy: &FileSystemSandboxPolicy, path: &Path) -> Result<u8> {
    let path = resolve_path(cwd, path);
    ensure_read_allowed(policy, path.as_path(), cwd.as_path())?;
    let mut entries = fs::read_dir(path.as_path())
        .with_context(|| format!("failed to list {}", path.display()))?
        .collect::<Result<Vec<_>, io::Error>>()?;
    entries.sort_by_key(std::fs::DirEntry::file_name);

    for entry in entries {
        println!("{}", entry.file_name().to_string_lossy());
    }
    Ok(0)
}

fn mkdir(
    cwd: &AbsolutePathBuf,
    policy: &FileSystemSandboxPolicy,
    path: &Path,
    parents: bool,
) -> Result<u8> {
    let path = resolve_path(cwd, path);
    ensure_write_allowed(policy, path.as_path(), cwd.as_path())?;
    if parents {
        fs::create_dir_all(path.as_path())
    } else {
        fs::create_dir(path.as_path())
    }
    .with_context(|| format!("failed to create directory {}", path.display()))?;
    Ok(0)
}

fn remove(
    cwd: &AbsolutePathBuf,
    policy: &FileSystemSandboxPolicy,
    path: &Path,
    recursive: bool,
) -> Result<u8> {
    let path = resolve_path(cwd, path);
    ensure_write_allowed(policy, path.as_path(), cwd.as_path())?;
    let metadata = fs::symlink_metadata(path.as_path())
        .with_context(|| format!("failed to inspect {}", path.display()))?;
    if metadata.is_dir() {
        if recursive {
            fs::remove_dir_all(path.as_path())
        } else {
            fs::remove_dir(path.as_path())
        }
    } else {
        fs::remove_file(path.as_path())
    }
    .with_context(|| format!("failed to remove {}", path.display()))?;
    Ok(0)
}

fn move_path(
    cwd: &AbsolutePathBuf,
    policy: &FileSystemSandboxPolicy,
    source: &Path,
    destination: &Path,
) -> Result<u8> {
    let source = resolve_path(cwd, source);
    let destination = resolve_path(cwd, destination);
    ensure_write_allowed(policy, source.as_path(), cwd.as_path())?;
    ensure_write_allowed(policy, destination.as_path(), cwd.as_path())?;
    fs::rename(source.as_path(), destination.as_path()).with_context(|| {
        format!(
            "failed to move {} to {}",
            source.display(),
            destination.display()
        )
    })?;
    Ok(0)
}

fn stat(cwd: &AbsolutePathBuf, policy: &FileSystemSandboxPolicy, path: &Path) -> Result<u8> {
    let path = resolve_path(cwd, path);
    ensure_read_allowed(policy, path.as_path(), cwd.as_path())?;
    let metadata = fs::symlink_metadata(path.as_path())
        .with_context(|| format!("failed to stat {}", path.display()))?;
    println!("path={}", path.display());
    println!("is_file={}", metadata.is_file());
    println!("is_directory={}", metadata.is_dir());
    println!("is_symlink={}", metadata.file_type().is_symlink());
    println!("size={}", metadata.len());
    Ok(0)
}

fn resolve_path(cwd: &AbsolutePathBuf, path: &Path) -> AbsolutePathBuf {
    AbsolutePathBuf::resolve_path_against_base(path, cwd.as_path())
}

fn ensure_read_allowed(policy: &FileSystemSandboxPolicy, path: &Path, cwd: &Path) -> Result<()> {
    if policy.can_read_path_with_cwd(path, cwd) {
        Ok(())
    } else {
        anyhow::bail!("read access denied: {}", path.display())
    }
}

fn ensure_write_allowed(policy: &FileSystemSandboxPolicy, path: &Path, cwd: &Path) -> Result<()> {
    if policy.can_write_path_with_cwd(path, cwd) {
        Ok(())
    } else {
        anyhow::bail!("write access denied: {}", path.display())
    }
}

#[cfg(test)]
mod tests {
    use anyhow::Result;

    use super::resolve_path;
    use codex_utils_absolute_path::AbsolutePathBuf;

    #[test]
    fn resolves_relative_file_paths_against_cwd() -> Result<()> {
        let cwd = AbsolutePathBuf::from_absolute_path("/tmp")?;
        let path = resolve_path(&cwd, std::path::Path::new("a.txt"));

        assert_eq!(path.as_path(), std::path::Path::new("/tmp/a.txt"));
        Ok(())
    }
}
