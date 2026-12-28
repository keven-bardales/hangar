// A terminal's rows as the server draws them, and what the screen needs to know about them.

/** A run of text of one look: plain, or `[text, color, background, marks]`. */
export type Run = string | [text: string, fg: string | null, bg: string | null, marks: number];
export type Line = Run[];

export const BOLD = 1;
export const ITALIC = 2;
export const UNDERLINE = 4;
export const STRIKE = 8;

const parts = (run: Run) => (typeof run === 'string' ? ([run, null, null, 0] as const) : run);

/** `line` with the character at `column` in the terminal's colours turned round. */
export function withCursor(line: Line, column: number, fg: string, bg: string): Line {
  const found: Line = [];
  let at = 0;
  let drawn = false;
  for (const run of line) {
    const [text, color, back, marks] = parts(run);
    const chars = [...text];
    const here = column - at;
    at += chars.length;
    if (drawn || here < 0 || here >= chars.length) {
      found.push(run);
      continue;
    }
    drawn = true;
    const piece = (some: string[]) => {
      if (some.length) found.push([some.join(''), color, back, marks]);
    };
    piece(chars.slice(0, here));
    found.push([chars[here], back ?? bg, color ?? fg, marks]);
    piece(chars.slice(here + 1));
  }
  if (!drawn) found.push(' '.repeat(Math.max(0, column - at)), [' ', bg, fg, 0]);
  return found;
}

/** The lines with a name each that follows its text, so output that scrolls redraws only what is new. */
export function named(lines: Line[]): { key: string; text: string; line: Line }[] {
  const seen = new Map<string, number>();
  return lines.map((line) => {
    const text = JSON.stringify(line);
    const times = (seen.get(text) ?? 0) + 1;
    seen.set(text, times);
    return { key: times + text, text, line };
  });
}

/** How many columns and rows of `cell` fit, within what a terminal can be. */
export function fits(
  width: number,
  height: number,
  cell: { width: number; height: number },
): { cols: number; rows: number } | null {
  if (!cell.width || !cell.height || width <= 0 || height <= 0) return null;
  const within = (n: number, most: number) => Math.min(most, Math.max(10, Math.floor(n)));
  return { cols: within(width / cell.width, 400), rows: within(height / cell.height, 200) };
}

/** Keys a phone's keyboard has not, by what they send. They go as typed text. */
export const CONTROL_KEYS = [
  { label: '^D', name: 'Ctrl+D', sends: '\x04' },
  { label: '^Z', name: 'Ctrl+Z', sends: '\x1a' },
  { label: '^L', name: 'Ctrl+L', sends: '\x0c' },
  { label: '^R', name: 'Ctrl+R', sends: '\x12' },
  { label: 'PgUp', name: 'Page Up', sends: '\x1b[5~' },
  { label: 'PgDn', name: 'Page Down', sends: '\x1b[6~' },
] as const;
