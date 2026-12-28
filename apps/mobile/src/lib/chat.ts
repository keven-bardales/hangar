import type { Session, SessionState, Step, Turn } from './types';

/** A run of turns that only ran tools is one group: on a phone they bury what was said. */
export interface TurnGroup {
  key: string;
  quiet: boolean;
  turns: Turn[];
  signature: string;
  /** What the agent said about background work that ended, folded: he did not ask for it. */
  aside?: boolean;
  /** The work that ended just before this group. */
  notice?: { title: string; failed: boolean };
}

/**
 * A tool's answer arrives on a later poll than its call, so the lengths of the steps are part
 * of what says a turn changed: without them the answer would never be drawn.
 */
export function turnSignature(turn: Turn): string {
  return (
    turn.at +
    ':' +
    turn.text.length +
    ':' +
    (turn.steps || []).map((s) => (s.kind === 'tool' ? s.result : s.text).length).join(',')
  );
}

/** A longer last word about background work is the report he waits for, so it shows whole. */
const ASIDE_MAX = 200;

export function groupTurns(turns: Turn[]): TurnGroup[] {
  const groups: TurnGroup[] = [];
  let aside = false;
  for (const turn of turns) {
    const quiet = !turn.text.trim();
    const last = groups[groups.length - 1];
    if (turn.who === 'user') aside = false;
    else if (turn.notice) aside = true;
    if (quiet && last && last.quiet && !turn.notice) {
      last.turns.push(turn);
      last.signature += '|' + turnSignature(turn);
      continue;
    }
    groups.push({
      key: turn.who + turn.at,
      quiet,
      turns: [turn],
      signature: turnSignature(turn),
      ...(aside ? { aside } : {}),
      ...(turn.notice ? { notice: turn.notice } : {}),
    });
  }
  const last = [...groups].reverse().find((group) => !group.quiet);
  if (last?.aside && last.turns[0].text.length > ASIDE_MAX) {
    delete last.aside;
    last.signature += ':whole';
  }
  return groups;
}

/** The one line a folded message shows. */
export function firstLine(text: string): string {
  const line = text.split('\n').find((one) => /[\p{L}\p{N}]/u.test(one)) ?? text;
  return line
    .replace(/^\s*(?:[#>]+|[-*•]|\d+[.)])\s+/, '')
    .replace(/\[([^\]]+)\]\([^)]*\)/g, '$1')
    .replace(/\*\*|~~|`/g, '')
    .trim();
}

export function stepCounts(steps: Step[]): { tools: number; thoughts: number } {
  const tools = steps.filter((s) => s.kind === 'tool').length;
  return { tools, thoughts: steps.length - tools };
}

/** A message sent from this phone that the transcript does not hold yet. */
export interface Pending {
  id: number;
  text: string;
  imageName?: string;
  at: number;
  status: 'sending' | 'sent' | 'failed';
}

const squash = (text: string) => text.replace(/\s+/g, ' ').trim().slice(0, 60);

/**
 * Drops the bubbles the transcript now holds, matched by their first words, and any older than
 * two minutes. Failed ones stay until tapped.
 */
export function settlePending(pending: Pending[], turns: Turn[], now: number): Pending[] {
  return pending.filter((entry) => {
    if (entry.status === 'failed') return true;
    const arrived = turns.some(
      (t) =>
        t.who === 'user' &&
        Date.parse(t.at) >= entry.at - 60_000 &&
        (!entry.text || squash(t.text).includes(squash(entry.text))),
    );
    return !arrived && now - entry.at <= 120_000;
  });
}

/** The account question the `claude` wrapper draws: its choices and the one Enter takes. */
export function accountChoices(screen: string): {
  choices: { digit: string; name: string }[];
  suggested: string;
} {
  const choices = [...(screen || '').matchAll(/(\d)\) ([\w-]+)/g)].map((m) => ({
    digit: m[1],
    name: m[2],
  }));
  const fallback = (screen || '').match(/\[Enter\] = ([\w-]+)/);
  return { choices, suggested: fallback ? fallback[1] : '' };
}

/**
 * Whether inline code names a file, kept in step with `md::path_in` on the desktop: a command
 * has a space, a call has parentheses, a version has no letters in its suffix, and a branch
 * name is not a path. Returns the path without its `:line`, or null.
 */
export function namedFile(said: string): { path: string; line?: number } | null {
  const [name, line] = said.split(':');
  if (!name || name.length > 200) return null;
  if (/[\s()[\]{}=<>"'`,;]/.test(name)) return null;
  if (/^https?:/.test(name) || said.includes('://')) return null;
  if (line !== undefined && line !== '' && !/^\d+$/.test(line)) return null;
  const dot = name.lastIndexOf('.');
  let ok: boolean;
  if (dot > 0) {
    const suffix = name.slice(dot + 1);
    ok =
      /^[a-z0-9]{1,8}$/i.test(suffix) && /[a-z]/i.test(suffix) && /[a-z]/i.test(name.slice(0, dot));
  } else {
    ok =
      /[a-z]/i.test(name) &&
      (name.startsWith('/') || name.startsWith('./') || name.startsWith('~/') || name.endsWith('/'));
  }
  if (!ok) return null;
  return line ? { path: name, line: Number(line) } : { path: name };
}

const PICTURE = /\.(png|jpe?g|webp|gif|heic)$/i;

/** The pictures a message names, at most eight, drawn as one row of thumbnails. */
export function pictures(text: string): string[] {
  return String(text)
    .split(/\s+/)
    .map((word) => word.replace(/^[`("'[]+|[`)"'\].,;:]+$/g, ''))
    .filter((word) => PICTURE.test(word) && !/^https?:/.test(word))
    .slice(0, 8);
}

/** Sessions that just turned to `needs-you`, which is when the phone buzzes. */
export function newlyNeeding(
  before: Map<string, SessionState>,
  sessions: Session[],
  reading: string | null,
): Session[] {
  if (!before.size) return [];
  return sessions.filter((s) => {
    const was = before.get(s.id);
    return was !== undefined && was !== 'needs-you' && s.state === 'needs-you' && s.id !== reading;
  });
}

/** What the icon badge counts: sessions asking for him or holding something unread. */
export function badgeCount(sessions: Session[]): number {
  return sessions.filter((s) => s.state === 'needs-you' || s.unread).length;
}

/** The diff line kinds the patch viewer colours. */
export function patchKind(line: string): 'hunk' | 'meta' | 'add' | 'del' | '' {
  if (line.startsWith('@@')) return 'hunk';
  if (line.startsWith('+++') || line.startsWith('---')) return 'meta';
  if (line.startsWith('+')) return 'add';
  if (line.startsWith('-')) return 'del';
  if (line.startsWith('diff ') || line.startsWith('index ')) return 'meta';
  return '';
}

/** How often to poll, from what is on screen: a conversation being written to is worth two seconds. */
export function pollDelay(screen: 'list' | 'chat' | 'code' | 'other', sessions: Session[], open: string | null): number {
  if (screen === 'chat') {
    const here = sessions.find((s) => s.id === open);
    return here && here.state === 'working' ? 1500 : 2500;
  }
  if (screen === 'code') return 10_000;
  return sessions.some((s) => s.state === 'working') ? 2000 : 4000;
}
