use std::collections::BTreeMap;
use std::collections::HashMap;
use std::path::PathBuf;

use crate::FileDeltaSet;
use crate::SessionDiffSnapshot;
use crate::SessionId;
use crate::TurnDiffSnapshot;
use crate::TurnDiffTracker;
use crate::TurnId;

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
