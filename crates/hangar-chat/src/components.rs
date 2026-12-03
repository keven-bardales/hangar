//! Visual components an agent writes into an answer. A fenced block whose language is `hangar`
//! holds one JSON object with a `type`, and the client draws it instead of the code: option
//! cards, KPI tiles, charts, flow diagrams, checklists, timelines, notes, key/value cards, JSON
//! trees, diffs, pictures, folder trees and progress bars.
//!
//! This module reads and checks that object and does the arithmetic the drawing needs (chart
//! scales, flow layers, a diff's lines, a folder tree), toolkit-free so it can be unit tested.
//! Whatever it cannot read is `None`, and the client shows the block as ordinary code, so
//! nothing the agent wrote is lost. Big inputs are clipped here, so one block cannot stall a
//! frame.

use serde::Deserialize;
use serde_json::Value;

/// The fence language that marks a component.
pub const LANGUAGE: &str = "hangar";
/// A body longer than this is shown as code: no component needs that much.
pub const MAX_BODY: usize = 256 * 1024;
/// Option cards drawn side by side.
pub const MAX_OPTIONS: usize = 12;
/// Rows of a list-like component (tiles, steps, events, key/value rows, bars).
pub const MAX_ITEMS: usize = 40;
/// Pros or cons of one option.
pub const MAX_POINTS_PER_OPTION: usize = 12;
/// Points of one chart series, and labels of a chart.
pub const MAX_POINTS: usize = 200;
/// Series of one chart.
pub const MAX_SERIES: usize = 8;
/// Nodes of a flow diagram.
pub const MAX_NODES: usize = 60;
/// Arrows of a flow diagram.
pub const MAX_EDGES: usize = 150;
/// How deep a JSON tree is unfolded before its rest reads "…".
pub const MAX_JSON_DEPTH: usize = 8;
/// Rows of a JSON tree.
pub const MAX_JSON_ROWS: usize = 500;
/// Lines on each side of a diff.
pub const MAX_DIFF_LINES: usize = 400;
/// Paths of a folder tree.
pub const MAX_TREE_PATHS: usize = 300;
/// Characters of any one string; longer ones end in "…".
pub const MAX_TEXT: usize = 600;

/// A component read from a fence.
#[derive(Clone, Debug, PartialEq)]
pub struct Component {
    pub title: Option<String>,
    pub body: Body,
    /// How many items were left out to stay within the limits above.
    pub clipped: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    Options(Vec<Choice>),
    Stats(Vec<Stat>),
    Chart(Chart),
    Flow(Flow),
    Steps(Vec<Step>),
    Timeline(Vec<Event>),
    Callout { tone: Tone, text: String },
    Kv(Vec<(String, String)>),
    Json(Vec<JsonRow>),
    Diff { path: Option<String>, lines: Vec<DiffRow> },
    Image { source: Source, caption: Option<String> },
    Tree(Vec<TreeRow>),
    Progress(Vec<Bar>),
}

/// The colour family a part is drawn in; each client maps it to its palette.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Neutral,
    Info,
    Ok,
    Warn,
    Danger,
}

