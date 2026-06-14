use std::collections::BTreeMap;
use std::collections::HashMap;
use std::collections::HashSet;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;

use serde::Deserialize;
use serde::Serialize;
use sha1::digest::Output;

pub use codex_apply_patch::AppliedPatchChange;
pub use codex_apply_patch::AppliedPatchDelta;
pub use codex_apply_patch::AppliedPatchFileChange;

const ZERO_OID: &str = "0000000000000000000000000000000000000000";
const DEV_NULL: &str = "/dev/null";
const REGULAR_FILE_MODE: &str = "100644";
// Normal edits finish well within 100 ms; pathological inputs fall back to a coarse,
// content-exact diff without stalling tool completion.
const DIFF_TIMEOUT: Duration = Duration::from_millis(100);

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

struct TrackedContent {
    content: String,
    revision: u64,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct TrackedPath {
    environment_id: String,
    path: PathBuf,
}

impl TrackedPath {
    fn new(environment_id: &str, path: &Path) -> Self {
        Self {
            environment_id: environment_id.to_string(),
            path: path.to_path_buf(),
        }
    }
}

#[derive(Eq, Hash, PartialEq)]
struct DiffCacheKey {
    left_path: TrackedPath,
    left_revision: Option<u64>,
    right_path: TrackedPath,
    right_revision: Option<u64>,
}

/// Tracks the net text diff for the current turn from committed textual file
/// mutations, without rereading the workspace filesystem.
///
/// This is intentionally close to Codex's `TurnDiffTracker`, but depends on
/// AER's `FileDeltaSet` so file-operation tools can feed it directly.
pub struct TurnDiffTracker {
    valid: bool,
    display_roots_by_environment: HashMap<String, PathBuf>,
    baseline_by_path: HashMap<TrackedPath, TrackedContent>,
    current_by_path: HashMap<TrackedPath, TrackedContent>,
    origin_by_current_path: HashMap<TrackedPath, TrackedPath>,
    next_revision: u64,
    rendered_diffs: HashMap<DiffCacheKey, Option<String>>,
    unified_diff: Option<String>,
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
            self.apply_change(environment_id, change);
        }
        self.refresh_unified_diff();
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

    fn refresh_unified_diff(&mut self) {
        let rename_pairs = self.rename_pairs();
        let paired_destinations = rename_pairs.values().cloned().collect::<HashSet<_>>();
        let mut handled = HashSet::new();
        let mut paths = self
            .baseline_by_path
            .keys()
            .chain(self.current_by_path.keys())
            .cloned()
            .collect::<Vec<_>>();
        paths.sort_by_key(|path| self.display_path(path));
        paths.dedup();

        let mut previous_diffs = std::mem::take(&mut self.rendered_diffs);
        let mut rendered_diffs = HashMap::new();
        let mut aggregated = String::new();
        for path in paths {
            if !handled.insert(path.clone()) {
                continue;
            }

            if paired_destinations.contains(&path) {
                continue;
            }

            let (left_path, right_path) = if let Some(dest) = rename_pairs.get(&path) {
                handled.insert(dest.clone());
                (&path, dest)
            } else {
                (&path, &path)
            };

            let left_content = self.baseline_by_path.get(left_path);
            let right_content = self.current_by_path.get(right_path);
            let key = DiffCacheKey {
                left_path: left_path.clone(),
                left_revision: left_content.map(|content| content.revision),
                right_path: right_path.clone(),
                right_revision: right_content.map(|content| content.revision),
            };
            let rendered = previous_diffs.remove(&key).unwrap_or_else(|| {
                self.render_diff(
                    left_path,
                    left_content.map(|content| content.content.as_str()),
                    right_path,
                    right_content.map(|content| content.content.as_str()),
                )
            });

            if let Some(diff) = rendered.as_deref() {
                aggregated.push_str(diff);
                if !aggregated.ends_with('\n') {
                    aggregated.push('\n');
                }
            }
            rendered_diffs.insert(key, rendered);
        }

        self.rendered_diffs = rendered_diffs;
        self.unified_diff = (!aggregated.is_empty()).then_some(aggregated);
    }

    fn apply_change(&mut self, environment_id: &str, change: &FileDelta) {
        let source_path = TrackedPath::new(environment_id, change.path.as_path());
        match &change.change {
            FileDeltaKind::Add {
                content,
                overwritten_content,
            } => self.apply_add(source_path, content, overwritten_content.as_deref()),
            FileDeltaKind::Delete { content } => self.apply_delete(source_path, content),
            FileDeltaKind::Update {
                move_path,
                old_content,
                overwritten_move_content,
                new_content,
            } => {
                let move_path = move_path
                    .as_deref()
                    .map(|path| TrackedPath::new(environment_id, path));
                self.apply_update(
                    source_path,
                    move_path,
                    old_content,
                    overwritten_move_content.as_deref(),
                    new_content,
                )
            }
        }
    }

