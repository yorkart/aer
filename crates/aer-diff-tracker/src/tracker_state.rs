use std::path::Path;
use std::path::PathBuf;

#[derive(Debug)]
pub(crate) struct TrackedContent {
    pub(crate) content: String,
    pub(crate) revision: u64,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct TrackedPath {
    pub(crate) environment_id: String,
    pub(crate) path: PathBuf,
}

impl TrackedPath {
    pub(crate) fn new(environment_id: &str, path: &Path) -> Self {
        Self {
            environment_id: environment_id.to_string(),
            path: path.to_path_buf(),
        }
    }
}

#[derive(Eq, Hash, PartialEq)]
pub(crate) struct DiffCacheKey {
    pub(crate) left_path: TrackedPath,
    pub(crate) left_revision: Option<u64>,
    pub(crate) right_path: TrackedPath,
    pub(crate) right_revision: Option<u64>,
}
