// The visual components an agent writes in a fenced `hangar` block: one JSON object with a
// `type`. Kept in step with `crates/hangar-chat/src/components.rs`, which the desktop reads them
// with. Whatever cannot be read is null, and the message shows it as code.

export type Tone = 'neutral' | 'info' | 'ok' | 'warn' | 'danger';
export type StepStatus = 'done' | 'doing' | 'todo' | 'failed';
export type ChartKind = 'bar' | 'line' | 'area' | 'pie' | 'donut';

export interface DiffRow {
  mark: 'same' | 'add' | 'del' | 'hunk';
  text: string;
}

export type BlockBody =
  | { type: 'options'; options: { name: string; summary: string; pros: string[]; cons: string[]; cost: string; recommended: boolean }[] }
  | { type: 'stats'; items: { label: string; value: string; delta: string; tone: Tone }[] }
  | { type: 'chart'; kind: ChartKind; labels: string[]; series: { name: string; values: number[] }[]; unit: string }
  | { type: 'flow'; nodes: { label: string; tone: Tone; to: { label: string; node: string }[] }[] }
  | { type: 'steps'; steps: { label: string; status: StepStatus; detail: string }[] }
  | { type: 'timeline'; events: { at: string; label: string; detail: string; tone: Tone }[] }
  | { type: 'callout'; tone: Tone; text: string }
  | { type: 'kv'; rows: [string, string][] }
  | { type: 'json'; text: string }
  | { type: 'diff'; path: string; rows: DiffRow[] }
  | { type: 'image'; path: string; url: string; caption: string }
  | { type: 'tree'; rows: { depth: number; name: string; dir: boolean; highlight: boolean }[] }
  | { type: 'progress'; items: { label: string; value: number; max: number }[] };

export interface HangarBlock {
  title: string;
  body: BlockBody;
}

const MOST = 40;
const MOST_LINES = 400;
const MOST_TEXT = 600;

type Raw = Record<string, unknown>;

const isRaw = (value: unknown): value is Raw => !!value && typeof value === 'object' && !Array.isArray(value);

function text(value: unknown): string {
  if (value === null || value === undefined) return '';
  const said = typeof value === 'string' ? value : JSON.stringify(value);
  return said.length > MOST_TEXT ? said.slice(0, MOST_TEXT) + '…' : said;
}

const list = (value: unknown, most = MOST): unknown[] => (Array.isArray(value) ? value.slice(0, most) : []);
const objects = (value: unknown, most = MOST): Raw[] => list(value, most).filter(isRaw);

function number(value: unknown): number {
  const found = typeof value === 'number' ? value : typeof value === 'string' ? Number(value.trim()) : 0;
  return Number.isFinite(found) ? found : 0;
}

const word = (value: unknown) => (typeof value === 'string' ? value.trim().toLowerCase() : '');

const TONES: Record<string, Tone> = {
  info: 'info', accent: 'info', blue: 'info',
  ok: 'ok', success: 'ok', good: 'ok', green: 'ok', done: 'ok',
  warn: 'warn', warning: 'warn', amber: 'warn', yellow: 'warn',
  danger: 'danger', error: 'danger', bad: 'danger', red: 'danger', failed: 'danger',
};
const STATUSES: Record<string, StepStatus> = {
  done: 'done', ok: 'done', complete: 'done', completed: 'done', passed: 'done',
  doing: 'doing', in_progress: 'doing', 'in-progress': 'doing', active: 'doing', running: 'doing',
  failed: 'failed', fail: 'failed', error: 'failed', blocked: 'failed',
};
const CHARTS: Record<string, ChartKind> = {
  '': 'bar', bar: 'bar', bars: 'bar', column: 'bar', line: 'line', area: 'area', pie: 'pie', donut: 'donut', doughnut: 'donut',
};

const tone = (value: unknown): Tone => TONES[word(value)] ?? 'neutral';

/** A figure's change is good or bad by its sign when the agent gave no tone. */
function deltaTone(said: Tone, delta: string): Tone {
  if (said !== 'neutral') return said;
  if (/^\s*[+↑]/.test(delta)) return 'ok';
  return /^\s*[-−↓]/.test(delta) ? 'danger' : 'neutral';
}

