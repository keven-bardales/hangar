import {
  accountChoices,
  badgeCount,
  groupTurns,
  namedFile,
  newlyNeeding,
  patchKind,
  pictures,
  pollDelay,
  settlePending,
  type Pending,
} from '../chat';
import type { Session, SessionState, Turn } from '../types';

// eslint-disable-next-line @typescript-eslint/no-require-imports
const data = require('../../../mock/data');

describe('groupTurns', () => {
  it('folds a run of tool-only turns into one group', () => {
    const turns: Turn[] = data.turns(Date.parse('2026-12-02T12:00:00Z'));
    const groups = groupTurns(turns);
    expect(groups.map((g) => g.turns.length)).toEqual([1, 2, 1]);
    expect(groups[1].quiet).toBe(true);
  });

  it('changes the signature when a tool answer arrives', () => {
    const turn: Turn = {
      who: 'agent',
      at: 'x',
      text: '',
      steps: [{ kind: 'tool', name: 'Bash', summary: '', input: '', result: '', failed: false }],
    };
    const before = groupTurns([turn])[0].signature;
    const after = groupTurns([{ ...turn, steps: [{ ...turn.steps[0], result: 'ok' } as never] }])[0].signature;
    expect(after).not.toBe(before);
  });
});

describe('settlePending', () => {
  const now = Date.parse('2026-12-02T12:00:00Z');
  const pending = (text: string, status: Pending['status'] = 'sent', at = now): Pending => ({ id: 1, text, at, status });
  const user = (text: string, at = now + 1000): Turn => ({ who: 'user', at: new Date(at).toISOString(), text, steps: [] });

  it('drops a bubble once the transcript holds its first words', () => {
    expect(settlePending([pending('hello   there')], [user('hello there, more')], now)).toEqual([]);
    expect(settlePending([pending('hello')], [user('other')], now)).toHaveLength(1);
  });

  it('keeps failed bubbles and drops ones older than two minutes', () => {
    expect(settlePending([pending('x', 'failed')], [user('x')], now)).toHaveLength(1);
    expect(settlePending([pending('x', 'sent', now - 130_000)], [], now)).toEqual([]);
  });
});

describe('accountChoices', () => {
  it('reads the choices and the suggested account from the wrapper screen', () => {
    const screen = data.sessions()[3].screen;
    expect(accountChoices(screen)).toEqual({
      choices: [
        { digit: '1', name: 'personal' },
        { digit: '2', name: 'work' },
      ],
      suggested: 'personal',
    });
    expect(accountChoices('')).toEqual({ choices: [], suggested: '' });
  });
});

describe('namedFile', () => {
  it('accepts files with or without a line', () => {
    expect(namedFile('src/view.rs:214')).toEqual({ path: 'src/view.rs', line: 214 });
    expect(namedFile('README.md')).toEqual({ path: 'README.md' });
    expect(namedFile('./scripts/')).toEqual({ path: './scripts/' });
  });

  it('refuses commands, calls, versions, URLs and branches', () => {
    for (const not of ['cargo test', 'run()', 'v1.2.3', 'https://x.io/a.ts', 'alex/branch', 'a.ts:x']) {
      expect(namedFile(not)).toBeNull();
    }
  });
});

describe('pictures', () => {
  it('finds up to eight picture paths and skips URLs', () => {
    expect(pictures('see `/tmp/a.png`, and (b.JPG) or https://x/c.png')).toEqual(['/tmp/a.png', 'b.JPG']);
    expect(pictures(Array.from({ length: 10 }, (_, i) => i + '.png').join(' '))).toHaveLength(8);
  });
});

describe('alerts and polling', () => {
  const sessions: Session[] = data.sessions();

  it('reports only sessions that just turned to needs-you, never the one being read', () => {
    const before = new Map<string, SessionState>([
      ['s1', 'working'],
      ['s2', 'working'],
      ['s3', 'done'],
      ['s4', 'working'],
    ]);
    expect(newlyNeeding(before, sessions, 's4').map((s) => s.id)).toEqual(['s1']);
    expect(newlyNeeding(new Map(), sessions, null)).toEqual([]);
  });

  it('counts the badge and picks the poll delay from what is on screen', () => {
    expect(badgeCount(sessions)).toBe(2);
    expect(pollDelay('chat', sessions, 's2')).toBe(1800);
    expect(pollDelay('chat', sessions, 's1')).toBe(3000);
    expect(pollDelay('code', sessions, null)).toBe(10_000);
    expect(pollDelay('list', sessions, null)).toBe(3000);
    expect(pollDelay('list', sessions.filter((s) => s.state !== 'working'), null)).toBe(8000);
  });

  it('colours diff lines by kind', () => {
    expect(['@@ -1 +1 @@', '+++ b/a', '+x', '-y', 'index 1..2', ' z'].map(patchKind)).toEqual([
      'hunk', 'meta', 'add', 'del', 'meta', '',
    ]);
  });
});