    fn apply_add(&mut self, path: TrackedPath, content: &str, overwritten_content: Option<&str>) {
        self.origin_by_current_path.remove(&path);
        if !self.current_by_path.contains_key(&path)
            && !self.baseline_by_path.contains_key(&path)
            && let Some(overwritten_content) = overwritten_content
        {
            let overwritten_content = self.tracked_content(overwritten_content);
            self.baseline_by_path
                .insert(path.clone(), overwritten_content);
        }
        let content = self.tracked_content(content);
        self.current_by_path.insert(path, content);
    }

    fn apply_delete(&mut self, path: TrackedPath, content: &str) {
        if self.current_by_path.remove(&path).is_none()
            && !self.baseline_by_path.contains_key(&path)
        {
            let content = self.tracked_content(content);
            self.baseline_by_path.insert(path.clone(), content);
        }
        self.origin_by_current_path.remove(&path);
    }

    fn apply_update(
        &mut self,
        source_path: TrackedPath,
        move_path: Option<TrackedPath>,
        old_content: &str,
        overwritten_move_content: Option<&str>,
        new_content: &str,
    ) {
        if !self.current_by_path.contains_key(&source_path)
            && !self.baseline_by_path.contains_key(&source_path)
        {
            let old_content = self.tracked_content(old_content);
            self.baseline_by_path
                .insert(source_path.clone(), old_content);
        }

        match move_path {
            Some(dest_path) => {
                if !self.current_by_path.contains_key(&dest_path)
                    && !self.baseline_by_path.contains_key(&dest_path)
                    && let Some(overwritten_move_content) = overwritten_move_content
                {
                    let overwritten_move_content = self.tracked_content(overwritten_move_content);
                    self.baseline_by_path
                        .insert(dest_path.clone(), overwritten_move_content);
                }
                let origin = self
                    .origin_by_current_path
                    .remove(&source_path)
                    .unwrap_or_else(|| source_path.clone());
                self.current_by_path.remove(&source_path);
                let new_content = self.tracked_content(new_content);
                self.current_by_path.insert(dest_path.clone(), new_content);
                self.origin_by_current_path.remove(&dest_path);
                if dest_path != origin {
                    self.origin_by_current_path.insert(dest_path, origin);
                }
            }
            None => {
                let new_content = self.tracked_content(new_content);
                self.current_by_path.insert(source_path, new_content);
            }
        }
    }

    fn tracked_content(&mut self, content: &str) -> TrackedContent {
        let revision = self.next_revision;
        self.next_revision += 1;
        TrackedContent {
            content: content.to_string(),
            revision,
        }
    }

    fn rename_pairs(&self) -> HashMap<TrackedPath, TrackedPath> {
        self.origin_by_current_path
            .iter()
            .filter_map(|(dest_path, origin_path)| {
                if dest_path == origin_path
                    || self.current_by_path.contains_key(origin_path)
                    || !self.current_by_path.contains_key(dest_path)
                    || !self.baseline_by_path.contains_key(origin_path)
                    || self.baseline_by_path.contains_key(dest_path)
                {
                    return None;
                }

                Some((origin_path.clone(), dest_path.clone()))
            })
            .collect()
    }

    fn render_diff(
        &self,
        left_path: &TrackedPath,
        left_content: Option<&str>,
        right_path: &TrackedPath,
        right_content: Option<&str>,
    ) -> Option<String> {
        if left_content == right_content {
            return None;
        }

        let left_display = self.display_path(left_path);
        let right_display = self.display_path(right_path);
        let left_oid = left_content.map_or_else(
            || ZERO_OID.to_string(),
            |content| git_blob_oid(content.as_bytes()),
        );
        let right_oid = right_content.map_or_else(
            || ZERO_OID.to_string(),
            |content| git_blob_oid(content.as_bytes()),
        );

        let mut diff = format!("diff --git a/{left_display} b/{right_display}\n");
        match (left_content, right_content) {
            (None, Some(_)) => diff.push_str(&format!("new file mode {REGULAR_FILE_MODE}\n")),
            (Some(_), None) => diff.push_str(&format!("deleted file mode {REGULAR_FILE_MODE}\n")),
            (Some(_), Some(_)) => {}
            (None, None) => return None,
        }

        diff.push_str(&format!("index {left_oid}..{right_oid}\n"));

        let old_header = if left_content.is_some() {
            format!("a/{left_display}")
        } else {
            DEV_NULL.to_string()
        };
        let new_header = if right_content.is_some() {
            format!("b/{right_display}")
        } else {
            DEV_NULL.to_string()
        };

        let mut config = similar::TextDiff::configure();
        config.timeout(DIFF_TIMEOUT);
        let unified = config
            .diff_lines(left_content.unwrap_or(""), right_content.unwrap_or(""))
            .unified_diff()
            .context_radius(3)
            .header(&old_header, &new_header)
            .to_string();
        diff.push_str(&unified);
        Some(diff)
    }

