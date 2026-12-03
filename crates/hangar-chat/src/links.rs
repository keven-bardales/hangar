//! Links to places the team works in, read into what they point to, so a client can show
//! `acme/shop#153` with GitHub's mark instead of the whole address.

/// A site whose links are named by what they point to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Site {
    GitHub,
    Linear,
    Jira,
    ClickUp,
}

impl Site {
    /// The site's name as people say it.
    pub fn name(self) -> &'static str {
        match self {
            Site::GitHub => "GitHub",
            Site::Linear => "Linear",
            Site::Jira => "Jira",
            Site::ClickUp => "ClickUp",
        }
    }
}

/// What a known link points to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    pub site: Site,
    /// The short name: `owner/repo#153`, `ENG-42`, `FS-855`, a ClickUp task id.
    pub label: String,
    /// What it is on the site: "PR", "issue", "commit" or "repo"; empty when the site has one
    /// kind only.
    pub kind: &'static str,
}

/// The link read into what it points to, or `None` for any other address.
pub fn known(url: &str) -> Option<Known> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.strip_prefix("www.").unwrap_or(host).to_ascii_lowercase();
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    match host.as_str() {
        "github.com" => github(&parts),
        "linear.app" => match parts.as_slice() {
            [_, "issue", key, ..] if is_key(key) => {
                Some(Known { site: Site::Linear, label: key.to_ascii_uppercase(), kind: "" })
            }
            _ => None,
        },
        "app.clickup.com" => match parts.as_slice() {
            ["t", .., id] if !id.is_empty() => {
                Some(Known { site: Site::ClickUp, label: (*id).to_string(), kind: "" })
            }
            _ => None,
        },
        _ if host.ends_with(".atlassian.net") => match parts.as_slice() {
            ["browse", key, ..] if is_key(key) => {
                Some(Known { site: Site::Jira, label: (*key).to_string(), kind: "" })
            }
            _ => None,
        },
        _ => None,
    }
}

fn github(parts: &[&str]) -> Option<Known> {
    let known = |label: String, kind| Some(Known { site: Site::GitHub, label, kind });
    match parts {
        [owner, repo, "pull", n, ..] if is_number(n) => known(format!("{owner}/{repo}#{n}"), "PR"),
        [owner, repo, "issues", n, ..] if is_number(n) => {
            known(format!("{owner}/{repo}#{n}"), "issue")
        }
        [owner, repo, "commit", sha, ..] if sha.len() >= 7 => {
            known(format!("{owner}/{repo}@{}", &sha[..7]), "commit")
        }
        [owner, repo] => known(format!("{owner}/{repo}"), "repo"),
        _ => None,
    }
}

fn is_number(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_digit())
}

/// A tracker key such as `ENG-42`: letters or digits, a dash, a number.
fn is_key(text: &str) -> bool {
    text.split_once('-').is_some_and(|(team, n)| {
        !team.is_empty() && team.chars().all(|c| c.is_ascii_alphanumeric()) && is_number(n)
    })
}

/// Every web address in a text, in order, each once.
pub fn urls(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut rest = text;
    while let Some(at) = ["https://", "http://"].iter().filter_map(|mark| rest.find(mark)).min() {
        let from = &rest[at..];
        let end = from
            .find(|c: char| c.is_whitespace() || matches!(c, ')' | '<' | '>' | '"' | '`'))
            .unwrap_or(from.len());
        let url = from[..end].trim_end_matches(['.', ',', ';', ':']);
        if url.len() > "https://".len() && !found.iter().any(|f| f == url) {
            found.push(url.to_string());
        }
        rest = &from[end.max(1)..];
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn label(url: &str) -> Option<(Site, String, &'static str)> {
        known(url).map(|k| (k.site, k.label, k.kind))
    }

    #[test]
    fn github_links_read_as_repo_and_number() {
        assert_eq!(
            label("https://github.com/acme/shop/pull/153/files?w=1"),
            Some((Site::GitHub, "acme/shop#153".into(), "PR"))
        );
        assert_eq!(
            label("https://github.com/acme/shop/issues/7"),
            Some((Site::GitHub, "acme/shop#7".into(), "issue"))
        );
        assert_eq!(
            label("https://github.com/acme/shop/commit/02aa2e2abcdef"),
            Some((Site::GitHub, "acme/shop@02aa2e2".into(), "commit"))
        );
        assert_eq!(
            label("https://github.com/acme/shop"),
            Some((Site::GitHub, "acme/shop".into(), "repo"))
        );
        assert_eq!(label("https://github.com/settings/tokens/new"), None);
    }

    #[test]
    fn trackers_read_as_their_keys() {
        assert_eq!(
            label("https://linear.app/acme/issue/ENG-42/fix-the-login"),
            Some((Site::Linear, "ENG-42".into(), ""))
        );
        assert_eq!(
            label("https://globex.atlassian.net/browse/FS-855"),
            Some((Site::Jira, "FS-855".into(), ""))
        );
        assert_eq!(
            label("https://app.clickup.com/t/86bc9vjvh"),
            Some((Site::ClickUp, "86bc9vjvh".into(), ""))
        );
        assert_eq!(label("https://example.com/browse/FS-1"), None);
    }

    #[test]
    fn urls_are_found_once_without_trailing_punctuation() {
        assert_eq!(
            urls("mirá https://a.dev/x, y (https://b.dev/y) https://a.dev/x."),
            vec!["https://a.dev/x".to_string(), "https://b.dev/y".to_string()]
        );
        assert!(urls("sin links").is_empty());
    }
}
