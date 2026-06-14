use std::path::PathBuf;

use serde::Deserialize;
use serde::Serialize;

pub use codex_apply_patch::AppliedPatchChange;
pub use codex_apply_patch::AppliedPatchDelta;
pub use codex_apply_patch::AppliedPatchFileChange;

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub struct SessionId(pub String);

impl SessionId {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }
}

impl From<&str> for SessionId {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<String> for SessionId {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub struct TurnId(pub String);

impl TurnId {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }
}

impl From<&str> for TurnId {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<String> for TurnId {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct FileDeltaSet {
    changes: Vec<FileDelta>,
    exact: bool,
}

impl FileDeltaSet {
    pub fn new(changes: Vec<FileDelta>, exact: bool) -> Self {
        Self { changes, exact }
    }

    pub fn exact(changes: Vec<FileDelta>) -> Self {
        Self::new(changes, true)
    }

    pub fn inexact(changes: Vec<FileDelta>) -> Self {
        Self::new(changes, false)
    }

    pub fn empty() -> Self {
        Self::exact(Vec::new())
    }

    pub fn changes(&self) -> &[FileDelta] {
        &self.changes
    }

    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    pub fn is_exact(&self) -> bool {
        self.exact
    }

    pub fn append(&mut self, other: Self) {
        self.changes.extend(other.changes);
        self.exact &= other.exact;
    }
}

impl Default for FileDeltaSet {
    fn default() -> Self {
        Self::empty()
    }
}

impl From<&AppliedPatchDelta> for FileDeltaSet {
    fn from(value: &AppliedPatchDelta) -> Self {
        Self::new(
            value
                .changes()
                .iter()
                .map(|change| FileDelta {
                    path: change.path.clone(),
                    change: FileDeltaKind::from(&change.change),
                })
                .collect(),
            value.is_exact(),
        )
    }
}

impl From<AppliedPatchDelta> for FileDeltaSet {
    fn from(value: AppliedPatchDelta) -> Self {
        Self::from(&value)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct FileDelta {
    pub path: PathBuf,
    pub change: FileDeltaKind,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum FileDeltaKind {
    Add {
        content: String,
        overwritten_content: Option<String>,
    },
    Delete {
        content: String,
    },
    Update {
        move_path: Option<PathBuf>,
        old_content: String,
        overwritten_move_content: Option<String>,
        new_content: String,
    },
}

impl From<&AppliedPatchFileChange> for FileDeltaKind {
    fn from(value: &AppliedPatchFileChange) -> Self {
        match value {
            AppliedPatchFileChange::Add {
                content,
                overwritten_content,
            } => Self::Add {
                content: content.clone(),
                overwritten_content: overwritten_content.clone(),
            },
            AppliedPatchFileChange::Delete { content } => Self::Delete {
                content: content.clone(),
            },
            AppliedPatchFileChange::Update {
                move_path,
                old_content,
                overwritten_move_content,
                new_content,
            } => Self::Update {
                move_path: move_path.clone(),
                old_content: old_content.clone(),
                overwritten_move_content: overwritten_move_content.clone(),
                new_content: new_content.clone(),
            },
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct TurnDiffSnapshot {
    pub session_id: SessionId,
    pub turn_id: TurnId,
    pub diff: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SessionDiffSnapshot {
    pub session_id: SessionId,
    pub net_diff: Option<String>,
    pub turns: Vec<TurnDiffSnapshot>,
}