    fn display_path(&self, path: &TrackedPath) -> String {
        let display = self
            .display_roots_by_environment
            .get(&path.environment_id)
            .and_then(|root| path.path.strip_prefix(root).ok())
            .unwrap_or(path.path.as_path());
        let display = display.display().to_string().replace('\\', "/");
        if self.display_roots_by_environment.len() > 1 && !path.environment_id.is_empty() {
            format!("{}/{display}", path.environment_id)
        } else {
            display
        }
    }
}

struct TurnState {
    tracker: TurnDiffTracker,
}

impl TurnState {
    fn new(display_roots: &HashMap<String, PathBuf>) -> Self {
        Self {
            tracker: TurnDiffTracker::with_environment_display_roots(display_roots.clone()),
        }
    }
}

struct SessionState {
    turns: BTreeMap<TurnId, TurnState>,
    session_tracker: TurnDiffTracker,
}

impl SessionState {
    fn new(display_roots: &HashMap<String, PathBuf>) -> Self {
        Self {
            turns: BTreeMap::new(),
            session_tracker: TurnDiffTracker::with_environment_display_roots(display_roots.clone()),
        }
    }
}

#[derive(Default)]
pub struct SessionDiffLedger {
    display_roots_by_environment: HashMap<String, PathBuf>,
    sessions: BTreeMap<SessionId, SessionState>,
}

impl SessionDiffLedger {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_environment_display_roots(
        display_roots: impl IntoIterator<Item = (String, PathBuf)>,
    ) -> Self {
        Self {
            display_roots_by_environment: display_roots.into_iter().collect(),
            sessions: BTreeMap::new(),
        }
    }

    pub fn record_delta(
        &mut self,
        session_id: impl Into<SessionId>,
        turn_id: impl Into<TurnId>,
        environment_id: &str,
        delta: &FileDeltaSet,
    ) {
        let session_id = session_id.into();
        let turn_id = turn_id.into();
        let session = self
            .sessions
            .entry(session_id)
            .or_insert_with(|| SessionState::new(&self.display_roots_by_environment));
        session
            .turns
            .entry(turn_id)
            .or_insert_with(|| TurnState::new(&self.display_roots_by_environment))
            .tracker
            .track_delta(environment_id, delta);
        session.session_tracker.track_delta(environment_id, delta);
    }

    pub fn invalidate_session(&mut self, session_id: &SessionId) {
        if let Some(session) = self.sessions.get_mut(session_id) {
            for turn in session.turns.values_mut() {
                turn.tracker.invalidate();
            }
            session.session_tracker.invalidate();
        }
    }

    pub fn invalidate_turn(&mut self, session_id: &SessionId, turn_id: &TurnId) {
        if let Some(session) = self.sessions.get_mut(session_id)
            && let Some(turn) = session.turns.get_mut(turn_id)
        {
            turn.tracker.invalidate();
            session.session_tracker.invalidate();
        }
    }

    pub fn turn_diff(&self, session_id: &SessionId, turn_id: &TurnId) -> Option<String> {
        self.sessions
            .get(session_id)
            .and_then(|session| session.turns.get(turn_id))
            .and_then(|turn| turn.tracker.get_unified_diff())
    }

    pub fn session_net_diff(&self, session_id: &SessionId) -> Option<String> {
        self.sessions
            .get(session_id)
            .and_then(|session| session.session_tracker.get_unified_diff())
    }

    pub fn session_snapshot(&self, session_id: &SessionId) -> Option<SessionDiffSnapshot> {
        let session = self.sessions.get(session_id)?;
        let turns = session
            .turns
            .iter()
            .map(|(turn_id, turn)| TurnDiffSnapshot {
                session_id: session_id.clone(),
                turn_id: turn_id.clone(),
                diff: turn.tracker.get_unified_diff(),
            })
            .collect();
        Some(SessionDiffSnapshot {
            session_id: session_id.clone(),
            net_diff: session.session_tracker.get_unified_diff(),
            turns,
        })
    }

    pub fn sessions(&self) -> Vec<SessionId> {
        self.sessions.keys().cloned().collect()
    }
}

