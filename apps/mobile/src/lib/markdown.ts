// The markdown his agents write, parsed into blocks a React Native view can draw: headings,
// bold, both bullet shapes, numbered lists, quotes, links, tables, rules and fenced code, plus
// the closing `📍 Estado` / `⏭️ Te necesito para` lines lifted into a card.

export type Inline =
  | { kind: 'text'; text: string }
  | { kind: 'strong'; text: string }
  | { kind: 'em'; text: string }
  | { kind: 'strike'; text: string }
  | { kind: 'code'; text: string }
  | { kind: 'link'; text: string; url: string };

export type Block =
  | { kind: 'heading'; level: number; inline: Inline[] }
  | { kind: 'paragraph'; lines: Inline[][] }
  | { kind: 'quote'; lines: Inline[][] }
  | { kind: 'list'; ordered: boolean; items: Inline[][] }
  | { kind: 'code'; language: string; text: string }
  | { kind: 'table'; head: Inline[][]; rows: Inline[][][] }
  | { kind: 'footer'; lines: Inline[][] }
  | { kind: 'rule' };

/** A link opens only a web page or an email, never a script. */
export function safeUrl(url: string): string | null {
  const text = String(url ?? '').trim();
  return /^(https?:|mailto:)/i.test(text) ? text : null;
}

const INLINE =
  /`([^`]+)`|\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)|(https?:\/\/[^\s<)]+)|\*\*([^*]+)\*\*|~~([^~]+)~~|(^|[\s(])\*([^*\n]+)\*(?=[\s.,;:)]|$)/g;

export function parseInline(text: string): Inline[] {
  const out: Inline[] = [];
  let last = 0;
  const push = (item: Inline) => {
    const prev = out[out.length - 1];
    if (item.kind === 'text' && prev && prev.kind === 'text') prev.text += item.text;
    else if (item.kind !== 'text' || item.text) out.push(item);
  };
  for (const m of text.matchAll(INLINE)) {
    const at = m.index ?? 0;
    push({ kind: 'text', text: text.slice(last, at) });
    if (m[1] !== undefined) push({ kind: 'code', text: m[1] });
    else if (m[2] !== undefined) push({ kind: 'link', text: m[2], url: m[3] });
    else if (m[4] !== undefined) push({ kind: 'link', text: m[4], url: m[4] });
    else if (m[5] !== undefined) push({ kind: 'strong', text: m[5] });
    else if (m[6] !== undefined) push({ kind: 'strike', text: m[6] });
    else if (m[8] !== undefined) {
      push({ kind: 'text', text: m[7] ?? '' });
      push({ kind: 'em', text: m[8] });
    }
    last = at + m[0].length;
  }
  push({ kind: 'text', text: text.slice(last) });
  return out;
}

const FENCE_OPEN = /^\s*(```|~~~)\s*([a-zA-Z0-9+#._-]*)\s*$/;
const FENCE_CLOSE = /^\s*(```|~~~)\s*$/;
const BULLET = /^\s*([-*+]|•)\s+(.*)$/;
const NUMBERED = /^\s*\d+[.)]\s+(.*)$/;
const FOOTER = /^\s*(📍|⏭️)/u;
const STARTS_BLOCK = /^\s*(#{1,3}\s|>|```|~~~|[-*+]\s|•\s|\d+[.)]\s|\||📍|⏭️)/u;

function listItems(lines: string[], start: number, item: RegExp): [string[], number] {
  const items: string[] = [];
  let i = start;
  while (i < lines.length) {
    const found = lines[i].match(item);
    if (found) {
      items.push(found[found.length - 1]);
      i++;
      continue;
    }
    // A wrapped line belongs to the item above it; a blank line does not end the list.
    if (/^\s+\S/.test(lines[i]) && items.length) {
      items[items.length - 1] += ' ' + lines[i].trim();
      i++;
      continue;
    }
    if (!lines[i].trim() && item.test(lines[i + 1] || '')) {
      i++;
      continue;
    }
    break;
  }
  return [items, i];
}

function cells(row: string): string[] {
  return row
    .replace(/^\||\|$/g, '')
    .split('|')
    .map((c) => c.trim());
}

export function parseMarkdown(text: string): Block[] {
  const lines = String(text).replace(/\r/g, '').split('\n');
  const out: Block[] = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    const fence = line.match(FENCE_OPEN);
    if (fence) {
      const body: string[] = [];
      i++;
      while (i < lines.length && !FENCE_CLOSE.test(lines[i])) body.push(lines[i++]);
      i++;
      out.push({ kind: 'code', language: fence[2], text: body.join('\n') });
      continue;
    }
    if (!line.trim()) {
      i++;
      continue;
    }
    const heading = line.match(/^(#{1,3})\s+(.*)$/);
    if (heading) {
      out.push({ kind: 'heading', level: heading[1].length, inline: parseInline(heading[2]) });
      i++;
      continue;
    }
    if (/^\s*([-*_])\1{2,}\s*$/.test(line)) {
      out.push({ kind: 'rule' });
      i++;
      continue;
    }
    if (FOOTER.test(line)) {
      const foot: Inline[][] = [];
      while (i < lines.length && FOOTER.test(lines[i])) foot.push(parseInline(lines[i++].trim()));
      out.push({ kind: 'footer', lines: foot });
      continue;
    }
    if (/^\s*\|.*\|\s*$/.test(line) && /^\s*\|[\s:|-]+\|\s*$/.test(lines[i + 1] || '')) {
      const rows: string[] = [];
      while (i < lines.length && /^\s*\|.*\|\s*$/.test(lines[i])) rows.push(lines[i++].trim());
      out.push({
        kind: 'table',
        head: cells(rows[0]).map(parseInline),
        rows: rows.slice(2).map((row) => cells(row).map(parseInline)),
      });
      continue;
    }
    if (/^\s*>/.test(line)) {
      const quote: Inline[][] = [];
      while (i < lines.length && /^\s*>/.test(lines[i])) {
        quote.push(parseInline(lines[i++].replace(/^\s*>\s?/, '')));
      }
      out.push({ kind: 'quote', lines: quote });
      continue;
    }
    if (BULLET.test(line)) {
      const [items, next] = listItems(lines, i, BULLET);
      out.push({ kind: 'list', ordered: false, items: items.map(parseInline) });
      i = next;
      continue;
    }
    if (NUMBERED.test(line)) {
      const [items, next] = listItems(lines, i, NUMBERED);
      out.push({ kind: 'list', ordered: true, items: items.map(parseInline) });
      i = next;
      continue;
    }
    const paragraph: Inline[][] = [];
    while (i < lines.length && lines[i].trim() && !STARTS_BLOCK.test(lines[i])) {
      paragraph.push(parseInline(lines[i++]));
    }
    if (paragraph.length) out.push({ kind: 'paragraph', lines: paragraph });
    else i++;
  }
  return out;
}
