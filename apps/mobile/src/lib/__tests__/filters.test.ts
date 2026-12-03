import { chips, matches, newest, resolveChip, visible } from '../filters';
import type { SavedView, Session } from '../types';

// eslint-disable-next-line @typescript-eslint/no-require-imports
const data = require('../../../mock/data');
const sample = (): Session[] => data.sessions();

describe('filters', () => {
  it('attention keeps the work in hand and the account question, needs-you first', () => {
    const shown = visible(sample(), 'attention', [], '');
    expect(shown.map((s) => s.id)).toEqual(['s1', 's4', 's2']);
  });

  it('built-in chips filter by state, unread and awake', () => {
    expect(visible(sample(), 'needs-you', [], '').map((s) => s.id)).toEqual(['s4', 's1']);
    expect(visible(sample(), 'unread', [], '').map((s) => s.id)).toEqual(['s1']);
    expect(visible(sample(), 'awake', [], '').map((s) => s.id)).not.toContain('s3');
    expect(visible(sample(), 'all', [], '')).toHaveLength(4);
  });

  it('a saved view applies states, project and the hides', () => {
    const view: SavedView = { name: 'api', states: [], unread: false, project: 'api', hideMain: true, hideDetached: false };
    expect(visible(sample(), 'saved:api', [view], '').map((s) => s.id).sort()).toEqual(['s2', 's4']);
    const done: SavedView = { name: 'd', states: ['done'], unread: true, project: null, hideMain: false, hideDetached: false };
    expect(visible(sample(), 'saved:d', [done], '').map((s) => s.id).sort()).toEqual(['s1', 's3']);
  });

  it('search needs every word somewhere in title, project or branch', () => {
    const s = sample()[0];
    expect(matches(s, 'shop timeout')).toBe(true);
    expect(matches(s, 'shop rate')).toBe(false);
    expect(matches(s, '  ')).toBe(true);
  });

  it('a chip deleted on the desktop falls back to all', () => {
    expect(resolveChip('saved:gone', [])).toBe('all');
    expect(resolveChip('unread', [])).toBe('unread');
    expect(chips([]).map((c) => c.id)[0]).toBe('attention');
  });

  it('newest is the session idle the shortest', () => {
    expect(newest(sample())?.id).toBe('s2');
  });
});
