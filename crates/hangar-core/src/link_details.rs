//! What a link is about beyond its name, so a row can say it: a document's own title and
//! summary, a pull request's or issue's state and checks as `gh` gives them, and a ticket's
//! title and status from a Jira or Linear tool result in the transcript.
//!
//! Nothing here reaches the network: `gh` is run by hangard, which hands its output to
//! [`github_details`]; tickets come only from what the transcript already holds.

use crate::pr::Checks;
use crate::session_links::{self, Kind, LinkInfo, SOURCE_GH, SOURCE_TICKET};
use std::path::Path;

/// How much of a document is read for its title and summary.
pub const DOCUMENT_HEAD: usize = 256 * 1024;

/// The fields hangard asks `gh pr view --json` for.
pub const GH_PR_FIELDS: &str = "number,state,isDraft,url,title,statusCheckRollup,author,\
headRefName,baseRefName,additions,deletions,changedFiles,reviewDecision,updatedAt";

/// The fields hangard asks `gh issue view --json` for.
pub const GH_ISSUE_FIELDS: &str = "title,state";

/// How many tickets one tool result may name, so a search that lists hundreds does not fill
/// the store.
const MAX_TICKETS: usize = 50;

/// A document's own title and what it is about, each in one line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DocumentDetails {
    pub title: Option<String>,
    pub about: Option<String>,
}

/// The title and summary of the document at `path` whose text is `text`: for Markdown its
/// first `# heading` and first paragraph, for HTML its `<title>` and description.
pub fn document_details(path: &str, text: &str) -> DocumentDetails {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".html") || lower.ends_with(".htm") {
        let title = crate::artifacts::page_title(text);
        let about = crate::artifacts::page_about_besides(text, title.as_deref());
        return DocumentDetails { title, about };
    }
    let title = markdown_title(text);
    let about = markdown_about(text).filter(|a| Some(a) != title.as_ref());
    DocumentDetails { title, about }
}

/// [`document_details`] of the file at `path`, read up to [`DOCUMENT_HEAD`]; `None` when it
/// cannot be read.
pub fn read_document(path: &Path) -> Option<DocumentDetails> {
    use std::io::Read;
    let file = std::fs::File::open(path).ok()?;
    let mut head = Vec::new();
    file.take(DOCUMENT_HEAD as u64).read_to_end(&mut head).ok()?;
    let text = String::from_utf8_lossy(&head);
    Some(document_details(&path.to_string_lossy(), &text))
}

/// The lines of a Markdown text after its YAML front matter, and the front matter's `title`.
fn body_of(text: &str) -> (Vec<&str>, Option<String>) {
    let lines: Vec<&str> = text.lines().collect();
    if lines.first().map(|l| l.trim()) != Some("---") {
        return (lines, None);
    }
    let Some(end) = lines.iter().skip(1).position(|l| l.trim() == "---") else {
        return (lines, None);
    };
    let title = lines[1..=end].iter().find_map(|l| {
        let value = l.strip_prefix("title:")?.trim().trim_matches(['"', '\'']).trim();
        (!value.is_empty()).then(|| value.to_string())
    });
    (lines[end + 2..].to_vec(), title)
}

/// A Markdown text's first `# heading`, else its front matter's `title`.
pub fn markdown_title(text: &str) -> Option<String> {
    let (lines, front) = body_of(text);
    let mut fenced = false;
    for line in lines {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if !fenced && let Some(heading) = trimmed.strip_prefix("# ") {
            let heading = plain_markdown(heading);
            if !heading.is_empty() {
                return Some(session_links::cut(&heading, 120));
            }
        }
    }
    front.map(|t| session_links::cut(&t, 120))
}

