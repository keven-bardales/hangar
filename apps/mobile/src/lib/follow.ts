// Following something on the server: one request is held open until there is news, so a change
// shows when it happens. A Hangar from before `?wait=` answers at once, and is asked again after
// a pause instead.

/** How long the server may hold a request, in seconds. It holds no longer than this itself. */
export const WAIT_S = 20;
/** A request that is not held gets this long: enough for a slow network, short to notice a dead one. */
const ASK_MS = 8_000;
/** A held "nothing changed" takes seconds; one that comes back sooner was not held. */
const HELD_MS = 1_000;
/** Between two answers with news, unless `breathMs` says otherwise, so a burst does not draw the screen for each line. */
const BREATH_MS = 150;
const RETRY_MS = [500, 1_500, 3_000, 6_000];

export interface Same {
  same: true;
}

export interface FollowOptions<T extends object> {
  ask: (known: string, wait: number, signal: AbortSignal) => Promise<T | Same>;
  changed: (reply: T) => void;
  /** After an answer that says nothing changed. */
  same?: () => void;
  /** The version already on screen, so the first question can be answered with "the same". */
  known?: () => string;
  /** After every answer with 0, and after every failure with how many there have been in a row. */
  health?: (failures: number, error: unknown) => void;
  /** The pause between questions to a Hangar that does not hold them. */
  pause: () => number;
  breathMs?: number;
  /** Asks for everything again this often, for what changes without a new version, such as ages. */
  wholeEveryMs?: number;
}

export interface Follower {
  /** Drops whatever is in flight and asks now: the phone woke up, or he asked for it. */
  restart(): void;
  stop(): void;
}

export function follow<T extends object>(options: FollowOptions<T>): Follower {
  let version = options.known?.() ?? '';
  let failures = 0;
  let wholeAt = 0;
  /** Each start has its number; an answer to an older one is ignored. */
  let run = 0;
  let abort: AbortController | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;

  const step = async (mine: number, first: boolean) => {
    const started = Date.now();
    const whole = !!options.wholeEveryMs && started - wholeAt >= options.wholeEveryMs;
    // The first question is not held, so a connection that is gone is known in seconds.
    const wait = first || failures || whole ? 0 : WAIT_S;
    abort = new AbortController();
    const limit = setTimeout(() => abort?.abort(), ASK_MS + wait * 1000);
    let next: number;
    let again = false;
    try {
      const reply = await options.ask(whole ? '' : version, wait, abort.signal);
      if (mine !== run) return;
      failures = 0;
      options.health?.(0, null);
      if ('same' in reply) {
        options.same?.();
        next = wait === 0 ? 0 : Date.now() - started < HELD_MS ? options.pause() : 0;
      } else {
        const said = (reply as { version?: unknown }).version;
        version = typeof said === 'string' ? said : '';
        wholeAt = Date.now();
        options.changed(reply as T);
        next = version ? (options.breathMs ?? BREATH_MS) : options.pause();
      }
    } catch (error) {
      if (mine !== run) return;
      failures += 1;
      options.health?.(failures, error);
      next = RETRY_MS[Math.min(failures, RETRY_MS.length) - 1];
      again = true;
    } finally {
      clearTimeout(limit);
    }
    timer = setTimeout(() => void step(mine, again), next);
  };

  const start = () => {
    run += 1;
    if (timer) clearTimeout(timer);
    abort?.abort();
    void step(run, true);
  };
  start();
  return {
    restart: start,
    stop: () => {
      run += 1;
      if (timer) clearTimeout(timer);
      abort?.abort();
    },
  };
}

/** Why Hangar cannot be reached, which decides what he should look at. */
export type Trouble = 'phone' | 'computer' | 'hangar';

export function troubleOf(error: unknown, phoneOnline: boolean): Trouble {
  if (!phoneOnline) return 'phone';
  // Something answered, so the computer is reachable and Hangar behind it is not.
  const status = (error as { status?: unknown } | null)?.status;
  return typeof status === 'number' ? 'hangar' : 'computer';
}
