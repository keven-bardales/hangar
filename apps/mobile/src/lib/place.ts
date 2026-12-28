// Where a conversation opens: where he was reading, or the first line of the last message.
import type { TurnGroup } from './chat';

/** The message at the top of the screen when he left, and how far into it he was. */
export interface Place {
  key: string;
  offset: number;
  /** He was at the end, so there was nothing left to read. */
  end: boolean;
}

export function readPlace(saved: string | null): Place | null {
  try {
    const found = JSON.parse(saved ?? '') as Partial<Place>;
    if (typeof found.key !== 'string' || typeof found.offset !== 'number') return null;
    return { key: found.key, offset: found.offset, end: !!found.end };
  } catch {
    return null;
  }
}

/** The last message with words in it, leaving out answers to background work and runs of tools. */
export function lastSaid(groups: TurnGroup[]): TurnGroup | undefined {
  return [...groups].reverse().find((group) => !group.quiet && !group.aside) ?? groups[groups.length - 1];
}

export function openingPlace(groups: TurnGroup[], saved: Place | null): { key: string; offset: number } | null {
  if (saved && !saved.end && groups.some((group) => group.key === saved.key)) {
    return { key: saved.key, offset: saved.offset };
  }
  const last = lastSaid(groups);
  return last ? { key: last.key, offset: 0 } : null;
}

/** Messages drawn above and below where a conversation opens, before the rest. */
const AROUND = 2;
const FIRST_DRAWN = 8;

/** The first message worth drawing at once: the older ones come right after, unseen. */
export function drawnFrom(groups: TurnGroup[], open: { key: string } | null): number {
  const at = open ? groups.findIndex((group) => group.key === open.key) : -1;
  const last = Math.max(0, groups.length - FIRST_DRAWN);
  return at < 0 ? last : Math.max(0, Math.min(last, at - AROUND));
}

/** What is at the top of the screen, given where each message starts. */
export function placeAt(groups: TurnGroup[], tops: Map<string, number>, y: number, end: boolean): Place | null {
  let found: Place | null = null;
  for (const group of groups) {
    const top = tops.get(group.key);
    if (top === undefined) continue;
    if (found && top > y) break;
    found = { key: group.key, offset: Math.max(0, Math.round(y - top)), end };
  }
  return found;
}