/// A Markdown text's first paragraph, in one line: headings, code, tables, lists, rules,
/// pictures and comments are skipped; a quote counts as a paragraph.
pub fn markdown_about(text: &str) -> Option<String> {
    let (lines, _) = body_of(text);
    let mut fenced = false;
    let mut comment = false;
    let mut paragraph: Vec<String> = Vec::new();
    for line in lines {
        let trimmed = line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
            if !paragraph.is_empty() {
                break;
            }
            continue;
        }
        if fenced {
            continue;
        }
        if comment {
            comment = !trimmed.contains("-->");
            continue;
        }
        if trimmed.starts_with("<!--") {
            comment = !trimmed.contains("-->");
            continue;
        }
        let quote = trimmed.trim_start_matches('>').trim();
        let skipped = trimmed.is_empty()
            || trimmed.starts_with('#')
            || trimmed.starts_with('|')
            || trimmed.starts_with("![")
            || is_rule(trimmed)
            || is_list_item(trimmed)
            || quote.is_empty();
        if skipped {
            if !paragraph.is_empty() {
                break;
            }
            continue;
        }
        paragraph.push(quote.to_string());
    }
    let about = session_links::one_line(&plain_markdown(&paragraph.join(" ")));
    (about.chars().count() >= 3).then_some(about)
}

fn is_rule(line: &str) -> bool {
    line.len() >= 3
        && ["-", "*", "_", "="].iter().any(|c| line.chars().all(|l| l.to_string() == *c))
}

fn is_list_item(line: &str) -> bool {
    let bullet = ["- ", "* ", "+ "].iter().any(|b| line.starts_with(b));
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    let numbered = digits > 0 && line[digits..].starts_with(". ");
    bullet || numbered
}

/// Markdown inline text as plain text: links keep their text, pictures go, and the marks of
/// emphasis and code are dropped.
fn plain_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let picture = c == '!' && chars.get(i + 1) == Some(&'[');
        if c == '[' || picture {
            let open = if picture { i + 1 } else { i };
            let close = chars[open..].iter().position(|c| *c == ']').map(|p| open + p);
            if let Some(close) = close
                && chars.get(close + 1) == Some(&'(')
                && let Some(end) = chars[close..].iter().position(|c| *c == ')')
            {
                if !picture {
                    out.extend(&chars[open + 1..close]);
                }
                i = close + end + 1;
                continue;
            }
        }
        if !matches!(c, '*' | '`' | '_') {
            out.push(c);
        }
        i += 1;
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What `gh pr view` or `gh issue view --json …` printed for `url`, as a [`LinkInfo`] from
/// `gh`: its title, its state ([`crate::pr::PrState::slug`]) and, for a pull request, its
/// checks. `None` when the output has no title.
pub fn github_details(url: &str, json: &str) -> Option<LinkInfo> {
    let link = session_links::parse(url)?;
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let title = value.get("title")?.as_str()?.trim().to_string();
    if title.is_empty() {
        return None;
    }
    let draft = value.get("isDraft").and_then(|d| d.as_bool()).unwrap_or(false);
    let state = match value.get("state").and_then(|s| s.as_str()).map(str::to_ascii_uppercase) {
        Some(s) if s == "MERGED" => Some("merged"),
        Some(s) if s == "CLOSED" => Some("closed"),
        Some(s) if s == "OPEN" && draft => Some("draft"),
        Some(s) if s == "OPEN" => Some("open"),
        _ => None,
    };
    let checks = match link.kind {
        Kind::PullRequest => crate::pr::parse_status(json)
            .map(|s| s.checks)
            .filter(|c| c.passing + c.failing + c.running > 0),
        _ => None,
    };
    Some(LinkInfo {
        url: link.canonical,
        title: Some(title),
        source: SOURCE_GH.into(),
        state: state.map(str::to_string),
        checks,
        pr: (link.kind == Kind::PullRequest).then(|| pr_facts(&value)),
        ..LinkInfo::default()
    })
}

fn pr_facts(value: &serde_json::Value) -> session_links::PrFacts {
    let text = |key: &str| value.get(key).and_then(|v| v.as_str()).unwrap_or_default().to_string();
    let count = |key: &str| value.get(key).and_then(|v| v.as_u64()).unwrap_or_default();
    session_links::PrFacts {
        author: value.pointer("/author/login").and_then(|v| v.as_str()).unwrap_or_default().into(),
        head: text("headRefName"),
        base: text("baseRefName"),
        additions: count("additions"),
        deletions: count("deletions"),
        files: count("changedFiles"),
        review: text("reviewDecision"),
        updated_at: text("updatedAt"),
    }
}

