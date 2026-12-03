import type { SavedView, Session } from './types';

/** The built-in chips, in the order the desktop sidebar offers them. */
export const BUILT_IN = [
  'attention',
  'all',
  'needs-you',
  'unread',
  'working',
  'done',
  'paused',
  'awake',
] as const;

export type BuiltIn = (typeof BUILT_IN)[number];

export interface Chip {
  id: string;
  /** Set for a built-in chip; its label comes from the strings module. */
  builtIn?: BuiltIn;
  /** Set for a saved view, whose name is its label. */
  name?: string;
  keep: (session: Session) => boolean;
}

const KEEP: Record<BuiltIn, (s: Session) => boolean> = {
  // The work in hand, which the window decides, plus anything stopped on the account question.
  attention: (s) => s.inHand || s.account,
  all: () => true,
  'needs-you': (s) => s.state === 'needs-you',
  unread: (s) => s.unread,
  working: (s) => s.state === 'working',
  done: (s) => s.state === 'done',
  paused: (s) => s.state === 'paused',
  awake: (s) => !s.asleep,
};

/** A saved view keeps what the sidebar would: states, unread, project and the two hides. */
export function savedKeep(view: SavedView): (s: Session) => boolean {
  return (s) =>
    (view.states.length === 0 || view.states.includes(s.state) || (view.unread && s.unread)) &&
    (!view.project || s.project === view.project) &&
    !(view.hideMain && s.main) &&
    !(view.hideDetached && !s.branch);
}

export function chips(saved: SavedView[]): Chip[] {
  return [
    ...BUILT_IN.map((id) => ({ id, builtIn: id, keep: KEEP[id] })),
    ...saved.map((view) => ({ id: 'saved:' + view.name, name: view.name, keep: savedKeep(view) })),
  ];
}

/** A chip that no longer exists (a view deleted on the desktop) falls back to `all`. */
export function resolveChip(id: string, saved: SavedView[]): string {
  return chips(saved).some((chip) => chip.id === id) ? id : 'all';
}

/** Every word typed has to appear in the title, project or branch. */
export function matches(session: Session, needle: string): boolean {
  const words = needle.toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return true;
  const hay = [session.title, session.project, session.branch].join(' ').toLowerCase();
  return words.every((word) => hay.includes(word));
}

export const RANK: Record<string, number> = { 'needs-you': 0, working: 1, done: 2, paused: 3 };

/** Five-minute steps, so a card does not change place every time an agent writes a line. */
const STEP_MS = 5 * 60 * 1000;

/** The sessions a chip shows, in the order the desktop shows them. */
export function visible(
  sessions: Session[],
  chipId: string,
  saved: SavedView[],
  needle: string,
): Session[] {
  const all = chips(saved);
  const chip = all.find((c) => c.id === chipId) ?? all[1];
  const kept = sessions.filter((s) => chip.keep(s) && matches(s, needle));
  if (chip.id === 'attention') {
    const key = (s: Session): [number, number, string] => [
      RANK[s.state] ?? 9,
      Math.floor((s.quietMs ?? Number.POSITIVE_INFINITY) / STEP_MS),
      s.id,
    ];
    return kept.sort((a, b) => {
      const [x, y] = [key(a), key(b)];
      for (let i = 0; i < x.length; i++) {
        if (x[i] < y[i]) return -1;
        if (x[i] > y[i]) return 1;
      }
      return 0;
    });
  }
  return kept.sort((a, b) => (RANK[a.state] ?? 9) - (RANK[b.state] ?? 9) || a.idleMs - b.idleMs);
}

export function count(sessions: Session[], chip: Chip, needle: string): number {
  return sessions.filter((s) => chip.keep(s) && matches(s, needle)).length;
}

/** The session a new worktree or chat produced: the one doing anything most recently. */
export function newest(sessions: Session[]): Session | undefined {
  return [...sessions].sort((a, b) => a.idleMs - b.idleMs)[0];
}
