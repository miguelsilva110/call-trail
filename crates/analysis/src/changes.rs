use std::collections::HashMap;

use crate::diff::FileDiff;
use crate::hash::change_id;
use crate::model::{
    Change, ChangeKind, ChangeStatus, DiffLine, Hunk, LineRange, MethodId, MethodInfo,
};

pub struct FileSides<'a> {
    pub base_text: Option<&'a str>,
    pub head_text: Option<&'a str>,
    pub base_methods: &'a [MethodInfo],
    pub head_methods: &'a [MethodInfo],
}

fn containing(methods: &[MethodInfo], line: u32) -> Option<&MethodInfo> {
    methods
        .iter()
        .filter(|m| m.range.start <= line && line <= m.range.end)
        .min_by_key(|m| m.range.end - m.range.start)
}

fn slice(text: Option<&str>, range: &LineRange) -> String {
    let Some(text) = text else {
        return String::new();
    };
    text.lines()
        .skip(range.start.saturating_sub(1) as usize)
        .take((range.end + 1).saturating_sub(range.start) as usize)
        .collect::<Vec<_>>()
        .join("\n")
}

fn span(lines: &[(u32, &str)]) -> Option<LineRange> {
    let start = lines.iter().map(|l| l.0).min()?;
    let end = lines.iter().map(|l| l.0).max()?;
    Some(LineRange { start, end })
}

const CONTEXT: usize = 3;

struct Entry {
    line: DiffLine,
    old_before: u32,
    new_before: u32,
    /// A changed line that belongs to this change.
    kept: bool,
    /// A changed line that belongs to something else.
    foreign: bool,
}

/// The part of `hunk` that belongs to one change. Changed lines that belong to something else
/// (another method, say) are cut out, and each remaining run keeps up to three lines of context.
/// Every returned hunk reads on its own: its line numbers run on from `old_start` and `new_start`.
fn restrict(
    hunk: &Hunk,
    keep_new: &dyn Fn(u32) -> bool,
    keep_old: &dyn Fn(u32) -> bool,
) -> Vec<Hunk> {
    let (mut old, mut new) = (hunk.old_start, hunk.new_start);
    let mut entries = Vec::new();
    for l in &hunk.lines {
        let (old_before, new_before) = (old, new);
        let (kept, foreign) = match l {
            DiffLine::Context { .. } => {
                old += 1;
                new += 1;
                (false, false)
            }
            DiffLine::Added { .. } => {
                let k = keep_new(new);
                new += 1;
                (k, !k)
            }
            DiffLine::Removed { .. } => {
                let k = keep_old(old);
                old += 1;
                (k, !k)
            }
        };
        entries.push(Entry {
            line: l.clone(),
            old_before,
            new_before,
            kept,
            foreign,
        });
    }
    let mut out = Vec::new();
    let mut run: Vec<&Entry> = Vec::new();
    let flush = |run: &mut Vec<&Entry>, out: &mut Vec<Hunk>| {
        let first = run.iter().position(|e| e.kept);
        let last = run.iter().rposition(|e| e.kept);
        if let (Some(first), Some(last)) = (first, last) {
            let from = first.saturating_sub(CONTEXT);
            let to = (last + CONTEXT + 1).min(run.len());
            let part = &run[from..to];
            let mut h = Hunk {
                old_start: part[0].old_before,
                old_lines: 0,
                new_start: part[0].new_before,
                new_lines: 0,
                lines: Vec::new(),
            };
            for e in part {
                match e.line {
                    DiffLine::Context { .. } => {
                        h.old_lines += 1;
                        h.new_lines += 1;
                    }
                    DiffLine::Added { .. } => h.new_lines += 1,
                    DiffLine::Removed { .. } => h.old_lines += 1,
                }
                h.lines.push(e.line.clone());
            }
            out.push(h);
        }
        run.clear();
    };
    for e in &entries {
        if e.foreign {
            flush(&mut run, &mut out);
        } else {
            run.push(e);
        }
    }
    flush(&mut run, &mut out);
    out
}

fn in_range(r: &Option<LineRange>, n: u32) -> bool {
    r.as_ref().is_some_and(|r| r.start <= n && n <= r.end)
}

struct Touched {
    id: MethodId,
    hunks: Vec<Hunk>,
}

