import { lightCounts, lightOf, underLight } from '../home';
import type { Session } from '../types';

const data = jest.requireActual<{ sessions(): Session[] }>('../../../mock/data');
const [asking, working, done, account] = data.sessions();
const shown = [
  { title: 'A', sessions: [asking, working] },
  { title: 'B', sessions: [{ ...done, unread: true }, { ...done, state: 'paused' as const }, account] },
];

test('needing him comes before unread, and working too', () => {
  expect(lightOf({ ...asking, unread: true })).toBe('need');
  expect(lightOf({ ...done, account: true })).toBe('need');
  expect(lightOf({ ...working, unread: true })).toBe('working');
  expect(lightOf({ ...done, unread: true })).toBe('unread');
  expect(lightOf({ ...done, state: 'paused' })).toBe('done');
});

test('the lights count every session once and leave only the groups that have some', () => {
  expect(lightCounts(shown)).toEqual({ need: 2, working: 1, unread: 1, done: 1 });
  expect(underLight(shown, 'working')).toEqual([{ title: 'A', sessions: [working] }]);
  expect(underLight(shown, null)).toBe(shown);
});
