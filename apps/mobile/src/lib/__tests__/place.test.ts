import type { TurnGroup } from '../chat';
import { drawnFrom, openingPlace, placeAt, readPlace } from '../place';

const group = (key: string, quiet = false): TurnGroup => ({ key, quiet, turns: [], signature: key });
const groups = [group('a'), group('b'), group('c'), group('tools', true)];

describe('where a conversation opens', () => {
  it('opens at the first line of the last message, not at the tools after it', () => {
    expect(openingPlace(groups, null)).toEqual({ key: 'c', offset: 0 });
    expect(openingPlace([], null)).toBeNull();
  });

  it('opens where he was reading, unless he had reached the end or that message is gone', () => {
    expect(openingPlace(groups, { key: 'a', offset: 40, end: false })).toEqual({ key: 'a', offset: 40 });
    expect(openingPlace(groups, { key: 'a', offset: 40, end: true })).toEqual({ key: 'c', offset: 0 });
    expect(openingPlace(groups, { key: 'old', offset: 40, end: false })).toEqual({ key: 'c', offset: 0 });
  });

  it('remembers the message at the top and how far into it he was', () => {
    const tops = new Map([['a', 10], ['b', 300], ['c', 700], ['tools', 900]]);
    expect(placeAt(groups, tops, 450, false)).toEqual({ key: 'b', offset: 150, end: false });
    expect(placeAt(groups, tops, 0, false)).toEqual({ key: 'a', offset: 0, end: false });
  });

  it('skips what was said about background work', () => {
    const aside: TurnGroup = { ...group('note'), aside: true };
    expect(openingPlace([...groups, aside], null)).toEqual({ key: 'c', offset: 0 });
  });

  it('draws the end first, and more when he was reading further up', () => {
    const many = Array.from({ length: 30 }, (_, i) => group('g' + i));
    const end = drawnFrom(many, null);
    expect(end).toBeGreaterThan(15);
    expect(drawnFrom(many, { key: 'g10' })).toBeLessThanOrEqual(10);
    expect(drawnFrom(many, { key: 'gone' })).toBe(end);
    expect(drawnFrom(groups, null)).toBe(0);
  });

  it('ignores a saved place it cannot read', () => {
    expect(readPlace(null)).toBeNull();
    expect(readPlace('{"key":1}')).toBeNull();
    expect(readPlace('{"key":"a","offset":3,"end":true}')).toEqual({ key: 'a', offset: 3, end: true });
  });
});
