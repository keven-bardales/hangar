import type { SavedView, Session, ViewGroup } from './types';

/** The desktop's own list, as its sidebar shows it now. */
export const DESKTOP = 'desktop';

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
  /** Set when the desktop sent the list itself: its filters, order, groups and pins. */
  groups?: ViewGroup[];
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

export function chips(saved: SavedView[], desktop?: ViewGroup[]): Chip[] {
  const listed = (groups: ViewGroup[]) => {
    const ids = new Set(groups.flatMap((group) => group.ids));
    return (s: Session) => ids.has(s.id);
  };
  return [
    ...(desktop ? [{ id: DESKTOP, keep: listed(desktop), groups: desktop }] : []),
    ...BUILT_IN.map((id) => ({ id, builtIn: id, keep: KEEP[id] })),
    ...saved.map((view) => ({
      id: 'saved:' + view.name,
      name: view.name,
      keep: view.groups ? listed(view.groups) : savedKeep(view),
      groups: view.groups,
    })),
  ];
}

/** With nothing chosen, the desktop's list. A chip that is gone (a deleted view) is `all`. */
export function resolveChip(id: string | null, saved: SavedView[], desktop?: ViewGroup[]): string {
  if (!id) return desktop ? DESKTOP : 'attention';
  if (chips(saved, desktop).some((chip) => chip.id === id)) return id;
  return id === DESKTOP ? 'attention' : 'all';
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

export interface Shown {
  title: string | null;
  sessions: Session[];
}

/** What a chip shows, under its headings and in the order the desktop shows it. */
export function arranged(sessions: Session[], chip: Chip, needle: string): Shown[] {
  if (!chip.groups) return [{ title: null, sessions: visible(sessions, chip, needle) }];
  const byId = new Map(sessions.map((s) => [s.id, s]));
  return chip.groups
    .map((group) => ({
      title: group.title,
      sessions: group.ids
        .map((id) => byId.get(id))
        .filter((s): s is Session => !!s && matches(s, needle)),
    }))
    .filter((group) => group.sessions.length);
}

/** A built-in chip's sessions. Ties keep the order Hangar sent, which is the order of opening. */
export function visible(sessions: Session[], chip: Chip, needle: string): Session[] {
  const kept = sessions.filter((s) => chip.keep(s) && matches(s, needle));
  const rank = (s: Session) => RANK[s.state] ?? 9;
  if (chip.id !== 'attention') return kept.sort((a, b) => rank(a) - rank(b) || a.idleMs - b.idleMs);
  const step = (s: Session) => (s.quietMs === null ? Number.MAX_SAFE_INTEGER : Math.floor(s.quietMs / STEP_MS));
  return kept.sort((a, b) => rank(a) - rank(b) || step(a) - step(b));
}

export function count(sessions: Session[], chip: Chip, needle: string): number {
  return sessions.filter((s) => chip.keep(s) && matches(s, needle)).length;
}

/** The session a new worktree or chat produced: the one doing anything most recently. */
export function newest(sessions: Session[]): Session | undefined {
  return [...sessions].sort((a, b) => a.idleMs - b.idleMs)[0];
}
