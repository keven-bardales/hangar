import { follow, troubleOf, WAIT_S, type Same } from '../follow';

interface Reply {
  version?: string;
  n: number;
}

type Asked = { known: string; wait: number; signal: AbortSignal };

/** A server that answers with `replies` in turn; a function runs when its turn comes. */
function setup(replies: (() => Promise<Reply | Same>)[], wholeEveryMs?: number, known?: string) {
  let same = 0;
  const asked: Asked[] = [];
  const seen: number[] = [];
  const health: number[] = [];
  const follower = follow<Reply>({
    ask: (known, wait, signal) => {
      asked.push({ known, wait, signal });
      const reply = replies.shift();
      return reply ? reply() : new Promise(() => {});
    },
    changed: (reply) => seen.push(reply.n),
    health: (failures) => health.push(failures),
    pause: () => 2000,
    wholeEveryMs,
    known: known === undefined ? undefined : () => known,
    same: () => (same += 1),
  });
  return { asked, seen, health, follower, sames: () => same };
}

const says = (reply: Reply | Same) => () => Promise.resolve(reply);
const fails = () => Promise.reject(new Error('no network'));

describe('follow', () => {
  beforeEach(() => jest.useFakeTimers());
  afterEach(() => jest.useRealTimers());

  it('asks at once, then holds the next request until there is news', async () => {
    const { asked, seen, follower } = setup([
      says({ version: 'v1', n: 1 }),
      () => new Promise((done) => setTimeout(() => done({ version: 'v2', n: 2 }), 5000)),
    ]);
    await jest.advanceTimersByTimeAsync(200);
    expect(asked.map((a) => [a.known, a.wait])).toEqual([['', 0], ['v1', WAIT_S]]);
    await jest.advanceTimersByTimeAsync(5200);
    expect(seen).toEqual([1, 2]);
    expect(asked[2].known).toBe('v2');
    follower.stop();
  });

  it('starts from the version already on screen', async () => {
    const { asked, seen, follower, sames } = setup([says({ same: true })], undefined, 'v7');
    await jest.advanceTimersByTimeAsync(100);
    expect(asked[0].known).toBe('v7');
    expect([seen, sames()]).toEqual([[], 1]);
    follower.stop();
  });

  it('waits between questions to a Hangar that answers at once', async () => {
    const same = says({ same: true });
    const { asked, follower } = setup([says({ version: 'v1', n: 1 }), same, same]);
    await jest.advanceTimersByTimeAsync(200);
    expect(asked).toHaveLength(2);
    await jest.advanceTimersByTimeAsync(1900);
    expect(asked).toHaveLength(2);
    await jest.advanceTimersByTimeAsync(200);
    expect(asked).toHaveLength(3);
    follower.stop();
  });

  it('waits too when the answer carries no version', async () => {
    const { asked, follower } = setup([says({ n: 1 }), says({ n: 2 })]);
    await jest.advanceTimersByTimeAsync(1900);
    expect(asked).toHaveLength(1);
    await jest.advanceTimersByTimeAsync(200);
    expect(asked).toHaveLength(2);
    follower.stop();
  });

  it('gives up on a request that never ends and asks again', async () => {
    const { asked, health, seen, follower } = setup([
      () => new Promise((_, no) => setTimeout(() => no(new Error('aborted')), 8000)),
      fails,
      says({ version: 'v1', n: 1 }),
    ]);
    await jest.advanceTimersByTimeAsync(7900);
    expect(asked[0].signal.aborted).toBe(false);
    await jest.advanceTimersByTimeAsync(3000);
    expect(asked[0].signal.aborted).toBe(true);
    expect(health).toEqual([1, 2, 0]);
    expect(seen).toEqual([1]);
    follower.stop();
  });

  it('drops a frozen request when the phone comes back', async () => {
    let late: (reply: Reply) => void = () => {};
    const { asked, seen, follower } = setup([
      () => new Promise((done) => (late = done)),
      says({ version: 'v2', n: 2 }),
    ]);
    follower.restart();
    expect(asked[0].signal.aborted).toBe(true);
    late({ version: 'v1', n: 1 });
    await jest.advanceTimersByTimeAsync(10);
    expect(seen).toEqual([2]);
    follower.stop();
    await jest.advanceTimersByTimeAsync(60_000);
    expect(asked).toHaveLength(2);
  });

  it('asks for everything again now and then, so the ages move', async () => {
    const held = () => new Promise<Same>((done) => setTimeout(() => done({ same: true }), 20_000));
    const { asked, follower } = setup([says({ version: 'v1', n: 1 }), held, held, held], 60_000);
    await jest.advanceTimersByTimeAsync(61_000);
    expect(asked.map((a) => a.known)).toEqual(['', 'v1', 'v1', 'v1', '']);
    follower.stop();
  });

  it('says what is wrong', () => {
    expect(troubleOf(new Error('x'), false)).toBe('phone');
    expect(troubleOf(new Error('x'), true)).toBe('computer');
    expect(troubleOf({ status: 502 }, true)).toBe('hangar');
  });
});
