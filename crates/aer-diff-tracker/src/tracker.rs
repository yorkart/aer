use std::collections::HashMap;
use std::path::PathBuf;

use crate::FileDeltaSet;
use crate::tracker_apply::apply_change;
use crate::tracker_render::refresh_unified_diff;
use crate::tracker_state::DiffCacheKey;
use crate::tracker_state::TrackedContent;
use crate::tracker_state::TrackedPath;

/// Tracks the net text diff for the current turn from committed textual file
/// mutations, without rereading the workspace filesystem.
///
/// This is intentionally close to Codex's `TurnDiffTracker`, but depends on
/// AER's `FileDeltaSet` so file-operation tools can feed it directly.
pub struct TurnDiffTracker {
    pub(crate) valid: bool,
    pub(crate) display_roots_by_environment: HashMap<String, PathBuf>,
    pub(crate) baseline_by_path: HashMap<TrackedPath, TrackedContent>,
    pub(crate) current_by_path: HashMap<TrackedPath, TrackedContent>,
    pub(crate) origin_by_current_path: HashMap<TrackedPath, TrackedPath>,
    pub(crate) next_revision: u64,
    pub(crate) rendered_diffs: HashMap<DiffCacheKey, Option<String>>,
    pub(crate) unified_diff: Option<String>,
}

impl Default for TurnDiffTracker {
    fn default() -> Self {
        Self {
            valid: true,
            display_roots_by_environment: HashMap::new(),
            baseline_by_path: HashMap::new(),
            current_by_path: HashMap::new(),
            origin_by_current_path: HashMap::new(),
            next_revision: 0,
            rendered_diffs: HashMap::new(),
            unified_diff: None,
        }
    }
}

impl TurnDiffTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_environment_display_roots(
        display_roots: impl IntoIterator<Item = (String, PathBuf)>,
    ) -> Self {
        let mut tracker = Self::new();
        tracker.display_roots_by_environment = display_roots.into_iter().collect();
        tracker
    }

    pub fn track_delta(&mut self, environment_id: &str, delta: &FileDeltaSet) {
        if !self.valid {
            return;
        }

        if !delta.is_exact() {
            self.invalidate();
            return;
        }

        for change in delta.changes() {
            apply_change(self, environment_id, change);
        }
        refresh_unified_diff(self);
    }

    pub fn invalidate(&mut self) {
        self.valid = false;
        self.rendered_diffs.clear();
        self.unified_diff = None;
    }

    pub fn get_unified_diff(&self) -> Option<String> {
        self.unified_diff.clone()
    }

    pub fn is_valid(&self) -> bool {
        self.valid
    }
}
