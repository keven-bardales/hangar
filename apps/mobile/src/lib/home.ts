// The four state lights at the top of the list: how many sessions are in each, and which show.
import type { Shown } from './filters';
import type { AgentsAtWork, Session } from './types';

export const LIGHTS = ['need', 'working', 'unread', 'done'] as const;
export type Light = (typeof LIGHTS)[number];

/** Every session is under exactly one light, the one that matters most for him. */
export function lightOf(session: Session): Light {
  if (session.state === 'needs-you' || session.account) return 'need';
  if (session.state === 'working') return 'working';
  return session.unread ? 'unread' : 'done';
}

export function lightCounts(shown: Shown[]): Record<Light, number> {
  const counts: Record<Light, number> = { need: 0, working: 0, unread: 0, done: 0 };
  for (const group of shown) for (const session of group.sessions) counts[lightOf(session)]++;
  return counts;
}

export function underLight(shown: Shown[], light: Light | null): Shown[] {
  if (!light) return shown;
  return shown
    .map((group) => ({ ...group, sessions: group.sessions.filter((s) => lightOf(s) === light) }))
    .filter((group) => group.sessions.length);
}

/** The subagents at work in every session together, or null when none is. */
export function allAtWork(sessions: Session[]): AgentsAtWork | null {
  const each = sessions.flatMap((session) => (session.agents ? [session.agents] : []));
  if (!each.length) return null;
  return {
    running: each.reduce((sum, one) => sum + one.running, 0),
    quiet: each.reduce((sum, one) => sum + one.quiet, 0),
    sinceMs: Math.min(...each.map((one) => one.sinceMs)),
  };
}