pub fn changes_for_file(diff: &FileDiff, sides: &FileSides) -> Vec<Change> {
    let path = diff.path().to_string();
    let old_path = diff.old_path.clone().filter(|p| *p != path);

    if diff.hunks.is_empty() {
        return vec![Change {
            id: change_id(
                "file",
                &path,
                diff.old_path.as_deref().unwrap_or(""),
                if diff.binary { "binary" } else { "" },
            ),
            kind: ChangeKind::Hunk {
                binary: diff.binary,
            },
            path,
            old_path,
            base: None,
            head: None,
            hunks: vec![],
        }];
    }

    let mut out: Vec<Change> = Vec::new();
    let mut touched: Vec<Touched> = Vec::new();
    let mut slots: Vec<Result<usize, Change>> = Vec::new();

    for hunk in &diff.hunks {
        let mut hit: Vec<MethodId> = Vec::new();
        let mut outside_added: Vec<(u32, &str)> = Vec::new();
        let mut outside_removed: Vec<(u32, &str)> = Vec::new();

        for (n, text) in hunk.added() {
            match containing(sides.head_methods, n) {
                Some(m) => {
                    if !hit.contains(&m.id) {
                        hit.push(m.id.clone());
                    }
                }
                None => outside_added.push((n, text)),
            }
        }
        for (n, text) in hunk.removed() {
            match containing(sides.base_methods, n) {
                Some(m) => {
                    if !hit.contains(&m.id) {
                        hit.push(m.id.clone());
                    }
                }
                None => outside_removed.push((n, text)),
            }
        }

        for id in &hit {
            match touched.iter().position(|t| &t.id == id) {
                Some(i) => touched[i].hunks.push(hunk.clone()),
                None => {
                    touched.push(Touched {
                        id: id.clone(),
                        hunks: vec![hunk.clone()],
                    });
                    slots.push(Ok(touched.len() - 1));
                }
            }
        }

        if !hit.is_empty() {
            outside_added.retain(|l| !l.1.trim().is_empty());
            outside_removed.retain(|l| !l.1.trim().is_empty());
        }
        if outside_added.is_empty() && outside_removed.is_empty() {
            continue;
        }
        let removed_text = join(&outside_removed);
        let added_text = join(&outside_added);
        slots.push(Err(Change {
            id: change_id("hunk", &path, &removed_text, &added_text),
            kind: ChangeKind::Hunk { binary: false },
            path: path.clone(),
            old_path: old_path.clone(),
            base: span(&outside_removed),
            head: span(&outside_added),
            hunks: restrict(hunk, &|n| outside_added.iter().any(|l| l.0 == n), &|n| {
                outside_removed.iter().any(|l| l.0 == n)
            }),
        }));
    }

    let mut seen: HashMap<String, u32> = HashMap::new();
    for slot in slots {
        match slot {
            Ok(i) => {
                let t = &touched[i];
                let base = sides.base_methods.iter().find(|m| m.id == t.id);
                let head = sides.head_methods.iter().find(|m| m.id == t.id);
                let Some(info) = head.or(base) else { continue };
                let status = match (base, head) {
                    (None, _) => ChangeStatus::Added,
                    (_, None) => ChangeStatus::Deleted,
                    _ => ChangeStatus::Modified,
                };
                let base_range = base.map(|m| m.range.clone());
                let head_range = head.map(|m| m.range.clone());
                let base_text = base.map(|m| slice(sides.base_text, &m.range));
                let head_text = head.map(|m| slice(sides.head_text, &m.range));
                out.push(Change {
                    id: change_id(
                        "method",
                        &t.id,
                        base_text.as_deref().unwrap_or(""),
                        head_text.as_deref().unwrap_or(""),
                    ),
                    kind: ChangeKind::Method {
                        method: t.id.clone(),
                        display: info.display.clone(),
                        status,
                        is_test: info.is_test,
                    },
                    path: path.clone(),
                    old_path: old_path.clone(),
                    base: base.map(|m| m.range.clone()),
                    head: head.map(|m| m.range.clone()),
                    hunks: t
                        .hunks
                        .iter()
                        .flat_map(|h| {
                            restrict(h, &|n| in_range(&head_range, n), &|n| {
                                in_range(&base_range, n)
                            })
                        })
                        .collect(),
                });
            }
            Err(mut c) => {
                let n = seen.entry(c.id.clone()).or_insert(0);
                *n += 1;
                if *n > 1 {
                    c.id = format!("{}#{}", c.id, n);
                }
                out.push(c);
            }
        }
    }
    out
}

