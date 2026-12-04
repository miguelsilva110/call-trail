use crate::error::AnalysisError;
use crate::model::{DiffLine, Hunk};

#[derive(Debug, Clone, PartialEq)]
pub struct FileDiff {
    pub old_path: Option<String>,
    pub new_path: Option<String>,
    pub binary: bool,
    pub hunks: Vec<Hunk>,
}

impl FileDiff {
    pub fn path(&self) -> &str {
        self.new_path
            .as_deref()
            .or(self.old_path.as_deref())
            .unwrap_or("")
    }
}

impl Hunk {
    pub fn added(&self) -> Vec<(u32, &str)> {
        let mut n = self.new_start;
        let mut out = Vec::new();
        for l in &self.lines {
            match l {
                DiffLine::Context { .. } => n += 1,
                DiffLine::Added { text } => {
                    out.push((n, text.as_str()));
                    n += 1;
                }
                DiffLine::Removed { .. } => {}
            }
        }
        out
    }

    pub fn removed(&self) -> Vec<(u32, &str)> {
        let mut n = self.old_start;
        let mut out = Vec::new();
        for l in &self.lines {
            match l {
                DiffLine::Context { .. } => n += 1,
                DiffLine::Removed { text } => {
                    out.push((n, text.as_str()));
                    n += 1;
                }
                DiffLine::Added { .. } => {}
            }
        }
        out
    }
}

fn diff_err(line: usize, message: impl Into<String>) -> AnalysisError {
    AnalysisError::Diff {
        line,
        message: message.into(),
    }
}

/// Paths are taken as git prints them. Git quotes non-ASCII paths unless run
/// with `-c core.quotepath=false`, and this parser does not unquote them, so
/// callers must pass that flag.
///
/// Path from a `---`/`+++` line: drops the `a/`/`b/` prefix and any
/// tab-suffixed timestamp; `/dev/null` is `None`.
fn side_path(raw: &str) -> Option<String> {
    let raw = raw.split('\t').next().unwrap_or(raw);
    if raw == "/dev/null" {
        return None;
    }
    let stripped = raw
        .strip_prefix("a/")
        .or_else(|| raw.strip_prefix("b/"))
        .unwrap_or(raw);
    Some(stripped.to_string())
}

/// Fallback for diffs with no `---`/`+++` lines. Only trusts the
/// `diff --git a/P b/P` form where both sides are identical.
fn git_header_path(rest: &str) -> Option<String> {
    let len = rest.len();
    if len < 5 || !(len - 5).is_multiple_of(2) {
        return None;
    }
    let p = (len - 5) / 2;
    let left = rest.get(..2 + p)?.strip_prefix("a/")?;
    let right = rest.get(3 + p..)?.strip_prefix("b/")?;
    (rest.as_bytes()[2 + p] == b' ' && left == right).then(|| left.to_string())
}

fn binary_paths(rest: &str) -> Option<(Option<String>, Option<String>)> {
    let inner = rest
        .strip_prefix("Binary files ")?
        .strip_suffix(" differ")?;
    let (old, new) = inner.split_once(" and ")?;
    Some((side_path(old), side_path(new)))
}

fn parse_range(s: &str, prefix: char) -> Option<(u32, u32)> {
    let s = s.strip_prefix(prefix)?;
    match s.split_once(',') {
        Some((a, b)) => Some((a.parse().ok()?, b.parse().ok()?)),
        None => Some((s.parse().ok()?, 1)),
    }
}

fn parse_hunk_header(line: &str, lineno: usize) -> Result<Hunk, AnalysisError> {
    let bad = || diff_err(lineno, format!("malformed hunk header: {line}"));
    let rest = line.strip_prefix("@@ ").ok_or_else(bad)?;
    let (ranges, _) = rest.split_once(" @@").ok_or_else(bad)?;
    let (old, new) = ranges.split_once(' ').ok_or_else(bad)?;
    let (old_start, old_lines) = parse_range(old, '-').ok_or_else(bad)?;
    let (new_start, new_lines) = parse_range(new, '+').ok_or_else(bad)?;
    Ok(Hunk {
        old_start,
        old_lines,
        new_start,
        new_lines,
        lines: Vec::new(),
    })
}

