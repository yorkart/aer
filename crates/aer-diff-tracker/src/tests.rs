use std::path::PathBuf;

use crate::FileDelta;
use crate::FileDeltaKind;
use crate::FileDeltaSet;
use crate::SessionDiffLedger;
use crate::SessionId;
use crate::TurnDiffTracker;
use crate::TurnId;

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