function patchRows(patch: string): DiffRow[] {
  return patch
    .split(/\r?\n/)
    .slice(0, MOST_LINES * 2)
    .map((line): DiffRow => {
      if (/^(\+\+\+|---)/.test(line)) return { mark: 'hunk', text: line };
      if (line.startsWith('+')) return { mark: 'add', text: line.slice(1) };
      if (line.startsWith('-')) return { mark: 'del', text: line.slice(1) };
      if (line.startsWith(' ') || !line) return { mark: 'same', text: line.slice(1) };
      return { mark: 'hunk', text: line };
    });
}

/** The lines of `after` against `before`, by their longest common run. */
export function lineDiff(before: string, after: string): DiffRow[] {
  const lines = (said: string) => said.replace(/\r?\n$/, '').split(/\r?\n/).slice(0, MOST_LINES);
  const a = lines(before);
  const b = lines(after);
  const common = Array.from({ length: a.length + 1 }, () => new Uint16Array(b.length + 1));
  for (let i = a.length - 1; i >= 0; i--) {
    for (let j = b.length - 1; j >= 0; j--) {
      common[i][j] = a[i] === b[j] ? common[i + 1][j + 1] + 1 : Math.max(common[i + 1][j], common[i][j + 1]);
    }
  }
  const out: DiffRow[] = [];
  let i = 0;
  let j = 0;
  while (i < a.length || j < b.length) {
    if (i < a.length && j < b.length && a[i] === b[j]) {
      out.push({ mark: 'same', text: a[i++] });
      j++;
    } else if (i < a.length && (j === b.length || common[i + 1][j] >= common[i][j + 1])) {
      out.push({ mark: 'del', text: a[i++] });
    } else {
      out.push({ mark: 'add', text: b[j++] });
    }
  }
  return out;
}

interface Folder {
  children: Map<string, Folder>;
  dir: boolean;
  highlight: boolean;
}

