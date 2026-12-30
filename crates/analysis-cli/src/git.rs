use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use analysis::AnalysisError;
use analysis::source::Source;

pub struct GitSource {
    repo: PathBuf,
}

fn err(message: impl Into<String>) -> AnalysisError {
    AnalysisError::Source(message.into())
}

fn check_commit(commit: &str) -> Result<(), AnalysisError> {
    if commit.is_empty() || commit.starts_with('-') || commit.contains(['\n', '\0']) {
        return Err(err(format!("invalid commit '{commit}'")));
    }
    Ok(())
}

impl GitSource {
    pub fn new(repo: PathBuf) -> Self {
        GitSource { repo }
    }

    fn command(&self) -> Command {
        let mut c = Command::new("git");
        c.args(["-c", "core.quotepath=false", "-C"]).arg(&self.repo);
        c
    }

    fn run(&self, args: &[&str]) -> Result<Vec<u8>, AnalysisError> {
        let out = self
            .command()
            .args(args)
            .output()
            .map_err(|e| err(format!("cannot run git: {e}")))?;
        if !out.status.success() {
            return Err(err(String::from_utf8_lossy(&out.stderr).trim().to_string()));
        }
        Ok(out.stdout)
    }

    pub fn diff(&self, base: &str, head: &str) -> Result<String, AnalysisError> {
        check_commit(base)?;
        check_commit(head)?;
        let out = self.run(&[
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            "--find-renames",
            "--unified=3",
            base,
            head,
            "--",
        ])?;
        Ok(String::from_utf8_lossy(&out).into_owned())
    }
}

impl Source for GitSource {
    fn list_files(&self, commit: &str) -> Result<Vec<String>, AnalysisError> {
        check_commit(commit)?;
        let out = self.run(&["ls-tree", "-r", "-z", "--name-only", commit])?;
        Ok(out
            .split(|b| *b == 0)
            .filter(|p| !p.is_empty())
            .map(|p| String::from_utf8_lossy(p).into_owned())
            .collect())
    }

    fn read_files(
        &self,
        commit: &str,
        paths: &[String],
    ) -> Result<Vec<Option<String>>, AnalysisError> {
        check_commit(commit)?;
        let mut results: Vec<Option<String>> = vec![None; paths.len()];
        // A path with a newline cannot be sent to `cat-file --batch`.
        let sent: Vec<usize> = (0..paths.len())
            .filter(|i| !paths[*i].contains('\n'))
            .collect();
        if sent.is_empty() {
            return Ok(results);
        }

        let mut child = self
            .command()
            .args(["cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| err(format!("cannot run git: {e}")))?;
        let mut stdin = child.stdin.take().ok_or_else(|| err("no git stdin"))?;
        let stdout = child.stdout.take().ok_or_else(|| err("no git stdout"))?;
        let mut stderr = child.stderr.take().ok_or_else(|| err("no git stderr"))?;

        let specs: Vec<String> = sent
            .iter()
            .map(|i| format!("{commit}:{}\n", paths[*i]))
            .collect();
        let parsed: Result<(), AnalysisError> = std::thread::scope(|scope| {
            scope.spawn(move || {
                for s in &specs {
                    if stdin.write_all(s.as_bytes()).is_err() {
                        break;
                    }
                }
            });
            let mut reader = BufReader::new(stdout);
            for i in &sent {
                let mut header = String::new();
                let n = reader
                    .read_line(&mut header)
                    .map_err(|e| err(format!("reading git output: {e}")))?;
                if n == 0 {
                    return Err(err("git cat-file ended early"));
                }
                let header = header.trim_end();
                if header.ends_with(" missing") {
                    continue;
                }
                // `<oid> <kind> <size>`: the path is not part of the header
                let mut parts = header.rsplit(' ');
                let (size, kind) = (parts.next(), parts.next());
                let (Some(kind), Some(size)) = (kind, size.and_then(|s| s.parse::<usize>().ok()))
                else {
                    continue;
                };
                let mut body = vec![0u8; size + 1];
                reader
                    .read_exact(&mut body)
                    .map_err(|e| err(format!("reading git output: {e}")))?;
                body.pop();
                if kind == "blob" {
                    results[*i] = String::from_utf8(body).ok();
                }
            }
            Ok(())
        });
        let mut stderr_text = String::new();
        let _ = stderr.read_to_string(&mut stderr_text);
        let status = child.wait().map_err(|e| err(e.to_string()))?;
        parsed?;
        if !status.success() {
            return Err(err(stderr_text.trim().to_string()));
        }
        Ok(results)
    }
}
