// Keeping the objects that did not change when Hangar answers again, so only the cards that
// say something new are drawn.
import { age } from './format';
import type { Session, SessionsReply } from './types';

/** What a session looks like. Its ages count only as the text a card shows. */
function look(session: Session): string {
  return JSON.stringify({
    ...session,
    screen: '',
    idleMs: age(session.idleMs),
    quietMs: session.quietMs === null ? null : age(session.quietMs),
  });
}

/** `next`, with every session that looks the same as before taken from `before`. */
export function keepSessions(before: Session[], next: Session[]): Session[] {
  const known = new Map(before.map((session) => [session.id, session]));
  const kept = next.map((session) => {
    const old = known.get(session.id);
    return old && look(old) === look(session) ? old : session;
  });
  return kept.length === before.length && kept.every((session, i) => session === before[i]) ? before : kept;
}

/** `before` when `next` says the same. */
export function keepSame<T>(before: T, next: T): T {
  return JSON.stringify(before) === JSON.stringify(next) ? before : next;
}

export type StoredList = Pick<SessionsReply, 'sessions' | 'views' | 'desktop' | 'notices' | 'computer'>;

/** The list as it is stored on the phone, without the text of each terminal. */
export function storeList(list: StoredList): string {
  return JSON.stringify({ ...list, sessions: list.sessions.map((session) => ({ ...session, screen: '' })) });
}

export function readList(saved: string | null): StoredList | null {
  try {
    const found = JSON.parse(saved ?? '') as Partial<StoredList> | null;
    if (!found || !Array.isArray(found.sessions) || !found.sessions.every((s) => s && typeof s.id === 'string')) return null;
    return {
      sessions: found.sessions,
      views: Array.isArray(found.views) ? found.views : [],
      desktop: Array.isArray(found.desktop) ? found.desktop : undefined,
      notices: Number(found.notices) || 0,
      computer: typeof found.computer === 'string' ? found.computer : found.computer === null ? null : undefined,
    };
  } catch {
    return null;
  }
}
