// A git patch as lines he can read and comment on, and the message those comments become.

import type { FileChange } from './types';

export interface DiffLine {
  kind: 'add' | 'del' | 'same' | 'hunk';
  /** The line's number in the new file, or in the old one when it was removed. 0 for a hunk. */
  no: number;
  text: string;
}

export function diffLines(patch: string): DiffLine[] {
  const lines: DiffLine[] = [];
  let before = 0;
  let after = 0;
  let inside = false;
  for (const raw of patch.replace(/\n$/, '').split('\n')) {
    const hunk = raw.match(/^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@ ?(.*)$/);
    if (hunk) {
      before = Number(hunk[1]);
      after = Number(hunk[2]);
      inside = true;
      lines.push({ kind: 'hunk', no: 0, text: hunk[3] });
    } else if (!inside) {
      // A new file comes without hunks: its lines start after the two names.
      if (raw.startsWith('+++')) {
        inside = true;
        after = 1;
      }
    } else if (raw.startsWith('+')) {
      lines.push({ kind: 'add', no: after++, text: raw.slice(1) });
    } else if (raw.startsWith('-')) {
      lines.push({ kind: 'del', no: before++, text: raw.slice(1) });
    } else if (raw.startsWith(' ') || raw === '') {
      lines.push({ kind: 'same', no: after++, text: raw.slice(1) });
      before++;
    }
  }
  // The space between the first hunk and the top of the file says nothing.
  return lines[0]?.kind === 'hunk' && !lines[0].text ? lines.slice(1) : lines;
}

/** What all the files add up to. */
export function totals(files: FileChange[]): { files: number; added: number; removed: number } {
  const sum = (of: (file: FileChange) => number | undefined) => files.reduce((n, file) => n + (of(file) ?? 0), 0);
  return { files: files.length, added: sum((f) => f.added), removed: sum((f) => f.removed) };
}

export interface LineComment {
  path: string;
  no: number;
  /** The commented line itself, since the number moves with the next edit. */
  code: string;
  text: string;
}

export function commentsMessage(intro: string, comments: LineComment[]): string {
  const lines = comments.map((c) => {
    const code = c.code.trim().replace(/`/g, "'").slice(0, 120);
    return '- `' + c.path + ':' + c.no + '`' + (code ? ' (`' + code + '`)' : '') + ': ' + c.text.trim();
  });
  return intro + '\n\n' + lines.join('\n');
}