fn join(lines: &[(u32, &str)]) -> String {
    lines.iter().map(|l| l.1).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::parse_unified;
    use crate::java::JavaModule;
    use crate::module::LanguageModule;

    fn diff(hunks: &str) -> FileDiff {
        let text = format!("diff --git a/A.java b/A.java\n--- a/A.java\n+++ b/A.java\n{hunks}");
        parse_unified(&text).unwrap().remove(0)
    }

    fn m(id: &str, start: u32, end: u32) -> MethodInfo {
        MethodInfo {
            id: id.into(),
            display: id.into(),
            path: "A.java".into(),
            range: LineRange { start, end },
            is_test: false,
        }
    }

    fn sides<'a>(base: &'a [MethodInfo], head: &'a [MethodInfo]) -> FileSides<'a> {
        FileSides {
            base_text: None,
            head_text: None,
            base_methods: base,
            head_methods: head,
        }
    }

    fn method_status(c: &Change) -> &ChangeStatus {
        match &c.kind {
            ChangeKind::Method { status, .. } => status,
            _ => panic!("not a method change"),
        }
    }

    fn kinds(h: &Hunk) -> String {
        h.lines
            .iter()
            .map(|l| match l {
                DiffLine::Context { .. } => 'c',
                DiffLine::Added { .. } => '+',
                DiffLine::Removed { .. } => '-',
            })
            .collect()
    }

    #[test]
    fn a_hunk_over_two_methods_is_split_so_each_change_shows_only_its_own_lines() {
        let d = diff("@@ -2,5 +2,5 @@\n-a2old\n+a2new\n c3\n c4\n-b5old\n+b5new\n c6\n");
        let base = [m("A", 1, 3), m("B", 5, 7)];
        let head = [m("A", 1, 3), m("B", 5, 7)];
        let cs = changes_for_file(&d, &sides(&base, &head));
        assert_eq!(cs.len(), 2);
        let (a, b) = (&cs[0], &cs[1]);
        assert_eq!(a.hunks.len(), 1);
        assert_eq!(kinds(&a.hunks[0]), "-+cc");
        assert_eq!((a.hunks[0].old_start, a.hunks[0].new_start), (2, 2));
        assert_eq!((a.hunks[0].old_lines, a.hunks[0].new_lines), (3, 3));
        assert_eq!(b.hunks.len(), 1);
        assert_eq!(kinds(&b.hunks[0]), "cc-+c");
        assert_eq!((b.hunks[0].old_start, b.hunks[0].new_start), (3, 3));
        assert_eq!((b.hunks[0].old_lines, b.hunks[0].new_lines), (4, 4));
    }

    #[test]
    fn lines_outside_every_method_keep_only_themselves_in_the_hunk_change() {
        // line 4 is between the methods; line 2 belongs to A
        let d = diff("@@ -2,3 +2,3 @@\n-a2old\n+a2new\n c3\n-x4old\n+x4new\n");
        let base = [m("A", 1, 3)];
        let head = [m("A", 1, 3)];
        let cs = changes_for_file(&d, &sides(&base, &head));
        let other = cs
            .iter()
            .find(|c| matches!(c.kind, ChangeKind::Hunk { .. }))
            .unwrap();
        assert_eq!(other.hunks.len(), 1);
        assert_eq!(kinds(&other.hunks[0]), "c-+");
        assert_eq!(other.hunks[0].old_start, 3);
    }

    #[test]
    fn modified_method() {
        let d = diff("@@ -12,1 +12,1 @@\n-a\n+b\n");
        let ms = [m("m", 10, 20)];
        let cs = changes_for_file(&d, &sides(&ms, &ms));
        assert_eq!(cs.len(), 1);
        assert_eq!(method_status(&cs[0]), &ChangeStatus::Modified);
        assert_eq!(cs[0].base, Some(LineRange { start: 10, end: 20 }));
        assert_eq!(cs[0].head, Some(LineRange { start: 10, end: 20 }));
    }

    #[test]
    fn added_and_deleted_methods() {
        let d = diff("@@ -10,1 +30,1 @@\n-x\n+y\n");
        let base = [m("n", 5, 15)];
        let head = [m("m", 25, 35)];
        let cs = changes_for_file(&d, &sides(&base, &head));
        assert_eq!(cs.len(), 2);
        let added = cs
            .iter()
            .find(|c| *method_status(c) == ChangeStatus::Added)
            .unwrap();
        assert_eq!(added.base, None);
        let deleted = cs
            .iter()
            .find(|c| *method_status(c) == ChangeStatus::Deleted)
            .unwrap();
        assert_eq!(deleted.head, None);
    }

    #[test]
    fn hunk_spanning_method_and_field() {
        let d = diff("@@ -20,3 +20,3 @@\n-a\n+b\n c\n-d\n+e\n");
        let ms = [m("m", 10, 20)];
        let cs = changes_for_file(&d, &sides(&ms, &ms));
        assert_eq!(cs.len(), 2);
        assert!(matches!(cs[0].kind, ChangeKind::Method { .. }));
        assert!(matches!(cs[1].kind, ChangeKind::Hunk { binary: false }));
        assert_eq!(cs[1].head, Some(LineRange { start: 22, end: 22 }));
    }

    #[test]
    fn blank_separator_next_to_new_method_ignored() {
        let d = diff("@@ -9,0 +10,4 @@\n+\n+void m() {\n+  x();\n+}\n");
        let head = [m("m", 11, 13)];
        let cs = changes_for_file(&d, &sides(&[], &head));
        assert_eq!(cs.len(), 1);
        assert_eq!(method_status(&cs[0]), &ChangeStatus::Added);
    }

    #[test]
    fn unhandled_file_hunks() {
        let text = "diff --git a/application.yml b/application.yml\n--- a/application.yml\n+++ b/application.yml\n@@ -1,1 +1,1 @@\n-a: 1\n+a: 2\n@@ -10,1 +10,1 @@\n-b: 1\n+b: 2\n";
        let d = parse_unified(text).unwrap().remove(0);
        let cs = changes_for_file(&d, &sides(&[], &[]));
        assert_eq!(cs.len(), 2);
        assert!(
            cs.iter()
                .all(|c| matches!(c.kind, ChangeKind::Hunk { binary: false }))
        );
        assert_ne!(cs[0].id, cs[1].id);
    }

    #[test]
    fn no_hunk_diff() {
        let text = "diff --git a/x.png b/x.png\nindex 1..2 100644\nBinary files a/x.png and b/x.png differ\n";
        let d = parse_unified(text).unwrap().remove(0);
        let cs = changes_for_file(&d, &sides(&[], &[]));
        assert_eq!(cs.len(), 1);
        assert!(matches!(cs[0].kind, ChangeKind::Hunk { binary: true }));
        assert!(cs[0].hunks.is_empty());
    }

    fn numbered(total: usize, start: usize, body: &[&str]) -> String {
        let mut lines: Vec<String> = (1..=total).map(|i| format!("// {i}")).collect();
        for (i, b) in body.iter().enumerate() {
            lines[start - 1 + i] = b.to_string();
        }
        lines.join("\n")
    }

    #[test]
    fn id_survives_line_shift() {
        let old_body = ["void m() {", "  a();", "}"];
        let new_body = ["void m() {", "  b();", "}"];
        let base_a = numbered(20, 10, &old_body);
        let head_a = numbered(20, 10, &new_body);
        let base_b = numbered(20, 13, &old_body);
        let head_b = numbered(20, 13, &new_body);
        let run = |base: &str, head: &str, start: u32, hunk_line: u32| {
            let d = diff(&format!(
                "@@ -{hunk_line},1 +{hunk_line},1 @@\n-  a();\n+  b();\n"
            ));
            let ms = [m("m", start, start + 2)];
            let s = FileSides {
                base_text: Some(base),
                head_text: Some(head),
                base_methods: &ms,
                head_methods: &ms,
            };
            changes_for_file(&d, &s).remove(0).id
        };
        let a = run(&base_a, &head_a, 10, 11);
        let b = run(&base_b, &head_b, 13, 14);
        assert_eq!(a, b);
        let other_head = numbered(20, 10, &["void m() {", "  c();", "}"]);
        assert_ne!(a, run(&base_a, &other_head, 10, 11));
    }

    #[test]
    fn identical_hunks_get_distinct_ids() {
        let text = "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1,0 +2,1 @@\n+\n@@ -10,0 +12,1 @@\n+\n";
        let d = parse_unified(text).unwrap().remove(0);
        let cs = changes_for_file(&d, &sides(&[], &[]));
        assert_eq!(cs.len(), 2);
        assert_ne!(cs[0].id, cs[1].id);
        assert!(cs[1].id.ends_with("#2"));
    }

    #[test]
    fn broken_java_still_yields_a_change_on_the_recovered_method() {
        let head = "class A {\n  void ok() { x(); }\n  void broken( {\n  int y;\n}\n";
        let methods = JavaModule::new().outline("A.java", head);
        let d = diff("@@ -3,0 +4,1 @@\n+  int y;\n");
        let s = FileSides {
            base_text: None,
            head_text: Some(head),
            base_methods: &[],
            head_methods: &methods,
        };
        let cs = changes_for_file(&d, &s);
        assert_eq!(cs.len(), 1);
        assert!(!cs[0].id.is_empty());
        assert!(matches!(
            &cs[0].kind,
            ChangeKind::Method { method, status: ChangeStatus::Added, .. } if method == "A#broken()"
        ));
        assert_eq!(cs[0].head, Some(LineRange { start: 3, end: 5 }));
    }
}
