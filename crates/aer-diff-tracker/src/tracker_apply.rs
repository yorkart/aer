use std::collections::HashMap;

use crate::FileDelta;
use crate::FileDeltaKind;

use crate::tracker::TurnDiffTracker;
use crate::tracker_state::TrackedContent;
use crate::tracker_state::TrackedPath;

pub(crate) fn apply_change(
    tracker: &mut TurnDiffTracker,
    environment_id: &str,
    change: &FileDelta,
) {
    let source_path = TrackedPath::new(environment_id, change.path.as_path());
    match &change.change {
        FileDeltaKind::Add {
            content,
            overwritten_content,
        } => apply_add(
            tracker,
            source_path,
            content,
            overwritten_content.as_deref(),
        ),
        FileDeltaKind::Delete { content } => apply_delete(tracker, source_path, content),
        FileDeltaKind::Update {
            move_path,
            old_content,
            overwritten_move_content,
            new_content,
        } => {
            let move_path = move_path
                .as_deref()
                .map(|path| TrackedPath::new(environment_id, path));
            apply_update(
                tracker,
                source_path,
                move_path,
                old_content,
                overwritten_move_content.as_deref(),
                new_content,
            )
        }
    }
}

fn apply_add(
    tracker: &mut TurnDiffTracker,
    path: TrackedPath,
    content: &str,
    overwritten_content: Option<&str>,
) {
    tracker.origin_by_current_path.remove(&path);
    if !tracker.current_by_path.contains_key(&path)
        && !tracker.baseline_by_path.contains_key(&path)
        && let Some(overwritten_content) = overwritten_content
    {
        let overwritten_content = tracked_content(tracker, overwritten_content);
        tracker
            .baseline_by_path
            .insert(path.clone(), overwritten_content);
    }
    let content = tracked_content(tracker, content);
    tracker.current_by_path.insert(path, content);
}

fn apply_delete(tracker: &mut TurnDiffTracker, path: TrackedPath, content: &str) {
    if tracker.current_by_path.remove(&path).is_none()
        && !tracker.baseline_by_path.contains_key(&path)
    {
        let content = tracked_content(tracker, content);
        tracker.baseline_by_path.insert(path.clone(), content);
    }
    tracker.origin_by_current_path.remove(&path);
}

fn apply_update(
    tracker: &mut TurnDiffTracker,
    source_path: TrackedPath,
    move_path: Option<TrackedPath>,
    old_content: &str,
    overwritten_move_content: Option<&str>,
    new_content: &str,
) {
    if !tracker.current_by_path.contains_key(&source_path)
        && !tracker.baseline_by_path.contains_key(&source_path)
    {
        let old_content = tracked_content(tracker, old_content);
        tracker
            .baseline_by_path
            .insert(source_path.clone(), old_content);
    }

    match move_path {
        Some(dest_path) => {
            if !tracker.current_by_path.contains_key(&dest_path)
                && !tracker.baseline_by_path.contains_key(&dest_path)
                && let Some(overwritten_move_content) = overwritten_move_content
            {
                let overwritten_move_content = tracked_content(tracker, overwritten_move_content);
                tracker
                    .baseline_by_path
                    .insert(dest_path.clone(), overwritten_move_content);
            }
            let origin = tracker
                .origin_by_current_path
                .remove(&source_path)
                .unwrap_or_else(|| source_path.clone());
            tracker.current_by_path.remove(&source_path);
            let new_content = tracked_content(tracker, new_content);
            tracker
                .current_by_path
                .insert(dest_path.clone(), new_content);
            tracker.origin_by_current_path.remove(&dest_path);
            if dest_path != origin {
                tracker.origin_by_current_path.insert(dest_path, origin);
            }
        }
        None => {
            let new_content = tracked_content(tracker, new_content);
            tracker.current_by_path.insert(source_path, new_content);
        }
    }
}

fn tracked_content(tracker: &mut TurnDiffTracker, content: &str) -> TrackedContent {
    let revision = tracker.next_revision;
    tracker.next_revision += 1;
    TrackedContent {
        content: content.to_string(),
        revision,
    }
}

pub(crate) fn rename_pairs(tracker: &TurnDiffTracker) -> HashMap<TrackedPath, TrackedPath> {
    tracker
        .origin_by_current_path
        .iter()
        .filter_map(|(dest_path, origin_path)| {
            if dest_path == origin_path
                || tracker.current_by_path.contains_key(origin_path)
                || !tracker.current_by_path.contains_key(dest_path)
                || !tracker.baseline_by_path.contains_key(origin_path)
                || tracker.baseline_by_path.contains_key(dest_path)
            {
                return None;
            }

            Some((origin_path.clone(), dest_path.clone()))
        })
        .collect()
}
