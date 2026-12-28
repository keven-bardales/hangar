import { arranged, chips, matches, newest, resolveChip } from '../filters';
import type { SavedView, Session, ViewGroup } from '../types';

// eslint-disable-next-line @typescript-eslint/no-require-imports
const data = require('../../../mock/data');
const sample = (): Session[] => data.sessions();
const visible = (sessions: Session[], id: string, saved: SavedView[], needle: string) =>
  arranged(sessions, chips(saved).find((c) => c.id === id)!, needle).flatMap((group) => group.sessions);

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

  it('the desktop list keeps the headings and the order the desktop sent', () => {
    const desktop: ViewGroup[] = [
      { title: 'Fijadas', ids: ['s3'] },
      { title: 'Te necesitan', ids: ['s4', 'gone', 's1'] },
    ];
    const chip = chips([], desktop)[0];
    const shown = (needle: string) =>
      arranged(sample(), chip, needle).map((g) => [g.title, ...g.sessions.map((s) => s.id)]);
    expect(shown('')).toEqual([['Fijadas', 's3'], ['Te necesitan', 's4', 's1']]);
    expect(shown('shop')).toEqual([['Te necesitan', 's1']]);
  });

  it('a saved view uses the list the desktop sent instead of filtering here', () => {
    const view: SavedView = {
      name: 'v', states: ['done'], unread: false, project: null, hideMain: false, hideDetached: false,
      groups: [{ title: null, ids: ['s2', 's1'] }],
    };
    expect(visible(sample(), 'saved:v', [view], '').map((s) => s.id)).toEqual(['s2', 's1']);
  });

  it('opens on the desktop list, or on attention when this Hangar does not send it', () => {
    expect(resolveChip(null, [], [])).toBe('desktop');
    expect(resolveChip(null, [])).toBe('attention');
    expect(resolveChip('desktop', [])).toBe('attention');
    expect(resolveChip('working', [], [])).toBe('working');
  });

  it('attention keeps the order of opening on a tie', () => {
    const [a] = sample();
    const twins = ['z', 'b', 'm'].map((id) => ({ ...a, id }));
    expect(visible(twins, 'attention', [], '').map((s) => s.id)).toEqual(['z', 'b', 'm']);
  });

  it('newest is the session idle the shortest', () => {
    expect(newest(sample())?.id).toBe('s2');
  });
});