pub fn parse_unified(text: &str) -> Result<Vec<FileDiff>, AnalysisError> {
    let mut files: Vec<FileDiff> = Vec::new();
    // Remaining old/new lines of the hunk being read.
    let mut remaining = (0u32, 0u32);
    // Whether the current file already saw its `---` line.
    let mut seen_old_header = false;

    for (idx, line) in text.lines().enumerate() {
        let lineno = idx + 1;

        if remaining.0 > 0 || remaining.1 > 0 {
            let hunk = files
                .last_mut()
                .and_then(|f| f.hunks.last_mut())
                .ok_or_else(|| diff_err(lineno, "hunk body without hunk"))?;
            if line.starts_with('\\') {
                continue;
            }
            let (kind, body) = match line.chars().next() {
                Some(c @ ('+' | '-' | ' ')) => (c, &line[1..]),
                None => (' ', ""),
                Some(_) => return Err(diff_err(lineno, "unexpected line in hunk")),
            };
            let text = body.to_string();
            match kind {
                '+' => {
                    remaining.1 = remaining.1.saturating_sub(1);
                    hunk.lines.push(DiffLine::Added { text });
                }
                '-' => {
                    remaining.0 = remaining.0.saturating_sub(1);
                    hunk.lines.push(DiffLine::Removed { text });
                }
                _ => {
                    remaining.0 = remaining.0.saturating_sub(1);
                    remaining.1 = remaining.1.saturating_sub(1);
                    hunk.lines.push(DiffLine::Context { text });
                }
            }
            continue;
        }

        if let Some(rest) = line.strip_prefix("diff --git ") {
            let p = git_header_path(rest);
            files.push(FileDiff {
                old_path: p.clone(),
                new_path: p,
                binary: false,
                hunks: Vec::new(),
            });
            seen_old_header = false;
        } else if let Some(rest) = line.strip_prefix("--- ") {
            let needs_new_file = files
                .last()
                .is_none_or(|f| seen_old_header || !f.hunks.is_empty());
            if needs_new_file {
                files.push(FileDiff {
                    old_path: None,
                    new_path: None,
                    binary: false,
                    hunks: Vec::new(),
                });
            }
            if let Some(f) = files.last_mut() {
                f.old_path = side_path(rest);
            }
            seen_old_header = true;
        } else if let Some(rest) = line.strip_prefix("+++ ") {
            let f = files
                .last_mut()
                .ok_or_else(|| diff_err(lineno, "+++ without file"))?;
            f.new_path = side_path(rest);
        } else if let Some(rest) = line.strip_prefix("@@ ") {
            let hunk = parse_hunk_header(&format!("@@ {rest}"), lineno)?;
            let f = files
                .last_mut()
                .ok_or_else(|| diff_err(lineno, "hunk without file"))?;
            remaining = (hunk.old_lines, hunk.new_lines);
            f.hunks.push(hunk);
        } else if let Some(f) = files.last_mut() {
            if let Some(p) = line.strip_prefix("rename from ") {
                f.old_path = Some(p.to_string());
            } else if let Some(p) = line.strip_prefix("rename to ") {
                f.new_path = Some(p.to_string());
            } else if line.starts_with("new file mode") {
                f.old_path = None;
            } else if line.starts_with("deleted file mode") {
                f.new_path = None;
            } else if line.starts_with("Binary files ") {
                f.binary = true;
                if let Some((old, new)) = binary_paths(line)
                    && f.old_path.is_none()
                    && f.new_path.is_none()
                {
                    f.old_path = old;
                    f.new_path = new;
                }
            }
        }
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(text: &str) -> FileDiff {
        let mut v = parse_unified(text).unwrap();
        assert_eq!(v.len(), 1);
        v.remove(0)
    }

    #[test]
    fn modified_file() {
        let d = one(
            "diff --git a/A.java b/A.java\n--- a/A.java\n+++ b/A.java\n@@ -10,3 +10,4 @@ class A\n ctx\n-old\n+new1\n+new2\n ctx\n",
        );
        assert_eq!(d.old_path.as_deref(), Some("A.java"));
        assert_eq!(d.new_path.as_deref(), Some("A.java"));
        assert!(!d.binary);
        assert_eq!(d.hunks.len(), 1);
        let h = &d.hunks[0];
        assert_eq!(
            (h.old_start, h.old_lines, h.new_start, h.new_lines),
            (10, 3, 10, 4)
        );
        assert_eq!(h.added(), vec![(11, "new1"), (12, "new2")]);
        assert_eq!(h.removed(), vec![(11, "old")]);
        assert_eq!(d.path(), "A.java");
    }

    #[test]
    fn new_and_deleted_files() {
        let v = parse_unified("diff --git a/N.java b/N.java\nnew file mode 100644\n--- /dev/null\n+++ b/N.java\n@@ -0,0 +1,2 @@\n+a\n+b\ndiff --git a/D.java b/D.java\ndeleted file mode 100644\n--- a/D.java\n+++ /dev/null\n@@ -1,2 +0,0 @@\n-a\n-b\n").unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].old_path, None);
        assert_eq!(v[0].new_path.as_deref(), Some("N.java"));
        assert_eq!(v[1].old_path.as_deref(), Some("D.java"));
        assert_eq!(v[1].new_path, None);
        assert_eq!(v[1].path(), "D.java");
        assert_eq!(v[1].hunks[0].removed(), vec![(1, "a"), (2, "b")]);
    }

    #[test]
    fn rename_with_edits() {
        let d = one(
            "diff --git a/src/Old.java b/src/New.java\nsimilarity index 80%\nrename from src/Old.java\nrename to src/New.java\n--- a/src/Old.java\n+++ b/src/New.java\n@@ -1,1 +1,1 @@\n-a\n+b\n",
        );
        assert_eq!(d.old_path.as_deref(), Some("src/Old.java"));
        assert_eq!(d.new_path.as_deref(), Some("src/New.java"));
        assert_eq!(d.hunks.len(), 1);
    }

    #[test]
    fn pure_rename_has_no_hunks() {
        let d = one(
            "diff --git a/src/Old.java b/src/New.java\nsimilarity index 100%\nrename from src/Old.java\nrename to src/New.java\n",
        );
        assert_eq!(d.old_path.as_deref(), Some("src/Old.java"));
        assert_eq!(d.new_path.as_deref(), Some("src/New.java"));
        assert!(d.hunks.is_empty());
    }

    #[test]
    fn binary_file() {
        let d = one(
            "diff --git a/logo.png b/logo.png\nindex 1..2 100644\nBinary files a/logo.png and b/logo.png differ\n",
        );
        assert!(d.binary);
        assert_eq!(d.path(), "logo.png");
        assert!(d.hunks.is_empty());
    }

    #[test]
    fn path_with_spaces_and_unicode() {
        let p = "src/main/resources/mensagens pt é.properties";
        let d = one(&format!(
            "diff --git a/{p} b/{p}\n--- a/{p}\n+++ b/{p}\n@@ -1 +1 @@\n-a\n+b\n"
        ));
        assert_eq!(d.new_path.as_deref(), Some(p));
        assert_eq!(d.old_path.as_deref(), Some(p));
    }

    #[test]
    fn hunk_header_without_counts() {
        let d = one("--- a/A.java\n+++ b/A.java\n@@ -1 +1 @@\n-a\n+b\n");
        let h = &d.hunks[0];
        assert_eq!((h.old_lines, h.new_lines), (1, 1));
    }

    #[test]
    fn no_newline_marker_ignored() {
        let d = one(
            "--- a/A.java\n+++ b/A.java\n@@ -1 +1 @@\n-a\n\\ No newline at end of file\n+b\n\\ No newline at end of file\n",
        );
        assert_eq!(
            d.hunks[0].lines,
            vec![
                DiffLine::Removed { text: "a".into() },
                DiffLine::Added { text: "b".into() }
            ]
        );
        let d = one(
            "--- a/A.java\n+++ b/A.java\n@@ -1,2 +1,2 @@\n ctx\n\\ No newline at end of file\n-a\n+b\n",
        );
        assert_eq!(
            d.hunks[0].lines,
            vec![
                DiffLine::Context { text: "ctx".into() },
                DiffLine::Removed { text: "a".into() },
                DiffLine::Added { text: "b".into() }
            ]
        );
        assert_eq!(d.hunks[0].removed(), vec![(2, "a")]);
        assert_eq!(d.hunks[0].added(), vec![(2, "b")]);
    }

    #[test]
    fn two_hunks_restart_line_numbers() {
        let d = one(
            "diff --git a/A.java b/A.java\n--- a/A.java\n+++ b/A.java\n@@ -1,2 +1,2 @@\n ctx\n-a\n+b\n@@ -20,2 +30,3 @@\n ctx\n-c\n+d\n+e\n",
        );
        assert_eq!(d.hunks.len(), 2);
        assert_eq!(d.hunks[0].removed(), vec![(2, "a")]);
        assert_eq!(d.hunks[0].added(), vec![(2, "b")]);
        assert_eq!(d.hunks[1].removed(), vec![(21, "c")]);
        assert_eq!(d.hunks[1].added(), vec![(31, "d"), (32, "e")]);
    }

    #[test]
    fn binary_new_deleted_and_spaced() {
        let d = one(
            "diff --git a/x.png b/x.png\nnew file mode 100644\nindex 0..1\nBinary files /dev/null and b/x.png differ\n",
        );
        assert!(d.binary);
        assert_eq!((d.old_path, d.new_path.as_deref()), (None, Some("x.png")));

        let d = one(
            "diff --git a/x.png b/x.png\ndeleted file mode 100644\nindex 1..0\nBinary files a/x.png and /dev/null differ\n",
        );
        assert_eq!((d.old_path.as_deref(), d.new_path), (Some("x.png"), None));

        let d = one(
            "diff --git a/my logo.png b/my logo.png\nindex 1..2 100644\nBinary files a/my logo.png and b/my logo.png differ\n",
        );
        assert!(d.binary);
        assert_eq!(d.path(), "my logo.png");
    }

    #[test]
    fn quoted_non_ascii_paths_are_not_unquoted() {
        // Task 7 must run git with `-c core.quotepath=false`.
        let d = one(
            "diff --git \"a/m\\303\\251.java\" \"b/m\\303\\251.java\"\n--- \"a/m\\303\\251.java\"\n+++ \"b/m\\303\\251.java\"\n@@ -1 +1 @@\n-a\n+b\n",
        );
        assert!(d.path().contains("\\303"));
    }

    #[test]
    fn malformed_hunk_header_is_error() {
        let r = parse_unified(
            "diff --git a/A.java b/A.java\n--- a/A.java\n+++ b/A.java\n@@ -x +1 @@\n",
        );
        assert!(matches!(r, Err(AnalysisError::Diff { line: 4, .. })));
    }
}