fn git_blob_oid(data: &[u8]) -> String {
    format!("{:x}", git_blob_sha1_hex_bytes(data))
}

/// Compute the Git SHA-1 blob object ID for the given content (bytes).
fn git_blob_sha1_hex_bytes(data: &[u8]) -> Output<sha1::Sha1> {
    let header = format!("blob {}\0", data.len());
    use sha1::Digest;
    let mut hasher = sha1::Sha1::new();
    hasher.update(header.as_bytes());
    hasher.update(data);
    hasher.finalize()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aggregates_turn_diff() {
        let mut tracker = TurnDiffTracker::new();
        tracker.track_delta(
            "",
            &FileDeltaSet::exact(vec![FileDelta {
                path: PathBuf::from("hello.txt"),
                change: FileDeltaKind::Add {
                    content: "hello\n".to_string(),
                    overwritten_content: None,
                },
            }]),
        );
        tracker.track_delta(
            "",
            &FileDeltaSet::exact(vec![FileDelta {
                path: PathBuf::from("hello.txt"),
                change: FileDeltaKind::Update {
                    move_path: None,
                    old_content: "hello\n".to_string(),
                    overwritten_move_content: None,
                    new_content: "hello\nworld\n".to_string(),
                },
            }]),
        );

        let diff = tracker.get_unified_diff().expect("diff should exist");
        assert!(diff.contains("diff --git a/hello.txt b/hello.txt"));
        assert!(diff.contains("+hello"));
        assert!(diff.contains("+world"));
        assert!(!diff.contains("-hello"));
    }

    #[test]
    fn aggregates_session_and_turn_diffs_independently() {
        let mut ledger = SessionDiffLedger::new();
        let session_id = SessionId::new("session-1");
        let turn_1 = TurnId::new("turn-1");
        let turn_2 = TurnId::new("turn-2");

        ledger.record_delta(
            session_id.clone(),
            turn_1.clone(),
            "",
            &FileDeltaSet::exact(vec![FileDelta {
                path: PathBuf::from("notes.md"),
                change: FileDeltaKind::Add {
                    content: "one\n".to_string(),
                    overwritten_content: None,
                },
            }]),
        );
        ledger.record_delta(
            session_id.clone(),
            turn_2.clone(),
            "",
            &FileDeltaSet::exact(vec![FileDelta {
                path: PathBuf::from("notes.md"),
                change: FileDeltaKind::Update {
                    move_path: None,
                    old_content: "one\n".to_string(),
                    overwritten_move_content: None,
                    new_content: "one\ntwo\n".to_string(),
                },
            }]),
        );

        let turn_1_diff = ledger
            .turn_diff(&session_id, &turn_1)
            .expect("turn diff should exist");
        let turn_2_diff = ledger
            .turn_diff(&session_id, &turn_2)
            .expect("turn diff should exist");
        let session_diff = ledger
            .session_net_diff(&session_id)
            .expect("session diff should exist");

        assert!(turn_1_diff.contains("+one"));
        assert!(turn_2_diff.contains(" one"));
        assert!(turn_2_diff.contains("+two"));
        assert!(session_diff.contains("+one"));
        assert!(session_diff.contains("+two"));
    }

    #[test]
    fn inexact_delta_invalidates_diff() {
        let mut tracker = TurnDiffTracker::new();
        tracker.track_delta(
            "",
            &FileDeltaSet::inexact(vec![FileDelta {
                path: PathBuf::from("unknown.txt"),
                change: FileDeltaKind::Add {
                    content: "unknown\n".to_string(),
                    overwritten_content: None,
                },
            }]),
        );

        assert!(!tracker.is_valid());
        assert_eq!(tracker.get_unified_diff(), None);
    }

    #[test]
    fn ledger_uses_display_roots() {
        let mut ledger = SessionDiffLedger::with_environment_display_roots([(
            "local".to_string(),
            PathBuf::from("/workspace/project"),
        )]);
        let session_id = SessionId::new("session-1");
        let turn_id = TurnId::new("turn-1");

        ledger.record_delta(
            session_id.clone(),
            turn_id,
            "local",
            &FileDeltaSet::exact(vec![FileDelta {
                path: PathBuf::from("/workspace/project/src/lib.rs"),
                change: FileDeltaKind::Add {
                    content: "pub fn ok() {}\n".to_string(),
                    overwritten_content: None,
                },
            }]),
        );

        let session_diff = ledger
            .session_net_diff(&session_id)
            .expect("session diff should exist");
        assert!(session_diff.contains("diff --git a/src/lib.rs b/src/lib.rs"));
    }
}
