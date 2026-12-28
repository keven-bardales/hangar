import { fits, named, withCursor } from '../terminal';

describe('the live terminal', () => {
  it('draws the cursor over the character it is on', () => {
    expect(withCursor(['ab', ['cd', '#f00', null, 1]], 3, '#fff', '#000')).toEqual([
      'ab',
      ['c', '#f00', null, 1],
      ['d', '#000', '#f00', 1],
    ]);
    expect(withCursor(['$'], 2, '#fff', '#000')).toEqual(['$', ' ', [' ', '#000', '#fff', 0]]);
  });

  it('keeps the name of a line that moved, and tells equal lines apart', () => {
    const before = named([['a'], ['b'], ['b']]).map((l) => l.key);
    const after = named([['b'], ['b'], ['c']]).map((l) => l.key);
    expect(after.slice(0, 2)).toEqual(before.slice(1));
    expect(new Set(after).size).toBe(3);
  });

  it('measures a screen in columns and rows', () => {
    expect(fits(400, 500, { width: 7, height: 15 })).toEqual({ cols: 57, rows: 33 });
    expect(fits(400, 60, { width: 7, height: 15 })?.rows).toBe(10);
    expect(fits(0, 500, { width: 7, height: 15 })).toBeNull();
  });
});