/// Every ticket a Jira or Linear tool result names with its title: a Jira issue's `key`,
/// `fields.summary` and `fields.status.name`, a Linear issue's `identifier`, `title` and
/// `status`. Each is keyed by its bare key, as [`session_links::describe`] finds it.
pub fn tickets_in(value: &serde_json::Value, out: &mut Vec<LinkInfo>) {
    if out.len() >= MAX_TICKETS {
        return;
    }
    match value {
        serde_json::Value::Object(map) => {
            if let Some(ticket) = ticket_of(value) {
                out.retain(|t| t.url != ticket.url);
                out.push(ticket);
            }
            map.values().for_each(|inner| tickets_in(inner, out));
        }
        serde_json::Value::Array(items) => items.iter().for_each(|v| tickets_in(v, out)),
        _ => {}
    }
}

fn ticket_of(value: &serde_json::Value) -> Option<LinkInfo> {
    let text = |v: Option<&serde_json::Value>| {
        v.and_then(|v| v.as_str()).map(str::trim).filter(|t| !t.is_empty()).map(str::to_string)
    };
    let name_of =
        |v: Option<&serde_json::Value>| text(v).or_else(|| text(v.and_then(|v| v.get("name"))));
    let (key, title, state) = if let Some(fields) = value.get("fields") {
        let key = text(value.get("key"))?;
        (key, text(fields.get("summary"))?, name_of(fields.get("status")))
    } else {
        let key = text(value.get("identifier"))?;
        let state = name_of(value.get("status")).or_else(|| name_of(value.get("state")));
        (key, text(value.get("title"))?, state)
    };
    let key = key.to_uppercase();
    if crate::links::ticket_keys(&key) != [key.clone()] {
        return None;
    }
    Some(LinkInfo {
        url: key,
        title: Some(session_links::cut(&title, 120)),
        source: SOURCE_TICKET.into(),
        state,
        ..LinkInfo::default()
    })
}

