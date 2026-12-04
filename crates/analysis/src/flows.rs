use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use crate::model::{
    Change, ChangeId, ChangeKind, EntryKind, EntryPoint, Flow, FlowKind, FlowPath, Link, MethodId,
    MethodInfo, Step,
};

pub fn build_flows(
    changes: &[Change],
    methods: &BTreeMap<MethodId, MethodInfo>,
    links: &[Link],
    entries: &[EntryPoint],
) -> Vec<Flow> {
    let is_test = |id: &str| methods.get(id).is_some_and(|m| m.is_test);
    let mut callers: HashMap<&str, Vec<&Link>> = HashMap::new();
    let mut callees: HashMap<&str, Vec<&Link>> = HashMap::new();
    for l in links {
        callees.entry(l.from.as_str()).or_default().push(l);
        if !is_test(&l.from) {
            callers.entry(l.to.as_str()).or_default().push(l);
        }
    }
    let entry_of: HashMap<&str, &EntryPoint> =
        entries.iter().map(|e| (e.method.as_str(), e)).collect();

    let mut entry_paths: BTreeMap<&str, Vec<(&Change, FlowPath)>> = BTreeMap::new();
    let mut orphan_paths: BTreeMap<&str, Vec<(&Change, FlowPath)>> = BTreeMap::new();
    let mut test_changes: Vec<&Change> = Vec::new();
    let mut hunk_changes: Vec<&Change> = Vec::new();

    for change in changes {
        let (method, test) = match &change.kind {
            ChangeKind::Hunk { .. } => {
                hunk_changes.push(change);
                continue;
            }
            ChangeKind::Method {
                method, is_test, ..
            } => (method.as_str(), *is_test),
        };
        if test {
            test_changes.push(change);
            continue;
        }

        let mut parent: HashMap<&str, (&str, &Link)> = HashMap::new();
        let mut order: Vec<&str> = vec![method];
        let mut seen: HashSet<&str> = HashSet::from([method]);
        let mut queue: VecDeque<&str> = VecDeque::from([method]);
        while let Some(v) = queue.pop_front() {
            for l in callers.get(v).into_iter().flatten() {
                if seen.insert(l.from.as_str()) {
                    parent.insert(l.from.as_str(), (v, l));
                    order.push(l.from.as_str());
                    queue.push_back(l.from.as_str());
                }
            }
        }

        let mut roots: Vec<&str> = order
            .iter()
            .copied()
            .filter(|n| entry_of.contains_key(n))
            .collect();
        let is_entry_path = !roots.is_empty();
        if roots.is_empty() {
            roots = order
                .iter()
                .copied()
                .filter(|n| callers.get(n).is_none_or(|c| c.is_empty()))
                .collect();
        }
        if roots.is_empty() {
            roots.push(method);
        }

        let mut direct: Vec<&Link> = callees.get(method).cloned().unwrap_or_default();
        direct.sort_by_key(|l| l.line);
        let mut targets: HashSet<&str> = HashSet::new();
        let below: Vec<Step> = direct
            .into_iter()
            .filter(|l| targets.insert(l.to.as_str()))
            .map(|l| Step {
                method: l.to.clone(),
                via: Some(l.confidence.clone()),
                call_line: Some(l.line),
            })
            .collect();

        for root in roots {
            let mut chain = vec![Step {
                method: root.to_string(),
                via: None,
                call_line: None,
            }];
            let mut cur = root;
            while cur != method {
                let Some(&(next, link)) = parent.get(cur) else {
                    break;
                };
                chain.push(Step {
                    method: next.to_string(),
                    via: Some(link.confidence.clone()),
                    call_line: Some(link.line),
                });
                cur = next;
            }
            let before = (chain.len() >= 2).then(|| chain[chain.len() - 2].method.clone());
            let other_callers: Vec<MethodId> = callers
                .get(method)
                .into_iter()
                .flatten()
                .map(|l| l.from.clone())
                .filter(|f| Some(f) != before.as_ref())
                .filter(|f| f != method)
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            let path = FlowPath {
                change: change.id.clone(),
                chain,
                callees: below.clone(),
                other_callers,
            };
            let bucket = if is_entry_path {
                &mut entry_paths
            } else {
                &mut orphan_paths
            };
            bucket.entry(root).or_default().push((change, path));
        }
    }

    let sort_key = |c: &Change| {
        (
            c.path.clone(),
            c.head.as_ref().or(c.base.as_ref()).map_or(0, |r| r.start),
        )
    };
    let method_pos = |id: &str| {
        methods
            .get(id)
            .map_or((String::new(), 0), |m| (m.path.clone(), m.range.start))
    };

    let make = |id: String,
                kind: FlowKind,
                title: String,
                entry: Option<EntryPoint>,
                mut items: Vec<(&Change, FlowPath)>| {
        items.sort_by_key(|(c, _)| sort_key(c));
        let mut ids: Vec<ChangeId> = Vec::new();
        for (c, _) in &items {
            if !ids.contains(&c.id) {
                ids.push(c.id.clone());
            }
        }
        Flow {
            id,
            kind,
            title,
            entry,
            paths: items.into_iter().map(|(_, p)| p).collect(),
            changes: ids,
        }
    };

    let rank = |k: &EntryKind| match k {
        EntryKind::Http { .. } | EntryKind::Graphql { .. } => 0,
        EntryKind::Kafka { .. } | EntryKind::Rabbit { .. } | EntryKind::Event { .. } => 1,
        EntryKind::Scheduled => 2,
    };

    let mut entry_flows: Vec<(Flow, (i32, String, u32, String))> = entry_paths
        .into_iter()
        .map(|(m, items)| {
            let e = entry_of[m];
            let (path, line) = method_pos(m);
            (
                make(
                    format!("entry:{m}"),
                    FlowKind::Entry,
                    e.title.clone(),
                    Some(e.clone()),
                    items,
                ),
                (rank(&e.kind), path, line, m.to_string()),
            )
        })
        .collect();
    entry_flows.sort_by(|a, b| a.1.cmp(&b.1));

    let mut orphan_flows: Vec<(Flow, (String, u32, String))> = orphan_paths
        .into_iter()
        .map(|(m, items)| {
            let title = methods
                .get(m)
                .map_or_else(|| m.to_string(), |i| i.display.clone());
            let (path, line) = method_pos(m);
            (
                make(format!("root:{m}"), FlowKind::Orphan, title, None, items),
                (path, line, m.to_string()),
            )
        })
        .collect();
    orphan_flows.sort_by(|a, b| a.1.cmp(&b.1));

    let plain = |id: &str, kind: FlowKind, title: &str, mut cs: Vec<&Change>| {
        if cs.is_empty() {
            return None;
        }
        cs.sort_by_key(|c| sort_key(c));
        Some(Flow {
            id: id.to_string(),
            kind,
            title: title.to_string(),
            entry: None,
            paths: Vec::new(),
            changes: cs.iter().map(|c| c.id.clone()).collect(),
        })
    };

    let mut out: Vec<Flow> = entry_flows.into_iter().map(|f| f.0).collect();
    out.extend(orphan_flows.into_iter().map(|f| f.0));
    out.extend(plain("tests", FlowKind::Tests, "Tests", test_changes));
    out.extend(plain(
        "other",
        FlowKind::Other,
        "Other changes",
        hunk_changes,
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ChangeStatus, Confidence, LineRange};

    fn mi(id: &str, path: &str, line: u32, is_test: bool) -> MethodInfo {
        MethodInfo {
            id: id.into(),
            display: id.to_uppercase(),
            path: path.into(),
            range: LineRange {
                start: line,
                end: line + 5,
            },
            is_test,
        }
    }

    fn methods(list: &[(&str, &str, u32, bool)]) -> BTreeMap<MethodId, MethodInfo> {
        list.iter()
            .map(|(id, p, l, t)| (id.to_string(), mi(id, p, *l, *t)))
            .collect()
    }

    fn change(
        id: &str,
        method: &str,
        path: &str,
        line: u32,
        status: ChangeStatus,
        test: bool,
    ) -> Change {
        let range = Some(LineRange {
            start: line,
            end: line + 5,
        });
        let deleted = status == ChangeStatus::Deleted;
        Change {
            id: id.into(),
            kind: ChangeKind::Method {
                method: method.into(),
                display: method.to_uppercase(),
                status,
                is_test: test,
            },
            path: path.into(),
            old_path: None,
            base: if deleted { range.clone() } else { None },
            head: if deleted { None } else { range },
            hunks: vec![],
        }
    }

    fn modified(id: &str, method: &str, path: &str, line: u32) -> Change {
        change(id, method, path, line, ChangeStatus::Modified, false)
    }

    fn hunk(id: &str, path: &str, line: u32) -> Change {
        Change {
            id: id.into(),
            kind: ChangeKind::Hunk { binary: false },
            path: path.into(),
            old_path: None,
            base: None,
            head: Some(LineRange {
                start: line,
                end: line,
            }),
            hunks: vec![],
        }
    }

    fn link(from: &str, to: &str, line: u32, c: Confidence) -> Link {
        Link {
            from: from.into(),
            to: to.into(),
            line,
            confidence: c,
        }
    }

    fn certain(from: &str, to: &str, line: u32) -> Link {
        link(from, to, line, Confidence::Certain)
    }

    fn entry(method: &str, kind: EntryKind, title: &str) -> EntryPoint {
        EntryPoint {
            method: method.into(),
            kind,
            title: title.into(),
        }
    }

    fn http(method: &str, title: &str) -> EntryPoint {
        entry(
            method,
            EntryKind::Http {
                verb: "GET".into(),
                path: "/".into(),
            },
            title,
        )
    }

    fn chain(p: &FlowPath) -> Vec<&str> {
        p.chain.iter().map(|s| s.method.as_str()).collect()
    }

    const M: [(&str, &str, u32, bool); 6] = [
        ("E", "E.java", 1, false),
        ("a", "A.java", 1, false),
        ("b", "B.java", 1, false),
        ("c", "C.java", 1, false),
        ("E2", "E2.java", 1, false),
        ("x", "X.java", 1, false),
    ];

    #[test]
    fn single_chain() {
        let flows = build_flows(
            &[modified("ch", "b", "B.java", 1)],
            &methods(&M),
            &[
                certain("E", "a", 3),
                link("a", "b", 7, Confidence::Probable),
            ],
            &[http("E", "GET /e")],
        );
        assert_eq!(flows.len(), 1);
        assert_eq!(flows[0].kind, FlowKind::Entry);
        assert_eq!(flows[0].id, "entry:E");
        assert_eq!(flows[0].title, "GET /e");
        let p = &flows[0].paths[0];
        assert_eq!(chain(p), ["E", "a", "b"]);
        assert_eq!(p.chain[0].via, None);
        assert_eq!(p.chain[0].call_line, None);
        assert_eq!(p.chain[1].via, Some(Confidence::Certain));
        assert_eq!(p.chain[1].call_line, Some(3));
        assert_eq!(p.chain[2].via, Some(Confidence::Probable));
        assert_eq!(p.chain[2].call_line, Some(7));
    }

    #[test]
    fn change_in_two_entry_flows() {
        let flows = build_flows(
            &[modified("ch", "b", "B.java", 1)],
            &methods(&M),
            &[certain("E", "b", 1), certain("E2", "b", 1)],
            &[http("E", "one"), http("E2", "two")],
        );
        assert_eq!(flows.len(), 2);
        assert!(flows.iter().all(|f| f.changes == ["ch"]));
    }

    #[test]
    fn entry_without_changes_not_emitted() {
        let flows = build_flows(
            &[modified("ch", "b", "B.java", 1)],
            &methods(&M),
            &[
                certain("E", "a", 1),
                certain("a", "b", 1),
                certain("E2", "x", 1),
            ],
            &[http("E", "one"), http("E2", "two")],
        );
        assert_eq!(flows.len(), 1);
        assert_eq!(flows[0].id, "entry:E");
    }

    #[test]
    fn change_is_entry_point() {
        let flows = build_flows(
            &[modified("ch", "E", "E.java", 1)],
            &methods(&M),
            &[],
            &[http("E", "one")],
        );
        assert_eq!(chain(&flows[0].paths[0]), ["E"]);
    }

    #[test]
    fn shortest_path_wins() {
        let flows = build_flows(
            &[modified("ch", "c", "C.java", 1)],
            &methods(&M),
            &[
                certain("E", "a", 1),
                certain("a", "b", 1),
                certain("b", "c", 1),
                certain("E", "c", 9),
            ],
            &[http("E", "one")],
        );
        assert_eq!(chain(&flows[0].paths[0]), ["E", "c"]);
        assert_eq!(flows[0].paths[0].other_callers, ["b"]);
    }

    #[test]
    fn cycle_terminates() {
        let flows = build_flows(
            &[modified("ch", "b", "B.java", 1)],
            &methods(&M),
            &[
                certain("E", "a", 1),
                certain("a", "b", 1),
                certain("b", "a", 2),
            ],
            &[http("E", "one")],
        );
        assert_eq!(chain(&flows[0].paths[0]), ["E", "a", "b"]);
    }

    #[test]
    fn cycle_without_outside_caller_is_orphan() {
        let flows = build_flows(
            &[modified("ch", "b", "B.java", 1)],
            &methods(&M),
            &[certain("a", "b", 1), certain("b", "a", 2)],
            &[],
        );
        assert_eq!(flows.len(), 1);
        assert_eq!(flows[0].kind, FlowKind::Orphan);
        assert_eq!(flows[0].id, "root:b");
        assert_eq!(chain(&flows[0].paths[0]), ["b"]);
    }

    #[test]
    fn orphan_root_with_two_changes() {
        let flows = build_flows(
            &[
                modified("c1", "b", "B.java", 1),
                modified("c2", "c", "C.java", 1),
            ],
            &methods(&M),
            &[certain("a", "b", 1), certain("a", "c", 2)],
            &[],
        );
        assert_eq!(flows.len(), 1);
        assert_eq!(flows[0].id, "root:a");
        assert_eq!(flows[0].title, "A");
        assert_eq!(flows[0].paths.len(), 2);
        assert_eq!(flows[0].changes, ["c1", "c2"]);
    }

    #[test]
    fn callees_sorted_by_line_keep_confidence() {
        let flows = build_flows(
            &[modified("ch", "b", "B.java", 1)],
            &methods(&M),
            &[
                certain("b", "c", 9),
                link("b", "a", 4, Confidence::Probable),
                certain("b", "c", 12),
            ],
            &[],
        );
        let callees = &flows[0].paths[0].callees;
        assert_eq!(callees.len(), 2);
        assert_eq!(callees[0].method, "a");
        assert_eq!(callees[0].via, Some(Confidence::Probable));
        assert_eq!(callees[0].call_line, Some(4));
        assert_eq!(callees[1].method, "c");
        assert_eq!(callees[1].call_line, Some(9));
    }

    #[test]
    fn other_callers_exclude_predecessor_and_tests() {
        let mut ms = methods(&M);
        ms.insert("t".into(), mi("t", "T.java", 1, true));
        let flows = build_flows(
            &[modified("ch", "b", "B.java", 1)],
            &ms,
            &[
                certain("E", "a", 1),
                certain("a", "b", 1),
                certain("x", "b", 1),
                certain("t", "b", 1),
            ],
            &[http("E", "one")],
        );
        assert_eq!(flows[0].paths[0].other_callers, ["x"]);
    }

    #[test]
    fn test_callers_ignored() {
        let mut ms = methods(&M);
        ms.insert("t".into(), mi("t", "T.java", 1, true));
        let flows = build_flows(
            &[modified("ch", "b", "B.java", 1)],
            &ms,
            &[certain("t", "b", 1)],
            &[],
        );
        assert_eq!(flows.len(), 1);
        assert_eq!(flows[0].id, "root:b");
        assert!(flows[0].paths[0].other_callers.is_empty());
    }

    #[test]
    fn deleted_method_is_orphan() {
        let flows = build_flows(
            &[change("ch", "b", "B.java", 1, ChangeStatus::Deleted, false)],
            &methods(&M),
            &[],
            &[],
        );
        assert_eq!(flows[0].kind, FlowKind::Orphan);
        assert_eq!(chain(&flows[0].paths[0]), ["b"]);
    }

    #[test]
    fn flow_order() {
        let ms = methods(&[
            ("S", "S.java", 1, false),
            ("K", "K.java", 1, false),
            ("H", "H.java", 1, false),
            ("O", "O.java", 1, false),
            ("t", "T.java", 1, true),
        ]);
        let changes = [
            modified("cs", "S", "S.java", 1),
            modified("ck", "K", "K.java", 1),
            modified("ch", "H", "H.java", 1),
            modified("co", "O", "O.java", 1),
            change("ct", "t", "T.java", 1, ChangeStatus::Added, true),
            hunk("hx", "application.yml", 3),
        ];
        let entries = [
            entry("S", EntryKind::Scheduled, "sched"),
            entry("K", EntryKind::Kafka { topics: vec![] }, "kafka"),
            http("H", "http"),
        ];
        let flows = build_flows(&changes, &ms, &[], &entries);
        let ids: Vec<&str> = flows.iter().map(|f| f.id.as_str()).collect();
        assert_eq!(
            ids,
            ["entry:H", "entry:K", "entry:S", "root:O", "tests", "other"]
        );
        assert_eq!(flows[4].kind, FlowKind::Tests);
        assert_eq!(flows[4].title, "Tests");
        assert_eq!(flows[5].title, "Other changes");
    }

    #[test]
    fn other_changes_ordered_by_path_then_line() {
        let flows = build_flows(
            &[
                hunk("h3", "b.yml", 1),
                hunk("h2", "a.java", 9),
                hunk("h1", "a.java", 2),
            ],
            &methods(&[]),
            &[],
            &[],
        );
        assert_eq!(flows[0].changes, ["h1", "h2", "h3"]);
    }
}
