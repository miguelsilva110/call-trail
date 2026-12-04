use std::collections::HashMap;

use crate::diff::FileDiff;
use crate::hash::change_id;
use crate::model::{Change, ChangeKind, ChangeStatus, Hunk, LineRange, MethodId, MethodInfo};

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
            hunks: vec![hunk.clone()],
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
                    hunks: t.hunks.clone(),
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
