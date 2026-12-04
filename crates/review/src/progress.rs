use std::collections::HashSet;

use analysis::model::{AnalysisResult, Change, ChangeId, DiffLine};
use serde::{Deserialize, Serialize};

use crate::host::LineSide;

/// Every change once, in the order the reviewer meets them: flow by flow, and a change that
/// appears in several flows at its first appearance.
pub fn change_order(r: &AnalysisResult) -> Vec<ChangeId> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut order = Vec::new();
    let from_flows = r.flows.iter().flat_map(|f| f.changes.iter());
    let leftovers = r.changes.iter().map(|c| &c.id);
    for id in from_flows.chain(leftovers) {
        if seen.insert(id.as_str()) {
            order.push(id.clone());
        }
    }
    order
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub total: usize,
    pub reviewed: usize,
}

/// Marks left over from an older push (ids no longer in `order`) are not counted.
pub fn progress(order: &[ChangeId], reviewed: &HashSet<String>) -> Progress {
    Progress {
        total: order.len(),
        reviewed: order.iter().filter(|id| reviewed.contains(*id)).count(),
    }
}

/// The next unreviewed change after `current`, wrapping once. Without a known `current` the
/// search starts at the first change.
pub fn next_unreviewed(
    order: &[ChangeId],
    reviewed: &HashSet<String>,
    current: Option<&str>,
) -> Option<ChangeId> {
    let start = current
        .and_then(|c| order.iter().position(|id| id == c))
        .map_or(0, |i| i + 1);
    order[start..]
        .iter()
        .chain(order[..start].iter())
        .find(|id| !reviewed.contains(*id))
        .cloned()
}

/// True when `line` on `side` is an added line (new side) or a removed line (old side) of one
/// of the change's hunks. GitLab accepts line comments only on lines inside the diff, and the
/// app limits them to the lines that actually changed.
pub fn valid_line(change: &Change, side: LineSide, line: u32) -> bool {
    for h in &change.hunks {
        let (mut old, mut new) = (h.old_start, h.new_start);
        for l in &h.lines {
            match l {
                DiffLine::Context { .. } => {
                    old += 1;
                    new += 1;
                }
                DiffLine::Added { .. } => {
                    if side == LineSide::New && new == line {
                        return true;
                    }
                    new += 1;
                }
                DiffLine::Removed { .. } => {
                    if side == LineSide::Old && old == line {
                        return true;
                    }
                    old += 1;
                }
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use analysis::model::{ChangeKind, Flow, FlowKind, Hunk};

    use super::*;

    fn change(id: &str, hunks: Vec<Hunk>) -> Change {
        Change {
            id: id.into(),
            kind: ChangeKind::Hunk { binary: false },
            path: "A.java".into(),
            old_path: None,
            base: None,
            head: None,
            hunks,
        }
    }

    fn flow(id: &str, kind: FlowKind, changes: &[&str]) -> Flow {
        Flow {
            id: id.into(),
            kind,
            title: id.into(),
            entry: None,
            paths: vec![],
            changes: changes.iter().map(|c| c.to_string()).collect(),
        }
    }

    fn result(flows: Vec<Flow>, changes: &[&str]) -> AnalysisResult {
        AnalysisResult {
            base: "b".into(),
            head: "h".into(),
            methods: BTreeMap::new(),
            changes: changes.iter().map(|c| change(c, vec![])).collect(),
            links: vec![],
            flows,
        }
    }

    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn set(v: &[&str]) -> HashSet<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn order_dedupes_changes_across_flows() {
        let r = result(
            vec![
                flow("f1", FlowKind::Entry, &["a", "b"]),
                flow("f2", FlowKind::Entry, &["b", "c"]),
            ],
            &["a", "b", "c"],
        );
        assert_eq!(change_order(&r), ids(&["a", "b", "c"]));
    }

    #[test]
    fn changes_missing_from_every_flow_still_come_last() {
        let r = result(vec![flow("f1", FlowKind::Entry, &["a"])], &["a", "z"]);
        assert_eq!(change_order(&r), ids(&["a", "z"]));
    }

    #[test]
    fn no_flows_only_hunks_still_ordered() {
        let r = result(
            vec![flow("other", FlowKind::Other, &["h1", "h2"])],
            &["h1", "h2"],
        );
        let order = change_order(&r);
        assert_eq!(order, ids(&["h1", "h2"]));
        assert_eq!(
            next_unreviewed(&order, &set(&["h1"]), Some("h1")),
            Some("h2".into())
        );
    }

    #[test]
    fn progress_ignores_stale_marks() {
        let order = ids(&["a", "b"]);
        let p = progress(&order, &set(&["a", "old-hash"]));
        assert_eq!(
            p,
            Progress {
                total: 2,
                reviewed: 1
            }
        );
    }

    #[test]
    fn next_skips_reviewed_and_wraps() {
        let order = ids(&["a", "b", "c"]);
        assert_eq!(
            next_unreviewed(&order, &set(&["b"]), Some("a")),
            Some("c".into())
        );
        assert_eq!(
            next_unreviewed(&order, &set(&["c"]), Some("b")),
            Some("a".into())
        );
        assert_eq!(
            next_unreviewed(&order, &set(&[]), Some("c")),
            Some("a".into())
        );
    }

    #[test]
    fn next_is_none_when_all_reviewed() {
        let order = ids(&["a", "b"]);
        assert_eq!(next_unreviewed(&order, &set(&["a", "b"]), Some("a")), None);
        assert_eq!(next_unreviewed(&[], &set(&[]), None), None);
    }

    #[test]
    fn next_with_unknown_current_starts_at_first() {
        let order = ids(&["a", "b"]);
        assert_eq!(
            next_unreviewed(&order, &set(&[]), Some("zzz")),
            Some("a".into())
        );
        assert_eq!(
            next_unreviewed(&order, &set(&["a"]), None),
            Some("b".into())
        );
    }

    #[test]
    fn skip_returns_current_only_when_it_is_the_last_unreviewed() {
        let order = ids(&["a", "b"]);
        assert_eq!(
            next_unreviewed(&order, &set(&["b"]), Some("a")),
            Some("a".into())
        );
    }

    #[test]
    fn valid_line_accepts_added_and_removed_only() {
        let hunk = Hunk {
            old_start: 10,
            old_lines: 3,
            new_start: 20,
            new_lines: 3,
            lines: vec![
                DiffLine::Context { text: "c1".into() },
                DiffLine::Removed {
                    text: "gone".into(),
                },
                DiffLine::Added {
                    text: "new1".into(),
                },
                DiffLine::Added {
                    text: "new2".into(),
                },
                DiffLine::Context { text: "c2".into() },
            ],
        };
        let c = change("x", vec![hunk]);
        // context 10/20, removed old 11, added new 21 and 22, context 12/23
        assert!(valid_line(&c, LineSide::Old, 11));
        assert!(valid_line(&c, LineSide::New, 21));
        assert!(valid_line(&c, LineSide::New, 22));
        assert!(!valid_line(&c, LineSide::New, 20));
        assert!(!valid_line(&c, LineSide::New, 23));
        assert!(!valid_line(&c, LineSide::Old, 10));
        assert!(!valid_line(&c, LineSide::Old, 21));
        assert!(!valid_line(&c, LineSide::New, 999));
        assert!(!valid_line(&change("y", vec![]), LineSide::New, 1));
    }
}