impl Tone {
    fn read(said: Option<&str>) -> Tone {
        match said.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("info" | "accent" | "blue") => Tone::Info,
            Some("ok" | "success" | "good" | "green" | "done") => Tone::Ok,
            Some("warn" | "warning" | "amber" | "yellow") => Tone::Warn,
            Some("danger" | "error" | "bad" | "red" | "failed") => Tone::Danger,
            _ => Tone::Neutral,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub name: String,
    pub summary: Option<String>,
    pub pros: Vec<String>,
    pub cons: Vec<String>,
    pub cost: Option<String>,
    pub recommended: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stat {
    pub label: String,
    pub value: String,
    pub delta: Option<String>,
    pub tone: Tone,
}

impl Stat {
    /// The delta's colour: its tone, or its sign when no tone was given.
    pub fn delta_tone(&self) -> Tone {
        if self.tone != Tone::Neutral {
            return self.tone;
        }
        match self.delta.as_deref().map(str::trim_start) {
            Some(d) if d.starts_with('+') || d.starts_with('↑') => Tone::Ok,
            Some(d) if d.starts_with('-') || d.starts_with('−') || d.starts_with('↓') => {
                Tone::Danger
            }
            _ => Tone::Neutral,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChartKind {
    Bar,
    Line,
    Area,
    Pie,
    Donut,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chart {
    pub kind: ChartKind,
    pub labels: Vec<String>,
    pub series: Vec<Series>,
    pub unit: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    pub name: String,
    pub values: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Flow {
    /// Layers run top to bottom instead of left to right.
    pub down: bool,
    pub nodes: Vec<FlowNode>,
    pub edges: Vec<FlowEdge>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FlowNode {
    pub id: String,
    pub label: String,
    pub tone: Tone,
}

/// An arrow between two nodes, by their index in [`Flow::nodes`].
#[derive(Clone, Debug, PartialEq)]
pub struct FlowEdge {
    pub from: usize,
    pub to: usize,
    pub label: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Done,
    Doing,
    Todo,
    Failed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub label: String,
    pub status: Status,
    pub detail: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub at: String,
    pub label: String,
    pub detail: Option<String>,
    pub tone: Tone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JsonKind {
    Object,
    Array,
    Text,
    Number,
    Bool,
    Null,
    /// What was left out past the depth or row limit.
    More,
}

/// One row of a JSON tree, in reading order. A branch's descendants are the rows up to `end`,
/// so folding it skips straight there.
#[derive(Clone, Debug, PartialEq)]
pub struct JsonRow {
    pub depth: usize,
    pub key: Option<String>,
    pub kind: JsonKind,
    /// A leaf's value as JSON, or a branch's size (`{3}`, `[5]`).
    pub text: String,
    pub end: usize,
}

impl JsonRow {
    pub fn is_branch(&self) -> bool {
        matches!(self.kind, JsonKind::Object | JsonKind::Array)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffMark {
    Same,
    Added,
    Removed,
    /// A hunk header or a file header of a patch.
    Hunk,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DiffRow {
    pub mark: DiffMark,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Path(String),
    Url(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct TreeRow {
    pub depth: usize,
    pub name: String,
    pub dir: bool,
    pub highlight: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub label: String,
    pub value: f64,
    pub max: f64,
}

impl Bar {
    /// How full the bar is, between 0 and 1.
    pub fn fraction(&self) -> f64 {
        if self.max > 0.0 { (self.value / self.max).clamp(0.0, 1.0) } else { 0.0 }
    }
}

/// The component a fence holds, or `None` when it is not one or cannot be read.
pub fn parse(language: &str, body: &str) -> Option<Component> {
    if !language.trim().eq_ignore_ascii_case(LANGUAGE) || body.len() > MAX_BODY {
        return None;
    }
    let mut value: Value = serde_json::from_str(body).ok()?;
    let object = value.as_object_mut()?;
    let kind = object.get("type")?.as_str()?.trim().to_ascii_lowercase();
    object.insert("type".into(), Value::String(kind));
    let title = object.get("title").map(text).filter(|t| !t.trim().is_empty()).map(clip);
    let raw = Raw::deserialize(value).ok()?;
    let mut cut = 0;
    let body = raw.read(&mut cut)?;
    Some(Component { title, body, clipped: cut })
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Raw {
    Options {
        options: Vec<RawChoice>,
    },
    Stats {
        items: Vec<RawStat>,
    },
    Chart {
        kind: Option<String>,
        #[serde(default)]
        labels: Vec<Value>,
        series: Vec<RawSeries>,
        unit: Option<String>,
    },
    Flow {
        direction: Option<String>,
        nodes: Vec<RawNode>,
        #[serde(default)]
        edges: Vec<RawEdge>,
    },
    Steps {
        steps: Vec<RawStep>,
    },
    Timeline {
        events: Vec<RawEvent>,
    },
    Callout {
        tone: Option<String>,
        text: String,
    },
    Kv {
        rows: Vec<Vec<Value>>,
    },
    Json {
        data: Value,
    },
    Diff {
        path: Option<String>,
        before: Option<String>,
        after: Option<String>,
        patch: Option<String>,
    },
    Image {
        path: Option<String>,
        url: Option<String>,
        caption: Option<String>,
    },
    Tree {
        paths: Vec<String>,
        #[serde(default)]
        highlight: Vec<String>,
    },
    Progress {
        items: Vec<RawBar>,
    },
}

#[derive(Deserialize)]
struct RawChoice {
    name: Value,
    summary: Option<Value>,
    #[serde(default)]
    pros: Vec<Value>,
    #[serde(default)]
    cons: Vec<Value>,
    cost: Option<Value>,
    #[serde(default)]
    recommended: bool,
}

#[derive(Deserialize)]
struct RawStat {
    label: Value,
    value: Value,
    delta: Option<Value>,
    tone: Option<String>,
}

#[derive(Deserialize)]
struct RawSeries {
    #[serde(default)]
    name: Value,
    values: Vec<Value>,
}

#[derive(Deserialize)]
struct RawNode {
    id: Value,
    label: Option<Value>,
    tone: Option<String>,
}

#[derive(Deserialize)]
struct RawEdge {
    from: Value,
    to: Value,
    label: Option<Value>,
}

#[derive(Deserialize)]
struct RawStep {
    label: Value,
    status: Option<String>,
    detail: Option<Value>,
}

#[derive(Deserialize)]
struct RawEvent {
    #[serde(default)]
    at: Value,
    label: Value,
    detail: Option<Value>,
    tone: Option<String>,
}

#[derive(Deserialize)]
struct RawBar {
    label: Value,
    value: f64,
    #[serde(default = "hundred")]
    max: f64,
}

fn hundred() -> f64 {
    100.0
}

impl Raw {
    fn read(self, cut: &mut usize) -> Option<Body> {
        let body = match self {
            Raw::Options { options } => Body::Options(
                take(options, MAX_OPTIONS, cut)
                    .into_iter()
                    .map(|o| Choice {
                        name: clip(text(&o.name)),
                        summary: some_text(o.summary),
                        pros: texts(o.pros, MAX_POINTS_PER_OPTION, cut),
                        cons: texts(o.cons, MAX_POINTS_PER_OPTION, cut),
                        cost: some_text(o.cost),
                        recommended: o.recommended,
                    })
                    .collect(),
            ),
            Raw::Stats { items } => Body::Stats(
                take(items, MAX_ITEMS, cut)
                    .into_iter()
                    .map(|s| Stat {
                        label: clip(text(&s.label)),
                        value: clip(text(&s.value)),
                        delta: some_text(s.delta),
                        tone: Tone::read(s.tone.as_deref()),
                    })
                    .collect(),
            ),
            Raw::Chart { kind, labels, series, unit } => {
                Body::Chart(chart(kind.as_deref(), labels, series, unit, cut)?)
            }
            Raw::Flow { direction, nodes, edges } => {
                Body::Flow(flow(direction.as_deref(), nodes, edges, cut))
            }
            Raw::Steps { steps } => Body::Steps(
                take(steps, MAX_ITEMS, cut)
                    .into_iter()
                    .map(|s| Step {
                        label: clip(text(&s.label)),
                        status: status(s.status.as_deref()),
                        detail: some_text(s.detail),
                    })
                    .collect(),
            ),
            Raw::Timeline { events } => Body::Timeline(
                take(events, MAX_ITEMS, cut)
                    .into_iter()
                    .map(|e| Event {
                        at: clip(text(&e.at)),
                        label: clip(text(&e.label)),
                        detail: some_text(e.detail),
                        tone: Tone::read(e.tone.as_deref()),
                    })
                    .collect(),
            ),
            Raw::Callout { tone, text } => {
                if text.trim().is_empty() {
                    return None;
                }
                Body::Callout { tone: Tone::read(tone.as_deref()), text: clip(text) }
            }
            Raw::Kv { rows } => Body::Kv(
                take(rows, MAX_ITEMS, cut)
                    .into_iter()
                    .filter_map(|row| {
                        let key = row.first().map(text)?;
                        let value = row.get(1).map(text).unwrap_or_default();
                        Some((clip(key), clip(value)))
                    })
                    .collect(),
            ),
            Raw::Json { data } => Body::Json(json_rows(&data, cut)),
            Raw::Diff { path, before, after, patch } => {
                let lines = match (patch, before, after) {
                    (Some(patch), _, _) => patch_rows(&patch, cut),
                    (None, Some(before), Some(after)) => line_diff(&before, &after, cut),
                    _ => return None,
                };
                Body::Diff { path: path.map(clip), lines }
            }
            Raw::Image { path, url, caption } => {
                let source = match (path, url) {
                    (Some(path), _) if !path.trim().is_empty() => Source::Path(path),
                    (_, Some(url)) if url.starts_with("http://") || url.starts_with("https://") => {
                        Source::Url(url)
                    }
                    _ => return None,
                };
                Body::Image { source, caption: caption.filter(|c| !c.is_empty()).map(clip) }
            }
            Raw::Tree { paths, highlight } => {
                Body::Tree(tree(&take(paths, MAX_TREE_PATHS, cut), &highlight))
            }
            Raw::Progress { items } => Body::Progress(
                take(items, MAX_ITEMS, cut)
                    .into_iter()
                    .map(|b| Bar { label: clip(text(&b.label)), value: b.value, max: b.max })
                    .collect(),
            ),
        };
        (!body_is_empty(&body)).then_some(body)
    }
}

/// Nothing to draw: the code shows instead.
fn body_is_empty(body: &Body) -> bool {
    match body {
        Body::Options(v) => v.is_empty(),
        Body::Stats(v) => v.is_empty(),
        Body::Chart(c) => c.series.is_empty() || c.labels.is_empty(),
        Body::Flow(f) => f.nodes.is_empty(),
        Body::Steps(v) => v.is_empty(),
        Body::Timeline(v) => v.is_empty(),
        Body::Kv(v) => v.is_empty(),
        Body::Json(v) => v.is_empty(),
        Body::Diff { lines, .. } => lines.is_empty(),
        Body::Tree(v) => v.is_empty(),
        Body::Progress(v) => v.is_empty(),
        Body::Callout { .. } | Body::Image { .. } => false,
    }
}

/// A JSON value as the words a person reads: strings bare, everything else as JSON.
fn text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn some_text(value: Option<Value>) -> Option<String> {
    value.map(|v| clip(text(&v))).filter(|t| !t.trim().is_empty())
}

fn texts(values: Vec<Value>, most: usize, cut: &mut usize) -> Vec<String> {
    take(values, most, cut).iter().map(|v| clip(text(v))).collect()
}

fn clip(said: String) -> String {
    if said.chars().count() <= MAX_TEXT {
        return said;
    }
    let mut kept: String = said.chars().take(MAX_TEXT).collect();
    kept.push('…');
    kept
}

fn take<T>(mut items: Vec<T>, most: usize, cut: &mut usize) -> Vec<T> {
    if items.len() > most {
        *cut += items.len() - most;
        items.truncate(most);
    }
    items
}

fn number(value: &Value) -> f64 {
    match value {
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::String(s) => s.trim().parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

fn status(said: Option<&str>) -> Status {
    match said.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("done" | "ok" | "complete" | "completed" | "passed") => Status::Done,
        Some("doing" | "in_progress" | "in-progress" | "active" | "running") => Status::Doing,
        Some("failed" | "fail" | "error" | "blocked") => Status::Failed,
        _ => Status::Todo,
    }
}

fn chart(
    kind: Option<&str>,
    labels: Vec<Value>,
    series: Vec<RawSeries>,
    unit: Option<String>,
    cut: &mut usize,
) -> Option<Chart> {
    let kind = match kind.map(|k| k.trim().to_ascii_lowercase()).as_deref() {
        None | Some("bar" | "bars" | "column") => ChartKind::Bar,
        Some("line") => ChartKind::Line,
        Some("area") => ChartKind::Area,
        Some("pie") => ChartKind::Pie,
        Some("donut" | "doughnut") => ChartKind::Donut,
        Some(_) => return None,
    };
    let series: Vec<Series> = take(series, MAX_SERIES, cut)
        .into_iter()
        .enumerate()
        .map(|(at, s)| {
            let name = text(&s.name);
            Series {
                name: clip(if name.is_empty() { format!("Serie {}", at + 1) } else { name }),
                values: take(s.values, MAX_POINTS, cut).iter().map(number).collect(),
            }
        })
        .collect();
    let longest = series.iter().map(|s| s.values.len()).max().unwrap_or(0);
    let mut labels: Vec<String> =
        take(labels, MAX_POINTS, cut).iter().map(|l| clip(text(l))).collect();
    // Points without a label are named by their place, so none goes undrawn.
    while labels.len() < longest {
        labels.push((labels.len() + 1).to_string());
    }
    Some(Chart { kind, labels, series, unit: unit.filter(|u| !u.is_empty()) })
}

fn flow(
    direction: Option<&str>,
    nodes: Vec<RawNode>,
    edges: Vec<RawEdge>,
    cut: &mut usize,
) -> Flow {
    let down = matches!(direction.map(str::trim), Some("down" | "vertical" | "TB" | "TD"));
    let mut out: Vec<FlowNode> = Vec::new();
    for node in take(nodes, MAX_NODES, cut) {
        let id = text(&node.id);
        if out.iter().any(|n| n.id == id) {
            continue;
        }
        let label = node.label.map(|l| text(&l)).filter(|l| !l.is_empty()).unwrap_or(id.clone());
        out.push(FlowNode { id, label: clip(label), tone: Tone::read(node.tone.as_deref()) });
    }
    let at = |id: &Value| {
        let id = text(id);
        out.iter().position(|n| n.id == id)
    };
    let edges = take(edges, MAX_EDGES, cut)
        .into_iter()
        .filter_map(|e| {
            Some(FlowEdge { from: at(&e.from)?, to: at(&e.to)?, label: some_text(e.label) })
        })
        .collect();
    Flow { down, nodes: out, edges }
}

fn json_rows(data: &Value, cut: &mut usize) -> Vec<JsonRow> {
    let mut rows = Vec::new();
    json_into(data, None, 0, &mut rows, cut);
    rows
}

fn json_into(
    value: &Value,
    key: Option<String>,
    depth: usize,
    rows: &mut Vec<JsonRow>,
    cut: &mut usize,
) {
    if rows.len() >= MAX_JSON_ROWS {
        *cut += 1;
        return;
    }
    let at = rows.len();
    let (kind, said) = match value {
        Value::Object(map) => (JsonKind::Object, format!("{{{}}}", map.len())),
        Value::Array(items) => (JsonKind::Array, format!("[{}]", items.len())),
        Value::String(s) => (JsonKind::Text, clip(Value::String(s.clone()).to_string())),
        Value::Number(n) => (JsonKind::Number, n.to_string()),
        Value::Bool(b) => (JsonKind::Bool, b.to_string()),
        Value::Null => (JsonKind::Null, "null".into()),
    };
    rows.push(JsonRow { depth, key: key.map(clip), kind, text: said, end: at + 1 });
    let children: Vec<(Option<String>, &Value)> = match value {
        Value::Object(map) => map.iter().map(|(k, v)| (Some(k.clone()), v)).collect(),
        Value::Array(items) => {
            items.iter().enumerate().map(|(i, v)| (Some(i.to_string()), v)).collect()
        }
        _ => Vec::new(),
    };
    if !children.is_empty() && depth + 1 >= MAX_JSON_DEPTH {
        *cut += children.len();
        rows.push(JsonRow {
            depth: depth + 1,
            key: None,
            kind: JsonKind::More,
            text: "…".into(),
            end: rows.len() + 1,
        });
    } else {
        for (key, child) in children {
            json_into(child, key, depth + 1, rows, cut);
        }
    }
    rows[at].end = rows.len();
}

fn patch_rows(patch: &str, cut: &mut usize) -> Vec<DiffRow> {
    let lines: Vec<&str> = patch.lines().collect();
    let lines = take(lines, MAX_DIFF_LINES * 2, cut);
    lines
        .into_iter()
        .map(|line| {
            let (mark, rest) = if line.starts_with("+++") || line.starts_with("---") {
                (DiffMark::Hunk, line)
            } else if let Some(rest) = line.strip_prefix('+') {
                (DiffMark::Added, rest)
            } else if let Some(rest) = line.strip_prefix('-') {
                (DiffMark::Removed, rest)
            } else if let Some(rest) = line.strip_prefix(' ') {
                (DiffMark::Same, rest)
            } else if line.is_empty() {
                (DiffMark::Same, line)
            } else {
                (DiffMark::Hunk, line)
            };
            DiffRow { mark, text: clip(rest.to_string()) }
        })
        .collect()
}

/// The lines of `after` against `before`, by their longest common run of lines.
pub fn line_diff(before: &str, after: &str, cut: &mut usize) -> Vec<DiffRow> {
    let a = take(before.lines().collect::<Vec<_>>(), MAX_DIFF_LINES, cut);
    let b = take(after.lines().collect::<Vec<_>>(), MAX_DIFF_LINES, cut);
    let (n, m) = (a.len(), b.len());
    // common[i][j]: the longest common run of a[i..] and b[j..].
    let mut common = vec![0u16; (n + 1) * (m + 1)];
    let at = |i: usize, j: usize| i * (m + 1) + j;
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            common[at(i, j)] = if a[i] == b[j] {
                common[at(i + 1, j + 1)] + 1
            } else {
                common[at(i + 1, j)].max(common[at(i, j + 1)])
            };
        }
    }
    let row = |mark, text: &str| DiffRow { mark, text: clip(text.to_string()) };
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < n || j < m {
        if i < n && j < m && a[i] == b[j] {
            out.push(row(DiffMark::Same, a[i]));
            i += 1;
            j += 1;
        } else if i < n && (j == m || common[at(i + 1, j)] >= common[at(i, j + 1)]) {
            // On a tie the removed line goes first, as `git diff` shows a replaced line.
            out.push(row(DiffMark::Removed, a[i]));
            i += 1;
        } else {
            out.push(row(DiffMark::Added, b[j]));
            j += 1;
        }
    }
    out
}

/// Paths as a folder tree, in the order they first appear, each folder before what it holds.
pub fn tree(paths: &[String], highlight: &[String]) -> Vec<TreeRow> {
    #[derive(Default)]
    struct Node {
        name: String,
        full: String,
        dir: bool,
        children: Vec<Node>,
    }
    let parts = |path: &str| -> Vec<String> {
        path.split(['/', '\\']).filter(|p| !p.is_empty() && *p != ".").map(str::to_string).collect()
    };
    let lit: Vec<String> = highlight.iter().map(|h| parts(h).join("/")).collect();
    let mut root = Node::default();
    for path in paths {
        let names = parts(path);
        let ends_dir = path.ends_with('/') || path.ends_with('\\');
        let mut node = &mut root;
        for (at, name) in names.iter().enumerate() {
            let full = names[..=at].join("/");
            let found = node.children.iter().position(|c| c.name == *name);
            let index = found.unwrap_or_else(|| {
                node.children.push(Node { name: name.clone(), full, ..Node::default() });
                node.children.len() - 1
            });
            node = &mut node.children[index];
            if at + 1 < names.len() || ends_dir {
                node.dir = true;
            }
        }
    }
    fn walk(node: &Node, depth: usize, lit: &[String], out: &mut Vec<TreeRow>) {
        for child in &node.children {
            out.push(TreeRow {
                depth,
                name: clip(child.name.clone()),
                dir: child.dir || !child.children.is_empty(),
                highlight: lit.contains(&child.full),
            });
            walk(child, depth + 1, lit, out);
        }
    }
    let mut out = Vec::new();
    walk(&root, 0, &lit, &mut out);
    out
}

/// A chart's value axis: its ends and the round values marked on it.
#[derive(Clone, Debug, PartialEq)]
pub struct Axis {
    pub lo: f64,
    pub hi: f64,
    pub ticks: Vec<f64>,
}

impl Axis {
    /// Where `value` falls between the ends, 0 at `lo` and 1 at `hi`.
    pub fn place(&self, value: f64) -> f64 {
        if self.hi > self.lo { (value - self.lo) / (self.hi - self.lo) } else { 0.0 }
    }
}

/// An axis with about `count` round ticks covering every value; from zero when `from_zero`
/// (bars and areas start at zero, or their heights would lie).
pub fn axis(values: impl IntoIterator<Item = f64>, from_zero: bool, count: usize) -> Axis {
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for v in values.into_iter().filter(|v| v.is_finite()) {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    if !lo.is_finite() {
        (lo, hi) = (0.0, 1.0);
    }
    if from_zero {
        lo = lo.min(0.0);
        hi = hi.max(0.0);
    }
    if (hi - lo).abs() < f64::EPSILON {
        let pad = if lo == 0.0 { 1.0 } else { lo.abs() * 0.1 };
        (lo, hi) = (lo - pad, hi + pad);
        if from_zero && lo < 0.0 && hi > 0.0 && (lo + pad).abs() < f64::EPSILON {
            lo = 0.0;
        }
    }
    let step = nice_step((hi - lo) / count.max(1) as f64);
    // Rounded to the step's decimals, so 3 × 0.1 reads 0.3 on the axis.
    let decimals = (-step.log10().floor()).max(0.0) as usize + 1;
    let round = |v: f64| format!("{v:.decimals$}").parse::<f64>().unwrap_or(v);
    let first = (lo / step + 1e-9).floor() as i64;
    let last = (hi / step - 1e-9).ceil() as i64;
    let ticks: Vec<f64> = (first..=last).map(|k| round(k as f64 * step)).collect();
    Axis { lo: round(first as f64 * step), hi: round(last as f64 * step), ticks }
}

/// The round number (1, 2, 2.5 or 5 times a power of ten) at or above `raw`.
fn nice_step(raw: f64) -> f64 {
    if raw.is_nan() || raw <= 0.0 || raw.is_infinite() {
        return 1.0;
    }
    let magnitude = 10f64.powf(raw.log10().floor());
    let norm = raw / magnitude;
    let nice = [1.0, 2.0, 2.5, 5.0, 10.0].into_iter().find(|n| *n >= norm - 1e-9).unwrap_or(10.0);
    nice * magnitude
}

/// Each value's share of a pie, negatives counting as nothing; empty when all are nothing.
pub fn shares(values: &[f64]) -> Vec<f64> {
    let total: f64 = values.iter().map(|v| v.max(0.0)).sum();
    if total <= 0.0 {
        return Vec::new();
    }
    values.iter().map(|v| v.max(0.0) / total).collect()
}

/// A number as an axis or a tile reads it: `1200`, `12.5k`, `3.4M`, `0.25`.
pub fn short_number(value: f64) -> String {
    let abs = value.abs();
    let (scaled, suffix) = if abs >= 1e9 {
        (value / 1e9, "B")
    } else if abs >= 1e6 {
        (value / 1e6, "M")
    } else if abs >= 1e4 {
        (value / 1e3, "k")
    } else {
        (value, "")
    };
    let mut said = format!("{scaled:.2}");
    while said.contains('.') && (said.ends_with('0') || said.ends_with('.')) {
        said.pop();
    }
    if said == "-0" {
        said = "0".into();
    }
    format!("{said}{suffix}")
}

/// Each node's layer, by the longest path from a node nothing points to, and the order of the
/// nodes inside each layer, so arrows cross as little as a quick pass can manage. Arrows that
/// close a cycle are left out of the layering, so a loop still draws.
pub fn layers(nodes: usize, edges: &[(usize, usize)]) -> Vec<Vec<usize>> {
    if nodes == 0 {
        return Vec::new();
    }
    let edges: Vec<(usize, usize)> =
        edges.iter().copied().filter(|(a, b)| a != b && *a < nodes && *b < nodes).collect();
    let mut next: Vec<Vec<usize>> = vec![Vec::new(); nodes];
    for &(a, b) in &edges {
        next[a].push(b);
    }
    // Back edges by depth-first search from each node in input order.
    #[derive(Clone, Copy, PartialEq)]
    enum Seen {
        No,
        Open,
        Closed,
    }
    let mut seen = vec![Seen::No; nodes];
    let mut back: Vec<(usize, usize)> = Vec::new();
    for start in 0..nodes {
        if seen[start] != Seen::No {
            continue;
        }
        let mut stack = vec![(start, 0usize)];
        seen[start] = Seen::Open;
        while let Some((node, child)) = stack.pop() {
            if let Some(&to) = next[node].get(child) {
                stack.push((node, child + 1));
                match seen[to] {
                    Seen::No => {
                        seen[to] = Seen::Open;
                        stack.push((to, 0));
                    }
                    Seen::Open => back.push((node, to)),
                    Seen::Closed => {}
                }
            } else {
                seen[node] = Seen::Closed;
            }
        }
    }
    let forward: Vec<(usize, usize)> = edges.into_iter().filter(|e| !back.contains(e)).collect();
    // Longest path over the acyclic rest, in topological order.
    let mut incoming = vec![0usize; nodes];
    for &(_, b) in &forward {
        incoming[b] += 1;
    }
    let mut ready: Vec<usize> = (0..nodes).filter(|&n| incoming[n] == 0).collect();
    ready.reverse();
    let mut layer = vec![0usize; nodes];
    while let Some(node) = ready.pop() {
        for &(a, b) in forward.iter().filter(|(a, _)| *a == node) {
            layer[b] = layer[b].max(layer[a] + 1);
            incoming[b] -= 1;
            if incoming[b] == 0 {
                ready.push(b);
            }
        }
    }
    let deepest = layer.iter().copied().max().unwrap_or(0);
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); deepest + 1];
    for (node, &l) in layer.iter().enumerate() {
        out[l].push(node);
    }
    // Each node sits near the average place of what points to it.
    for l in 1..out.len() {
        let above = &out[l - 1];
        let mut keyed: Vec<(f64, usize)> = out[l]
            .iter()
            .enumerate()
            .map(|(place, &node)| {
                let from: Vec<f64> = forward
                    .iter()
                    .filter(|(_, b)| *b == node)
                    .filter_map(|(a, _)| above.iter().position(|x| x == a))
                    .map(|p| p as f64)
                    .collect();
                let key = if from.is_empty() {
                    place as f64
                } else {
                    from.iter().sum::<f64>() / from.len() as f64
                };
                (key, node)
            })
            .collect();
        keyed.sort_by(|x, y| x.0.total_cmp(&y.0));
        out[l] = keyed.into_iter().map(|(_, n)| n).collect();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(body: &str) -> Component {
        parse("hangar", body).unwrap_or_else(|| panic!("{body} is a component"))
    }

    #[test]
    fn only_a_hangar_fence_is_a_component() {
        let body = r#"{"type":"callout","tone":"warn","text":"Ojo"}"#;
        assert!(parse("json", body).is_none());
        assert!(parse("", body).is_none());
        assert!(parse(" Hangar ", body).is_some(), "the fence name is read loosely");
    }

    #[test]
    fn broken_json_an_unknown_type_or_a_missing_field_is_not_a_component() {
        assert!(parse("hangar", "{\"type\": \"stats\", ").is_none(), "invalid JSON");
        assert!(parse("hangar", r#"{"type":"carousel","items":[]}"#).is_none(), "unknown type");
        assert!(parse("hangar", r#"{"items":[]}"#).is_none(), "no type");
        assert!(parse("hangar", r#"[1,2]"#).is_none(), "not an object");
        assert!(parse("hangar", r#"{"type":"callout","tone":"info"}"#).is_none(), "no text");
        assert!(parse("hangar", r#"{"type":"options"}"#).is_none(), "no options");
        assert!(parse("hangar", r#"{"type":"options","options":[]}"#).is_none(), "nothing to draw");
        assert!(
            parse("hangar", r#"{"type":"chart","kind":"radar","series":[{"values":[1]}]}"#)
                .is_none()
        );
        assert!(parse("hangar", r#"{"type":"image"}"#).is_none(), "an image needs a source");
        let huge = format!(r#"{{"type":"callout","text":"{}"}}"#, "x".repeat(MAX_BODY));
        assert!(parse("hangar", &huge).is_none(), "a body past the limit");
    }

    #[test]
    fn options_keep_their_cards_and_the_recommended_one() {
        let c = read(
            r#"{"type":"options","title":"¿Qué base?","options":[
                {"name":"Postgres","summary":"Relacional","pros":["SQL"],"cons":["Ops"],"cost":"$$","recommended":true},
                {"name":"SQLite"}]}"#,
        );
        assert_eq!(c.title.as_deref(), Some("¿Qué base?"));
        let Body::Options(options) = c.body else { panic!("options") };
        assert_eq!(options.len(), 2);
        assert!(options[0].recommended && !options[1].recommended);
        assert_eq!(options[0].pros, vec!["SQL"]);
        assert_eq!(options[0].cost.as_deref(), Some("$$"));
        assert!(options[1].summary.is_none());
    }

    #[test]
    fn options_past_the_limit_are_clipped_and_counted() {
        let many: Vec<String> = (0..20).map(|i| format!(r#"{{"name":"o{i}"}}"#)).collect();
        let c = read(&format!(r#"{{"type":"options","options":[{}]}}"#, many.join(",")));
        let Body::Options(options) = c.body else { panic!("options") };
        assert_eq!(options.len(), MAX_OPTIONS);
        assert_eq!(c.clipped, 20 - MAX_OPTIONS);
    }

    #[test]
    fn stats_read_numbers_as_text_and_colour_deltas_by_sign() {
        let c = read(
            r#"{"type":"stats","items":[
                {"label":"Usuarios","value":1200,"delta":"+12%"},
                {"label":"Errores","value":"3","delta":"-2","tone":"ok"},
                {"label":"Latencia","value":"120 ms","delta":"−5%"}]}"#,
        );
        let Body::Stats(items) = c.body else { panic!("stats") };
        assert_eq!(items[0].value, "1200");
        assert_eq!(items[0].delta_tone(), Tone::Ok);
        assert_eq!(items[1].delta_tone(), Tone::Ok, "an explicit tone wins over the sign");
        assert_eq!(items[2].delta_tone(), Tone::Danger);
    }

    #[test]
    fn charts_read_every_kind_and_name_unlabelled_points() {
        for (kind, want) in [
            ("bar", ChartKind::Bar),
            ("line", ChartKind::Line),
            ("area", ChartKind::Area),
            ("pie", ChartKind::Pie),
            ("donut", ChartKind::Donut),
        ] {
            let c = read(&format!(
                r#"{{"type":"chart","kind":"{kind}","labels":["a"],"series":[{{"name":"s","values":[1,2.5,"3"]}}],"unit":"ms"}}"#
            ));
            let Body::Chart(chart) = c.body else { panic!("chart") };
            assert_eq!(chart.kind, want);
            assert_eq!(chart.labels, vec!["a", "2", "3"]);
            assert_eq!(chart.series[0].values, vec![1.0, 2.5, 3.0]);
            assert_eq!(chart.unit.as_deref(), Some("ms"));
        }
        let c = read(r#"{"type":"chart","series":[{"values":[1]}]}"#);
        let Body::Chart(chart) = c.body else { panic!("chart") };
        assert_eq!(chart.kind, ChartKind::Bar, "bar when no kind is named");
        assert_eq!(chart.series[0].name, "Serie 1");
    }

    #[test]
    fn chart_points_and_series_are_clipped() {
        let values: Vec<String> = (0..500).map(|v| v.to_string()).collect();
        let one = format!(r#"{{"values":[{}]}}"#, values.join(","));
        let series = vec![one; 10].join(",");
        let c = read(&format!(r#"{{"type":"chart","kind":"line","series":[{series}]}}"#));
        let Body::Chart(chart) = c.body else { panic!("chart") };
        assert_eq!(chart.series.len(), MAX_SERIES);
        assert!(chart.series.iter().all(|s| s.values.len() == MAX_POINTS));
        assert_eq!(chart.labels.len(), MAX_POINTS);
        assert!(c.clipped > 0);
    }

    #[test]
    fn flow_maps_edges_to_nodes_and_drops_unknown_ends() {
        let c = read(
            r#"{"type":"flow","direction":"down","nodes":[
                {"id":"a","label":"Pedido"},{"id":"b","label":"Pago","tone":"ok"},{"id":"a","label":"dup"},{"id":"c"}],
                "edges":[{"from":"a","to":"b","label":"paga"},{"from":"b","to":"zz"},{"from":"b","to":"c"}]}"#,
        );
        let Body::Flow(flow) = c.body else { panic!("flow") };
        assert!(flow.down);
        assert_eq!(flow.nodes.len(), 3, "a repeated id is kept once");
        assert_eq!(flow.nodes[2].label, "c", "a node without a label shows its id");
        assert_eq!(flow.nodes[1].tone, Tone::Ok);
        assert_eq!(flow.edges.len(), 2, "an arrow to a missing node is dropped");
        assert_eq!(flow.edges[0].label.as_deref(), Some("paga"));
    }

    #[test]
    fn flow_nodes_are_clipped() {
        let nodes: Vec<String> = (0..100).map(|i| format!(r#"{{"id":"n{i}"}}"#)).collect();
        let c = read(&format!(r#"{{"type":"flow","nodes":[{}]}}"#, nodes.join(",")));
        let Body::Flow(flow) = c.body else { panic!("flow") };
        assert_eq!(flow.nodes.len(), MAX_NODES);
        assert_eq!(c.clipped, 100 - MAX_NODES);
    }

    #[test]
    fn steps_timeline_callout_kv_and_progress_read() {
        let Body::Steps(steps) = read(
            r#"{"type":"steps","steps":[{"label":"A","status":"done"},{"label":"B","status":"doing","detail":"x"},{"label":"C"},{"label":"D","status":"failed"}]}"#,
        )
        .body
        else {
            panic!("steps")
        };
        let marks: Vec<Status> = steps.iter().map(|s| s.status).collect();
        assert_eq!(marks, vec![Status::Done, Status::Doing, Status::Todo, Status::Failed]);

        let Body::Timeline(events) = read(
            r#"{"type":"timeline","events":[{"at":"10:00","label":"Deploy","tone":"danger"}]}"#,
        )
        .body
        else {
            panic!("timeline")
        };
        assert_eq!((events[0].at.as_str(), events[0].tone), ("10:00", Tone::Danger));

        let callout = read(r#"{"type":"callout","tone":"warning","text":"Cuidado"}"#).body;
        assert_eq!(callout, Body::Callout { tone: Tone::Warn, text: "Cuidado".into() });

        let Body::Kv(rows) = read(r#"{"type":"kv","rows":[["Rama","main"],["PR",42],[]]}"#).body
        else {
            panic!("kv")
        };
        assert_eq!(rows, vec![("Rama".into(), "main".into()), ("PR".into(), "42".into())]);

        let Body::Progress(bars) = read(
            r#"{"type":"progress","items":[{"label":"Tests","value":30,"max":40},{"label":"Docs","value":150}]}"#,
        )
        .body
        else {
            panic!("progress")
        };
        assert_eq!(bars[0].fraction(), 0.75);
        assert_eq!(bars[1].fraction(), 1.0, "max defaults to 100 and the bar stops full");
    }

    #[test]
    fn json_becomes_rows_whose_branches_know_where_they_end() {
        let Body::Json(rows) =
            read(r#"{"type":"json","data":{"a":1,"b":[true,null],"c":"x"}}"#).body
        else {
            panic!("json")
        };
        let shape: Vec<(usize, Option<&str>, &str)> =
            rows.iter().map(|r| (r.depth, r.key.as_deref(), r.text.as_str())).collect();
        assert_eq!(
            shape,
            vec![
                (0, None, "{3}"),
                (1, Some("a"), "1"),
                (1, Some("b"), "[2]"),
                (2, Some("0"), "true"),
                (2, Some("1"), "null"),
                (1, Some("c"), "\"x\""),
            ]
        );
        assert_eq!(rows[0].end, 6);
        assert_eq!(rows[2].end, 5, "b's children end before c");
    }

    #[test]
    fn deep_or_big_json_is_clipped() {
        let mut deep = "1".to_string();
        for _ in 0..20 {
            deep = format!("[{deep}]");
        }
        let c = read(&format!(r#"{{"type":"json","data":{deep}}}"#));
        let Body::Json(rows) = c.body else { panic!("json") };
        assert!(rows.iter().all(|r| r.depth <= MAX_JSON_DEPTH));
        assert_eq!(rows.last().map(|r| r.kind), Some(JsonKind::More));
        let big: Vec<String> = (0..2000).map(|i| i.to_string()).collect();
        let c = read(&format!(r#"{{"type":"json","data":[{}]}}"#, big.join(",")));
        let Body::Json(rows) = c.body else { panic!("json") };
        assert_eq!(rows.len(), MAX_JSON_ROWS);
        assert!(c.clipped > 0);
    }

    #[test]
    fn a_diff_reads_before_and_after_or_a_patch() {
        let c = read(r#"{"type":"diff","path":"a.rs","before":"a\nb\nc","after":"a\nB\nc\nd"}"#);
        let Body::Diff { path, lines } = c.body else { panic!("diff") };
        assert_eq!(path.as_deref(), Some("a.rs"));
        let marks: Vec<(DiffMark, &str)> =
            lines.iter().map(|l| (l.mark, l.text.as_str())).collect();
        assert_eq!(
            marks,
            vec![
                (DiffMark::Same, "a"),
                (DiffMark::Removed, "b"),
                (DiffMark::Added, "B"),
                (DiffMark::Same, "c"),
                (DiffMark::Added, "d"),
            ]
        );
        let c =
            read(r#"{"type":"diff","patch":"--- a/x\n+++ b/x\n@@ -1 +1 @@\n-old\n+new\n same"}"#);
        let Body::Diff { lines, .. } = c.body else { panic!("diff") };
        let marks: Vec<DiffMark> = lines.iter().map(|l| l.mark).collect();
        use DiffMark::*;
        assert_eq!(marks, vec![Hunk, Hunk, Hunk, Removed, Added, Same]);
        assert!(parse("hangar", r#"{"type":"diff","before":"a"}"#).is_none(), "half a diff");
    }

    #[test]
    fn an_image_takes_a_path_or_a_web_url() {
        let c = read(r#"{"type":"image","path":"shots/a.png","caption":"Antes"}"#);
        assert_eq!(
            c.body,
            Body::Image {
                source: Source::Path("shots/a.png".into()),
                caption: Some("Antes".into())
            }
        );
        let c = read(r#"{"type":"image","url":"https://x.dev/a.png"}"#);
        assert_eq!(
            c.body,
            Body::Image { source: Source::Url("https://x.dev/a.png".into()), caption: None }
        );
        assert!(parse("hangar", r#"{"type":"image","url":"file:///etc/passwd"}"#).is_none());
    }

    #[test]
    fn a_tree_nests_paths_in_first_seen_order_and_lights_the_highlighted() {
        let c = read(
            r#"{"type":"tree","paths":["src/app.rs","src/chat/mod.rs","README.md","src/chat/code.rs","docs/"],
                "highlight":["src/chat/code.rs"]}"#,
        );
        let Body::Tree(rows) = c.body else { panic!("tree") };
        let shape: Vec<(usize, &str, bool, bool)> =
            rows.iter().map(|r| (r.depth, r.name.as_str(), r.dir, r.highlight)).collect();
        assert_eq!(
            shape,
            vec![
                (0, "src", true, false),
                (1, "app.rs", false, false),
                (1, "chat", true, false),
                (2, "mod.rs", false, false),
                (2, "code.rs", false, true),
                (0, "README.md", false, false),
                (0, "docs", true, false),
            ]
        );
    }

    #[test]
    fn long_strings_are_clipped() {
        let long = "x".repeat(MAX_TEXT + 50);
        let c = read(&format!(r#"{{"type":"callout","text":"{long}"}}"#));
        let Body::Callout { text, .. } = c.body else { panic!("callout") };
        assert_eq!(text.chars().count(), MAX_TEXT + 1);
        assert!(text.ends_with('…'));
    }

    #[test]
    fn an_axis_has_round_ticks_covering_every_value() {
        let a = axis([3.0, 47.0], true, 5);
        assert_eq!((a.lo, a.hi), (0.0, 50.0));
        assert_eq!(a.ticks, vec![0.0, 10.0, 20.0, 30.0, 40.0, 50.0]);
        let a = axis([-12.0, 7.0], false, 4);
        assert!(a.lo <= -12.0 && a.hi >= 7.0);
        assert!(a.ticks.contains(&0.0));
        let a = axis([5.0, 5.0], false, 4);
        assert!(a.lo < 5.0 && a.hi > 5.0, "a flat series still gets a range");
        let a = axis([0.1, 0.3], true, 3);
        assert_eq!(a.ticks, vec![0.0, 0.1, 0.2, 0.3]);
        assert_eq!(axis(std::iter::empty(), true, 4).lo, 0.0);
        assert_eq!(axis([0.0, 50.0], true, 5).place(25.0), 0.5);
    }

    #[test]
    fn pie_shares_ignore_negatives() {
        assert_eq!(shares(&[1.0, 3.0, -2.0]), vec![0.25, 0.75, 0.0]);
        assert!(shares(&[0.0, -1.0]).is_empty());
    }

    #[test]
    fn short_numbers_read_like_a_dashboard() {
        assert_eq!(short_number(1200.0), "1200");
        assert_eq!(short_number(12_500.0), "12.5k");
        assert_eq!(short_number(3_400_000.0), "3.4M");
        assert_eq!(short_number(0.25), "0.25");
        assert_eq!(short_number(-0.0001), "0");
    }

    #[test]
    fn layers_follow_the_longest_path_from_the_sources() {
        // a → b → d, a → c → d, a → d: d sits below the longer path, not beside b.
        let l = layers(4, &[(0, 1), (1, 3), (0, 2), (2, 3), (0, 3)]);
        assert_eq!(l, vec![vec![0], vec![1, 2], vec![3]]);
        // Two sources, and nodes with no arrows at all, still drawn.
        let l = layers(4, &[(1, 2)]);
        assert_eq!(l, vec![vec![0, 1, 3], vec![2]]);
    }

    #[test]
    fn layers_tolerate_cycles_and_self_loops() {
        let l = layers(3, &[(0, 1), (1, 2), (2, 0), (1, 1)]);
        assert_eq!(l, vec![vec![0], vec![1], vec![2]]);
        let mut every: Vec<usize> = l.concat();
        every.sort_unstable();
        assert_eq!(every, vec![0, 1, 2], "every node drawn once");
    }

    #[test]
    fn layers_order_children_under_their_parents() {
        // a and b on top; b's child is listed first but should sit right, under b.
        let l = layers(4, &[(1, 2), (0, 3)]);
        assert_eq!(l, vec![vec![0, 1], vec![3, 2]]);
    }
}
