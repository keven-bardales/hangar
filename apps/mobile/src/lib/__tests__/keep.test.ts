import { keepSame, keepSessions, readList, storeList } from '../keep';
import { Recent } from '../recent';
import type { Session } from '../types';

const session = (id: string, more: Partial<Session> = {}) =>
  ({ id, title: id, state: 'working', idleMs: 1_000, quietMs: null, screen: '', line: '', ...more }) as Session;

describe('keepSessions', () => {
  it('gives the same list back when nothing he sees changed', () => {
    const before = [session('a'), session('b')];
    expect(keepSessions(before, [session('a', { screen: 'new text' }), session('b')])).toBe(before);
  });

  it('keeps the ones that did not change', () => {
    const before = [session('a'), session('b')];
    const next = keepSessions(before, [session('b'), session('a', { line: 'tests' })]);
    expect(next[0]).toBe(before[1]);
    expect(next[1].line).toBe('tests');
  });

  it('draws a card again when the age it shows changed', () => {
    const before = [session('a', { idleMs: 60_000 })];
    expect(keepSessions(before, [session('a', { idleMs: 180_000 })])).not.toBe(before);
  });
});

describe('the stored list', () => {
  it('comes back without the terminals', () => {
    const saved = storeList({ sessions: [session('a', { screen: 'secret' })], views: [], desktop: undefined, notices: 2 });
    expect(saved).not.toContain('secret');
    expect(readList(saved)).toMatchObject({ sessions: [{ id: 'a' }], notices: 2 });
  });

  it('is ignored when it cannot be read', () => {
    for (const bad of [null, '', '{', '{}', '{"sessions":[null]}', '[]']) expect(readList(bad)).toBeNull();
  });
});

it('keepSame keeps the first of two equal values', () => {
  const before = { a: 1 };
  expect(keepSame(before, { a: 1 })).toBe(before);
  expect(keepSame(before, { a: 2 })).toEqual({ a: 2 });
});

it('Recent drops the one unused the longest', () => {
  const recent = new Recent<number>(2);
  recent.set('a', 1);
  recent.set('b', 2);
  recent.get('a');
  recent.set('c', 3);
  expect([recent.get('a'), recent.get('b'), recent.get('c')]).toEqual([1, undefined, 3]);
});
