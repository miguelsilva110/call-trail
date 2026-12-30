use url::Url;

use super::MrRef;
use crate::error::ReviewError;

fn bad(msg: &str) -> ReviewError {
    ReviewError::Url(msg.to_string())
}

/// Reads a GitLab MR link. `configured_server` is the server URL from settings; the link must
/// point at the same scheme, host and port, and the MR path follows the server's path prefix.
pub fn parse_mr_url(input: &str, configured_server: &str) -> Result<MrRef, ReviewError> {
    let link = Url::parse(input.trim()).map_err(|_| bad("That is not a valid link."))?;
    let server = Url::parse(configured_server.trim())
        .map_err(|_| bad("The server URL in settings is not valid."))?;
    let same_host = link.scheme() == server.scheme()
        && link.host_str().map(str::to_lowercase) == server.host_str().map(str::to_lowercase)
        && link.port_or_known_default() == server.port_or_known_default();
    if !same_host {
        return Err(bad(
            "This link is not on the GitLab server set in settings.",
        ));
    }
    let prefix = server.path().trim_matches('/');
    let path = link.path().trim_matches('/');
    let rest = if prefix.is_empty() {
        path
    } else {
        path.strip_prefix(prefix)
            .and_then(|r| r.strip_prefix('/'))
            .ok_or_else(|| bad("This link is not on the GitLab server set in settings."))?
    };
    let (project, tail) = rest
        .split_once("/-/merge_requests/")
        .ok_or_else(|| bad("That link is not a merge request."))?;
    let iid_text = tail.split('/').next().unwrap_or("");
    let iid: u64 = iid_text
        .parse()
        .map_err(|_| bad("The merge request number is not valid."))?;
    if project.is_empty() {
        return Err(bad("That link has no project."));
    }
    let mut host_url = format!("{}://{}", server.scheme(), server.host_str().unwrap_or(""));
    if let Some(p) = server.port() {
        host_url.push_str(&format!(":{p}"));
    }
    if !prefix.is_empty() {
        host_url.push_str(&format!("/{prefix}"));
    }
    Ok(MrRef {
        host_url,
        project_path: project.to_string(),
        iid,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: &str = "https://gitlab.example.com";

    fn mr(project: &str, iid: u64) -> MrRef {
        MrRef {
            host_url: S.into(),
            project_path: project.into(),
            iid,
        }
    }

    #[test]
    fn parses_plain_mr_url() {
        let r = parse_mr_url(
            "https://gitlab.example.com/team/shop/-/merge_requests/482",
            S,
        );
        assert_eq!(r.unwrap(), mr("team/shop", 482));
    }

    #[test]
    fn parses_nested_group_project() {
        let r = parse_mr_url(
            "https://gitlab.example.com/a/b/c/shop/-/merge_requests/7",
            S,
        );
        assert_eq!(r.unwrap(), mr("a/b/c/shop", 7));
    }

    #[test]
    fn strips_diffs_suffix_query_and_fragment() {
        for u in [
            "https://gitlab.example.com/t/s/-/merge_requests/9/diffs",
            "https://gitlab.example.com/t/s/-/merge_requests/9?tab=changes",
            "https://gitlab.example.com/t/s/-/merge_requests/9#note_1",
            "https://gitlab.example.com/t/s/-/merge_requests/9/",
            "  https://gitlab.example.com/t/s/-/merge_requests/9  ",
        ] {
            assert_eq!(parse_mr_url(u, S).unwrap(), mr("t/s", 9), "{u}");
        }
    }

    #[test]
    fn trailing_slash_on_server_ok() {
        let r = parse_mr_url(
            "https://gitlab.example.com/t/s/-/merge_requests/1",
            "https://gitlab.example.com/",
        );
        assert_eq!(r.unwrap(), mr("t/s", 1));
    }

    #[test]
    fn host_match_ignores_case() {
        assert!(parse_mr_url("https://GitLab.Example.com/t/s/-/merge_requests/1", S).is_ok());
    }

    #[test]
    fn rejects_other_host_scheme_or_port() {
        for u in [
            "https://other.example.com/t/s/-/merge_requests/1",
            "http://gitlab.example.com/t/s/-/merge_requests/1",
            "https://gitlab.example.com:8443/t/s/-/merge_requests/1",
        ] {
            assert!(
                matches!(parse_mr_url(u, S), Err(ReviewError::Url(_))),
                "{u}"
            );
        }
    }

    #[test]
    fn rejects_non_mr_url_and_garbage() {
        for u in [
            "https://gitlab.example.com/t/s",
            "https://gitlab.example.com/t/s/-/issues/3",
            "https://gitlab.example.com/-/merge_requests/3",
            "not a url",
            "",
        ] {
            assert!(
                matches!(parse_mr_url(u, S), Err(ReviewError::Url(_))),
                "{u}"
            );
        }
    }

    #[test]
    fn rejects_non_numeric_iid() {
        let r = parse_mr_url("https://gitlab.example.com/t/s/-/merge_requests/abc", S);
        assert!(matches!(r, Err(ReviewError::Url(_))));
    }

    #[test]
    fn server_url_with_path_prefix() {
        let r = parse_mr_url(
            "https://h.example.com/gitlab/t/s/-/merge_requests/5",
            "https://h.example.com/gitlab",
        );
        assert_eq!(
            r.unwrap(),
            MrRef {
                host_url: "https://h.example.com/gitlab".into(),
                project_path: "t/s".into(),
                iid: 5
            }
        );
        assert!(
            parse_mr_url(
                "https://h.example.com/other/t/s/-/merge_requests/5",
                "https://h.example.com/gitlab"
            )
            .is_err()
        );
    }
}