function treeRows(paths: string[], highlight: string[]) {
  const clean = (path: string) => path.replace(/\\/g, '/').replace(/^\.\//, '').replace(/\/+$/, '');
  const lit = new Set(highlight.map(clean));
  const root: Folder = { children: new Map(), dir: true, highlight: false };
  for (const path of paths) {
    let at = root;
    const parts = clean(path).split('/').filter(Boolean);
    parts.forEach((part, i) => {
      let next = at.children.get(part);
      if (!next) at.children.set(part, (next = { children: new Map(), dir: false, highlight: false }));
      if (i < parts.length - 1 || /[\\/]$/.test(path)) next.dir = true;
      if (lit.has(parts.slice(0, i + 1).join('/'))) next.highlight = true;
      at = next;
    });
  }
  const rows: { depth: number; name: string; dir: boolean; highlight: boolean }[] = [];
  const walk = (folder: Folder, depth: number) => {
    const inside = [...folder.children].sort(([a, x], [b, y]) => Number(y.dir) - Number(x.dir) || a.localeCompare(b));
    for (const [name, child] of inside) {
      rows.push({ depth, name, dir: child.dir, highlight: child.highlight });
      walk(child, depth + 1);
    }
  };
  walk(root, 0);
  return rows;
}

function read(raw: Raw): BlockBody | null {
  switch (word(raw.type)) {
    case 'options': {
      const options = objects(raw.options, 12).map((o) => ({
        name: text(o.name),
        summary: text(o.summary),
        pros: list(o.pros, 12).map(text),
        cons: list(o.cons, 12).map(text),
        cost: text(o.cost),
        recommended: o.recommended === true,
      }));
      return options.length ? { type: 'options', options } : null;
    }
    case 'stats': {
      const items = objects(raw.items).map((s) => {
        const delta = text(s.delta);
        return { label: text(s.label), value: text(s.value), delta, tone: deltaTone(tone(s.tone), delta) };
      });
      return items.length ? { type: 'stats', items } : null;
    }
    case 'chart': {
      const kind = CHARTS[word(raw.kind)];
      const series = objects(raw.series, 8).map((s, i) => ({
        name: text(s.name) || 'Serie ' + (i + 1),
        values: list(s.values, 200).map(number),
      }));
      const labels = list(raw.labels, 200).map(text);
      const longest = Math.max(0, ...series.map((s) => s.values.length));
      while (labels.length < longest) labels.push(String(labels.length + 1));
      return kind && series.length && labels.length ? { type: 'chart', kind, labels, series, unit: text(raw.unit) } : null;
    }
    case 'flow': {
      const nodes = new Map(
        objects(raw.nodes, 60).map((n) => [
          text(n.id),
          { label: text(n.label) || text(n.id), tone: tone(n.tone), to: [] as { label: string; node: string }[] },
        ]),
      );
      for (const edge of objects(raw.edges, 150)) {
        const to = nodes.get(text(edge.to));
        if (to) nodes.get(text(edge.from))?.to.push({ label: text(edge.label), node: to.label });
      }
      return nodes.size ? { type: 'flow', nodes: [...nodes.values()] } : null;
    }
    case 'steps': {
      const steps = objects(raw.steps).map((s) => ({
        label: text(s.label),
        status: STATUSES[word(s.status)] ?? ('todo' as const),
        detail: text(s.detail),
      }));
      return steps.length ? { type: 'steps', steps } : null;
    }
    case 'timeline': {
      const events = objects(raw.events).map((e) => ({ at: text(e.at), label: text(e.label), detail: text(e.detail), tone: tone(e.tone) }));
      return events.length ? { type: 'timeline', events } : null;
    }
    case 'callout':
      return text(raw.text).trim() ? { type: 'callout', tone: tone(raw.tone), text: text(raw.text) } : null;
    case 'kv': {
      const rows = list(raw.rows)
        .filter((row): row is unknown[] => Array.isArray(row) && row.length > 0)
        .map((row): [string, string] => [text(row[0]), text(row[1])]);
      return rows.length ? { type: 'kv', rows } : null;
    }
    case 'json':
      return raw.data === undefined ? null : { type: 'json', text: JSON.stringify(raw.data, null, 2) };
    case 'diff': {
      const rows =
        typeof raw.patch === 'string'
          ? patchRows(raw.patch)
          : typeof raw.before === 'string' && typeof raw.after === 'string'
            ? lineDiff(raw.before, raw.after)
            : [];
      return rows.length ? { type: 'diff', path: text(raw.path), rows } : null;
    }
    case 'image': {
      const path = typeof raw.path === 'string' ? raw.path.trim() : '';
      const url = typeof raw.url === 'string' && /^https?:\/\//.test(raw.url) ? raw.url : '';
      return path || url ? { type: 'image', path, url: path ? '' : url, caption: text(raw.caption) } : null;
    }
    case 'tree': {
      const strings = (value: unknown) => list(value, 300).filter((one): one is string => typeof one === 'string');
      const rows = treeRows(strings(raw.paths), strings(raw.highlight));
      return rows.length ? { type: 'tree', rows } : null;
    }
    case 'progress': {
      const items = objects(raw.items).map((b) => ({
        label: text(b.label),
        value: number(b.value),
        max: b.max === undefined ? 100 : number(b.max),
      }));
      return items.length ? { type: 'progress', items } : null;
    }
  }
  return null;
}

export function parseBlock(language: string, body: string): HangarBlock | null {
  if (language.toLowerCase() !== 'hangar') return null;
  try {
    const raw: unknown = JSON.parse(body);
    const found = isRaw(raw) ? read(raw) : null;
    return found && isRaw(raw) ? { title: text(raw.title).trim(), body: found } : null;
  } catch {
    return null;
  }
}

/** Round values for a chart's axis, from `low` to at least `high`. */
export function axis(values: number[], fromZero: boolean): number[] {
  const low = Math.min(...values, ...(fromZero ? [0] : []));
  const high = Math.max(...values, ...(fromZero ? [0] : []));
  const span = high - low || Math.abs(high) || 1;
  const rough = span / 4;
  const power = 10 ** Math.floor(Math.log10(rough));
  const step = [1, 2, 5, 10].map((n) => n * power).find((n) => n >= rough) ?? rough;
  const ticks: number[] = [];
  for (let i = Math.floor(low / step); ; i++) {
    ticks.push(Number((i * step).toPrecision(12)));
    if (i * step >= high && ticks.length > 1) return ticks;
  }
}

/** A figure as a label has room for it. */
export function short(value: number): string {
  const size = Math.abs(value);
  if (size >= 1e6) return Number((value / 1e6).toFixed(1)) + ' M';
  if (size >= 1e4) return Number((value / 1e3).toFixed(1)) + ' k';
  return String(Number(value.toFixed(2)));
}
