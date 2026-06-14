use std::io;
use std::path::PathBuf;
use std::sync::Arc;

pub use codex_file_system::CopyOptions;
pub use codex_file_system::CreateDirectoryOptions;
pub use codex_file_system::ExecutorFileSystem;
pub use codex_file_system::ExecutorFileSystemFuture;
pub use codex_file_system::FileMetadata;
pub use codex_file_system::FileSystemResult;
pub use codex_file_system::FileSystemSandboxContext;
pub use codex_file_system::ReadDirectoryEntry;
pub use codex_file_system::RemoveOptions;
use codex_utils_path_uri::PathUri;
use once_cell::sync::Lazy;

pub static LOCAL_FS: Lazy<Arc<dyn ExecutorFileSystem>> = Lazy::new(|| Arc::new(LocalFileSystem));

#[derive(Debug)]
pub struct LocalFileSystem;

impl LocalFileSystem {
    fn path(path: &PathUri) -> io::Result<PathBuf> {
        path.to_abs_path()
            .map(codex_utils_absolute_path::AbsolutePathBuf::into_path_buf)
    }

    fn reject_sandbox(sandbox: Option<&FileSystemSandboxContext>) -> io::Result<()> {
        if sandbox.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "sandboxed local filesystem access is not implemented in this shim",
            ));
        }
        Ok(())
    }
}

impl ExecutorFileSystem for LocalFileSystem {
    fn canonicalize<'a>(
        &'a self,
        path: &'a PathUri,
        sandbox: Option<&'a FileSystemSandboxContext>,
    ) -> ExecutorFileSystemFuture<'a, PathUri> {
        Box::pin(async move {
            Self::reject_sandbox(sandbox)?;
            let path = tokio::fs::canonicalize(Self::path(path)?).await?;
            PathUri::from_path(path)
        })
    }

    fn read_file<'a>(
        &'a self,
        path: &'a PathUri,
        sandbox: Option<&'a FileSystemSandboxContext>,
    ) -> ExecutorFileSystemFuture<'a, Vec<u8>> {
        Box::pin(async move {
            Self::reject_sandbox(sandbox)?;
            tokio::fs::read(Self::path(path)?).await
        })
    }

    fn write_file<'a>(
        &'a self,
        path: &'a PathUri,
        contents: Vec<u8>,
        sandbox: Option<&'a FileSystemSandboxContext>,
    ) -> ExecutorFileSystemFuture<'a, ()> {
        Box::pin(async move {
            Self::reject_sandbox(sandbox)?;
            tokio::fs::write(Self::path(path)?, contents).await
        })
    }

    fn create_directory<'a>(
        &'a self,
        path: &'a PathUri,
        create_directory_options: CreateDirectoryOptions,
        sandbox: Option<&'a FileSystemSandboxContext>,
    ) -> ExecutorFileSystemFuture<'a, ()> {
        Box::pin(async move {
            Self::reject_sandbox(sandbox)?;
            if create_directory_options.recursive {
                tokio::fs::create_dir_all(Self::path(path)?).await
            } else {
                tokio::fs::create_dir(Self::path(path)?).await
            }
        })
    }

    fn get_metadata<'a>(
        &'a self,
        path: &'a PathUri,
        sandbox: Option<&'a FileSystemSandboxContext>,
    ) -> ExecutorFileSystemFuture<'a, FileMetadata> {
        Box::pin(async move {
            Self::reject_sandbox(sandbox)?;
            let metadata = tokio::fs::symlink_metadata(Self::path(path)?).await?;
            let file_type = metadata.file_type();
            Ok(FileMetadata {
                is_directory: file_type.is_dir(),
                is_file: file_type.is_file(),
                is_symlink: file_type.is_symlink(),
                size: metadata.len(),
                created_at_ms: system_time_ms(metadata.created().ok()),
                modified_at_ms: system_time_ms(metadata.modified().ok()),
            })
        })
    }

    fn read_directory<'a>(
        &'a self,
        path: &'a PathUri,
        sandbox: Option<&'a FileSystemSandboxContext>,
    ) -> ExecutorFileSystemFuture<'a, Vec<ReadDirectoryEntry>> {
        Box::pin(async move {
            Self::reject_sandbox(sandbox)?;
            let mut entries = Vec::new();
            let mut read_dir = tokio::fs::read_dir(Self::path(path)?).await?;
            while let Some(entry) = read_dir.next_entry().await? {
                let file_type = entry.file_type().await?;
                entries.push(ReadDirectoryEntry {
                    file_name: entry.file_name().to_string_lossy().into_owned(),
                    is_directory: file_type.is_dir(),
                    is_file: file_type.is_file(),
                });
            }
            Ok(entries)
        })
    }

    fn remove<'a>(
        &'a self,
        path: &'a PathUri,
        remove_options: RemoveOptions,
        sandbox: Option<&'a FileSystemSandboxContext>,
    ) -> ExecutorFileSystemFuture<'a, ()> {
        Box::pin(async move {
            Self::reject_sandbox(sandbox)?;
            let path = Self::path(path)?;
            if remove_options.force && !path.exists() {
                return Ok(());
            }
            if remove_options.recursive {
                tokio::fs::remove_dir_all(path).await
            } else {
                tokio::fs::remove_file(path).await
            }
        })
    }

    fn copy<'a>(
        &'a self,
        source_path: &'a PathUri,
        destination_path: &'a PathUri,
        copy_options: CopyOptions,
        sandbox: Option<&'a FileSystemSandboxContext>,
    ) -> ExecutorFileSystemFuture<'a, ()> {
        Box::pin(async move {
            Self::reject_sandbox(sandbox)?;
            if copy_options.recursive {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "recursive copy is not implemented in this shim",
                ));
            }
            tokio::fs::copy(Self::path(source_path)?, Self::path(destination_path)?)
                .await
                .map(|_| ())
        })
    }
}

fn system_time_ms(value: Option<std::time::SystemTime>) -> i64 {
    value
        .and_then(|value| value.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|duration| i64::try_from(duration.as_millis()).ok())
        .unwrap_or(0)
}
