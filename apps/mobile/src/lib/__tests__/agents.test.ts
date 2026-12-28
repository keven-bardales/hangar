import { nested } from '../agents';
import { span } from '../format';
import { allAtWork } from '../home';
import type { AgentsReply, Session, Subagent } from '../types';

const data = jest.requireActual<{ sessions(): Session[]; agents(): AgentsReply }>('../../../mock/data');
const [first] = data.agents().agents;
const agent = (id: string, parent: string | null): Subagent => ({ ...first, id, parent });

test('a subagent comes after the one that started it, and one whose parent is gone stands alone', () => {
  const listed = nested([agent('c', 'a'), agent('b', null), agent('a', null), agent('d', 'gone')]);
  expect(listed.map((one) => [one.agent.id, one.depth])).toEqual([
    ['b', 0],
    ['a', 0],
    ['c', 1],
    ['d', 0],
  ]);
});

test('the list says how many work in all, since the first one started', () => {
  const [one, two] = data.sessions();
  const at = (running: number, sinceMs: number, quiet: number) => ({ running, sinceMs, quiet });
  const sessions = [{ ...one, agents: at(2, 500, 1) }, { ...two, agents: at(1, 300, 0) }];
  expect(allAtWork(sessions)).toEqual({ running: 3, sinceMs: 300, quiet: 1 });
  expect(allAtWork([{ ...one, agents: null }, { ...two, agents: undefined }])).toBeNull();
});

test('a span is said to the minute', () => {
  expect(span(20_000)).toBe('< 1 min');
  expect(span(35 * 60_000)).toBe('35 min');
  expect(span(3 * 3_600_000)).toBe('3 h');
  expect(span(7 * 3_600_000 + 5 * 60_000)).toBe('7 h 5 min');
  expect(span(-5)).toBe('< 1 min');
});
