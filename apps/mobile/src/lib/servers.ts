import { serverId } from './pairing';

/** Where values live. The platform module backs it with SecureStore or localStorage. */
export interface KeyValue {
  get(key: string): Promise<string | null>;
  set(key: string, value: string): Promise<void>;
  remove(key: string): Promise<void>;
}

/** A Hangar machine this phone is paired with. The token is kept apart, under its own key. */
export interface Server {
  id: string;
  base: string;
  /** The machine's name from `/api/info`, or the host of the base URL until it is known. */
  host: string;
  /** This phone's device id on that machine, for "disconnect this device". */
  device: string;
  addedAt: number;
}

export interface Paired extends Server {
  token: string;
}

const LIST = 'hangar.servers';
const ACTIVE = 'hangar.active';
const tokenKey = (id: string) => `hangar.token.${id}`;

export function memoryStore(seed: Record<string, string> = {}): KeyValue & {
  dump(): Record<string, string>;
} {
  const data = new Map(Object.entries(seed));
  return {
    get: async (key) => data.get(key) ?? null,
    set: async (key, value) => {
      data.set(key, value);
    },
    remove: async (key) => {
      data.delete(key);
    },
    dump: () => Object.fromEntries(data),
  };
}

function hostOf(base: string): string {
  return base.replace(/^https?:\/\//, '').split(/[/:]/)[0] || base;
}

/** The paired servers, which one is in use, and their tokens. */
export function serverStore(kv: KeyValue) {
  async function list(): Promise<Server[]> {
    const raw = await kv.get(LIST);
    if (!raw) return [];
    try {
      const parsed = JSON.parse(raw) as Server[];
      return Array.isArray(parsed) ? parsed.filter((s) => s && s.id && s.base) : [];
    } catch {
      return [];
    }
  }

  async function write(servers: Server[]) {
    await kv.set(LIST, JSON.stringify(servers));
  }

  async function load(id: string): Promise<Paired | null> {
    const server = (await list()).find((s) => s.id === id);
    if (!server) return null;
    const token = await kv.get(tokenKey(id));
    return token ? { ...server, token } : null;
  }

  return {
    list,
    load,

    /** Adds or replaces the server at this base, and makes it the one in use. */
    async add(entry: { base: string; token: string; device?: string; host?: string }) {
      const id = serverId(entry.base);
      const servers = await list();
      const before = servers.find((s) => s.id === id);
      const server: Server = {
        id,
        base: entry.base,
        host: entry.host || before?.host || hostOf(entry.base),
        device: entry.device ?? '',
        addedAt: before?.addedAt ?? Date.now(),
      };
      await kv.set(tokenKey(id), entry.token);
      await write([...servers.filter((s) => s.id !== id), server]);
      await kv.set(ACTIVE, id);
      return { ...server, token: entry.token } as Paired;
    },

    /** Records the machine name `/api/info` reported. */
    async rename(id: string, host: string) {
      const servers = await list();
      await write(servers.map((s) => (s.id === id ? { ...s, host } : s)));
    },

    /** Drops a server and its token; the next one left becomes active. */
    async remove(id: string) {
      const servers = (await list()).filter((s) => s.id !== id);
      await write(servers);
      await kv.remove(tokenKey(id));
      if ((await kv.get(ACTIVE)) === id) {
        if (servers.length) await kv.set(ACTIVE, servers[servers.length - 1].id);
        else await kv.remove(ACTIVE);
      }
    },

    async setActive(id: string) {
      await kv.set(ACTIVE, id);
    },

    /** The server in use with its token, falling back to the most recently added one. */
    async active(): Promise<Paired | null> {
      const id = await kv.get(ACTIVE);
      if (id) {
        const found = await load(id);
        if (found) return found;
      }
      const servers = await list();
      for (const server of [...servers].reverse()) {
        const found = await load(server.id);
        if (found) return found;
      }
      return null;
    },
  };
}

export type ServerStore = ReturnType<typeof serverStore>;