/// A state as a row says it: a pull request's or issue's slug in Spanish (`abierto`,
/// `integrado`), a ticket's status as Jira or Linear names it, shouting made sentence case.
pub fn state_label(state: &str) -> String {
    if let Some(known) = crate::pr::PrState::from_slug(state) {
        return known.label().to_string();
    }
    let state = state.trim();
    let shouting = state.chars().any(char::is_alphabetic)
        && !state.chars().any(|c| c.is_alphabetic() && c.is_lowercase());
    if !shouting {
        return state.to_string();
    }
    let lower = state.to_lowercase();
    let mut chars = lower.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// A pull request's checks in a few words: the failing ones first, then those still
/// running, then all passing. `None` when it has none.
pub fn checks_label(checks: &Checks) -> Option<String> {
    let label = match (checks.failing, checks.running, checks.passing) {
        (0, 0, 0) => return None,
        (1, _, _) => "1 check falla".to_string(),
        (n, _, _) if n > 1 => format!("{n} checks fallan"),
        (_, 1, _) => "1 check en curso".to_string(),
        (_, n, _) if n > 1 => format!("{n} checks en curso"),
        (_, _, 1) => "1 check bien".to_string(),
        (_, _, n) => format!("{n} checks bien"),
    };
    Some(label)
}

/// What kind of page an artifact is, as its row says it.
pub fn artifact_kind(info: &LinkInfo) -> &'static str {
    if info.typed {
        return "Plantilla de claude.ai";
    }
    let file = info.served_at.as_deref().or(info.path.as_deref()).unwrap_or_default();
    match crate::artifacts::format_of(Path::new(file)) {
        crate::artifacts::Format::Markdown => "Markdown",
        crate::artifacts::Format::Html if info.files.len() > 1 => "Página HTML con archivos",
        crate::artifacts::Format::Html => "Página HTML",
        crate::artifacts::Format::Other => "Artifact",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_markdown_document_gives_its_first_heading_and_first_paragraph() {
        let text = "---\ntitle: From the front matter\n---\n\n<!-- generated -->\n\
            # Delivery plan\n\n> Status: draft\n\nWhat we ship on **Friday**, and\nwhy \
            [the order total](https://x/1) changes.\n\nSecond paragraph.\n";
        let details = document_details("/w/plan.md", text);
        assert_eq!(details.title.as_deref(), Some("Delivery plan"));
        assert_eq!(details.about.as_deref(), Some("Status: draft"));
        let plain = "# Delivery plan\n\n```rust\nfn main() {}\n```\n\n- a list\n\n| a | b |\n\n\
            What we ship on **Friday**, and\nwhy [the order total](https://x/1) changes.\n";
        assert_eq!(
            markdown_about(plain).as_deref(),
            Some("What we ship on Friday, and why the order total changes.")
        );
    }

    #[test]
    fn a_markdown_document_with_no_heading_uses_its_front_matter_title() {
        let text = "---\ntitle: \"Release notes\"\n---\nShort intro here.\n";
        let details = document_details("C:\\w\\notes.md", text);
        assert_eq!(details.title.as_deref(), Some("Release notes"));
        assert_eq!(details.about.as_deref(), Some("Short intro here."));
        let bare = document_details("/w/empty.md", "\n\n```\n# not a heading\n```\n");
        assert_eq!(bare, DocumentDetails::default());
    }

    #[test]
    fn an_html_document_gives_its_title_and_a_summary_that_is_not_the_title() {
        let text = "<html><head><title>Cuotas El Hato</title></head><body>\
            <h1>Cuotas El Hato</h1><p>Datos de demo para la capacitación.</p></body></html>";
        let details = document_details("/w/cuotas.html", text);
        assert_eq!(details.title.as_deref(), Some("Cuotas El Hato"));
        assert_eq!(details.about.as_deref(), Some("Datos de demo para la capacitación."));
        let described = "<title>X</title><meta name=\"description\" content=\"Plan &amp; fechas\">";
        assert_eq!(document_details("/w/x.htm", described).about.as_deref(), Some("Plan & fechas"));
    }

    #[test]
    fn a_document_is_read_from_disk_and_a_missing_one_gives_nothing() {
        let dir = std::env::temp_dir().join(format!("hangar-details-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("plan.md");
        std::fs::write(&file, "# Plan\n\nFirst step.\n").unwrap();
        let read = read_document(&file).unwrap();
        assert_eq!(
            (read.title.as_deref(), read.about.as_deref()),
            (Some("Plan"), Some("First step."))
        );
        assert_eq!(read_document(&dir.join("gone.md")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    const PR: &str = "https://github.com/acme/web/pull/87";

    #[test]
    fn a_pull_request_gives_its_title_state_and_checks() {
        let json = r#"{"number":87,"state":"OPEN","isDraft":false,"url":"https://github.com/acme/web/pull/87",
            "title":"Add currency","statusCheckRollup":[
            {"__typename":"CheckRun","name":"test","status":"COMPLETED","conclusion":"FAILURE"},
            {"__typename":"CheckRun","name":"lint","status":"COMPLETED","conclusion":"SUCCESS"}]}"#;
        let info = github_details(PR, json).unwrap();
        assert_eq!(info.title.as_deref(), Some("Add currency"));
        assert_eq!((info.source.as_str(), info.state.as_deref()), (SOURCE_GH, Some("open")));
        let checks = info.checks.unwrap();
        assert_eq!((checks.failing, checks.passing), (1, 1));
        assert_eq!(checks.failed, ["test"]);
        assert_eq!(checks_label(&checks).as_deref(), Some("1 check falla"));
    }

    #[test]
    fn a_pull_request_gives_its_author_branches_size_and_review() {
        let json = r#"{"title":"Add currency","state":"OPEN","author":{"login":"alex"},
            "headRefName":"feat/currency","baseRefName":"main","additions":120,"deletions":8,
            "changedFiles":5,"reviewDecision":"APPROVED","updatedAt":"2026-12-10T15:00:00Z"}"#;
        let facts = github_details(PR, json).unwrap().pr.unwrap();
        assert_eq!((facts.author.as_str(), facts.head.as_str()), ("alex", "feat/currency"));
        assert_eq!((facts.base.as_str(), facts.review.as_str()), ("main", "APPROVED"));
        assert_eq!((facts.additions, facts.deletions, facts.files), (120, 8, 5));
        assert_eq!(facts.updated_at, "2026-12-10T15:00:00Z");
    }

    #[test]
    fn drafts_merged_closed_and_issues_read_their_state() {
        let state = |url: &str, json: &str| github_details(url, json).and_then(|i| i.state);
        let draft = r#"{"number":1,"state":"OPEN","isDraft":true,"title":"WIP"}"#;
        assert_eq!(state(PR, draft).as_deref(), Some("draft"));
        let merged = r#"{"number":1,"state":"MERGED","title":"Done","statusCheckRollup":[]}"#;
        assert_eq!(state(PR, merged).as_deref(), Some("merged"));
        let merged_info = github_details(PR, merged).unwrap();
        assert_eq!(merged_info.checks, None, "no checks, no line about them");
        let issue = "https://github.com/acme/web/issues/12";
        let closed = r#"{"title":"Crash on start","state":"CLOSED"}"#;
        assert_eq!(state(issue, closed).as_deref(), Some("closed"));
        // An older `gh` or a fake that prints only the title still names it.
        let titled = github_details(PR, r#"{"title":"Only a title"}"#).unwrap();
        assert_eq!((titled.title.as_deref(), titled.state), (Some("Only a title"), None));
        assert_eq!(github_details(PR, r#"{"title":"  "}"#), None);
        assert_eq!(github_details(PR, "not json"), None);
    }

    #[test]
    fn states_and_checks_read_in_spanish() {
        assert_eq!(state_label("open"), "abierto");
        assert_eq!(state_label("merged"), "integrado");
        assert_eq!(state_label("closed"), "cerrado");
        assert_eq!(state_label("draft"), "borrador");
        assert_eq!(state_label("EN PRUEBAS"), "En pruebas");
        assert_eq!(state_label("In Progress"), "In Progress");
        let checks =
            |failing, running, passing| Checks { failing, running, passing, failed: Vec::new() };
        assert_eq!(checks_label(&checks(2, 1, 5)).as_deref(), Some("2 checks fallan"));
        assert_eq!(checks_label(&checks(0, 3, 5)).as_deref(), Some("3 checks en curso"));
        assert_eq!(checks_label(&checks(0, 0, 12)).as_deref(), Some("12 checks bien"));
        assert_eq!(checks_label(&checks(0, 0, 0)), None);
    }

    #[test]
    fn a_jira_result_names_its_tickets_with_their_status() {
        // Trimmed from a real getJiraIssue result: the issue and its parent, each with a status.
        let json: serde_json::Value = serde_json::from_str(
            r#"{"issues":{"nodes":[{"id":"69333","key":"FS-728","fields":{
            "summary":"Backend - Solicitudes de contacto: enviar correo",
            "parent":{"id":"67369","key":"FS-127","fields":{"summary":"Migraciones",
              "status":{"name":"EN PRUEBAS"}}},
            "status":{"name":"En curso","statusCategory":{"key":"indeterminate"}}}}]}}"#,
        )
        .unwrap();
        let mut found = Vec::new();
        tickets_in(&json, &mut found);
        let named: Vec<_> = found
            .iter()
            .map(|t| (t.url.as_str(), t.title.as_deref().unwrap(), t.state.as_deref()))
            .collect();
        assert_eq!(
            named,
            [
                ("FS-728", "Backend - Solicitudes de contacto: enviar correo", Some("En curso")),
                ("FS-127", "Migraciones", Some("EN PRUEBAS")),
            ]
        );
        assert!(found.iter().all(|t| t.source == SOURCE_TICKET));
    }

    #[test]
    fn a_linear_result_names_its_ticket_and_other_json_names_none() {
        let json: serde_json::Value = serde_json::from_str(
            r#"{"id":"x","identifier":"ENG-42","title":"Retry webhooks","status":"In Review"}"#,
        )
        .unwrap();
        let mut found = Vec::new();
        tickets_in(&json, &mut found);
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].url.as_str(), found[0].state.as_deref()),
            ("ENG-42", Some("In Review"))
        );
        let other: serde_json::Value =
            serde_json::from_str(r#"{"key":"not a key","fields":{"summary":"x"}}"#).unwrap();
        let mut none = Vec::new();
        tickets_in(&other, &mut none);
        assert!(none.is_empty());
    }

    #[test]
    fn an_artifact_says_what_kind_of_page_it_is() {
        let info = |path: &str| LinkInfo { path: Some(path.into()), ..LinkInfo::default() };
        assert_eq!(artifact_kind(&info("/t/palettes.html")), "Página HTML");
        assert_eq!(artifact_kind(&info("/t/notes.md")), "Markdown");
        assert_eq!(artifact_kind(&LinkInfo::default()), "Artifact");
        let typed = LinkInfo { typed: true, ..info("/t/deck.html") };
        assert_eq!(artifact_kind(&typed), "Plantilla de claude.ai");
    }
}
