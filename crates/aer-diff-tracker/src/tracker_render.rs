use std::collections::HashMap;
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

use sha1::digest::Output;

use crate::tracker::TurnDiffTracker;
use crate::tracker_apply::rename_pairs;
use crate::tracker_state::DiffCacheKey;
use crate::tracker_state::TrackedPath;

const ZERO_OID: &str = "0000000000000000000000000000000000000000";
const DEV_NULL: &str = "/dev/null";
const REGULAR_FILE_MODE: &str = "100644";
// Normal edits finish well within 100 ms; pathological inputs fall back to a coarse,
// content-exact diff without stalling tool completion.
const DIFF_TIMEOUT: Duration = Duration::from_millis(100);

pub(crate) fn refresh_unified_diff(tracker: &mut TurnDiffTracker) {
    let rename_pairs = rename_pairs(tracker);
    let paired_destinations = rename_pairs.values().cloned().collect::<HashSet<_>>();
    let mut handled = HashSet::new();
    let mut paths = tracker
        .baseline_by_path
        .keys()
        .chain(tracker.current_by_path.keys())
        .cloned()
        .collect::<Vec<_>>();
    paths.sort_by_key(|path| display_path(&tracker.display_roots_by_environment, path));
    paths.dedup();

    let mut previous_diffs = std::mem::take(&mut tracker.rendered_diffs);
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

        let left_content = tracker.baseline_by_path.get(left_path);
        let right_content = tracker.current_by_path.get(right_path);
        let key = DiffCacheKey {
            left_path: left_path.clone(),
            left_revision: left_content.map(|content| content.revision),
            right_path: right_path.clone(),
            right_revision: right_content.map(|content| content.revision),
        };
        let rendered = previous_diffs.remove(&key).unwrap_or_else(|| {
            render_diff(
                &tracker.display_roots_by_environment,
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

    tracker.rendered_diffs = rendered_diffs;
    tracker.unified_diff = (!aggregated.is_empty()).then_some(aggregated);
}

fn render_diff(
    display_roots_by_environment: &HashMap<String, PathBuf>,
    left_path: &TrackedPath,
    left_content: Option<&str>,
    right_path: &TrackedPath,
    right_content: Option<&str>,
) -> Option<String> {
    if left_content == right_content {
        return None;
    }

    let left_display = display_path(display_roots_by_environment, left_path);
    let right_display = display_path(display_roots_by_environment, right_path);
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

fn display_path(
    display_roots_by_environment: &HashMap<String, PathBuf>,
    path: &TrackedPath,
) -> String {
    let display = display_roots_by_environment
        .get(&path.environment_id)
        .and_then(|root| path.path.strip_prefix(root).ok())
        .unwrap_or(path.path.as_path());
    let display = display.display().to_string().replace('\\', "/");
    if display_roots_by_environment.len() > 1 && !path.environment_id.is_empty() {
        format!("{}/{display}", path.environment_id)
    } else {
        display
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
