import Constants from 'expo-constants';
import { getLocales } from 'expo-localization';
import { createContext, useCallback, useContext, useEffect, useMemo, useState } from 'react';
import { AppState as Phone, Platform, useColorScheme } from 'react-native';

import { ApiError, createClient, pair, type Client } from '../lib/api';
import { pickLang, stringsFor, type Lang, type Strings } from '../lib/i18n';
import { closesAfter } from '../lib/lock';
import { normalizeBase, normalizeCode, parseLink, type PairLink } from '../lib/pairing';
import { serverStore, type Paired, type Server } from '../lib/servers';
import { dark, light, type Colors } from '../lib/theme';
import { grants, makeKey, recognise } from '../platform/lock';
import { prefs, secure } from '../platform/storage';
import { forgetChats } from './chats';

interface AppState {
  ready: boolean;
  lang: Lang;
  t: Strings;
  colors: Colors;
  isDark: boolean;
  server: Paired | null;
  servers: Server[];
  client: Client | null;
  /** Why the app is back on the pairing screen, when it was sent there. */
  pairNote: string;
  /** A pairing started from the page's own link (`#pair=`), while it runs or after it failed. */
  linkPairing: { busy: boolean; error: string };
  pairManual(base: string, code: string): Promise<void>;
  pairLink(link: PairLink): Promise<void>;
  switchTo(id: string): Promise<void>;
  forget(id: string): Promise<void>;
  /** Revokes this device on the server in use, then forgets it here. */
  disconnectThis(): Promise<void>;
  /** This phone asks for Face ID on the server in use. */
  hasLock: boolean;
  /** It does and he has not given it yet, so nothing of Hangar shows. */
  locked: boolean;
  /** Asks him for Face ID and opens Hangar. */
  openLock(): Promise<void>;
  setLock(on: boolean): Promise<void>;
}

const Ctx = createContext<AppState | null>(null);

const store = serverStore(secure);

/** Where the last list of a server is kept, to show it while Hangar answers. */
export const listKey = (server: string) => 'hangar.list.' + server;

/** Whether a server asks for Face ID, kept here so its lock shows before the first request. */
const lockKey = (server: string) => 'hangar.lock.' + server;
const grantKey = (server: string) => 'hangar.grant.' + server;
/** When the app was last put away, kept with the grant in case iOS starts the page over. */
const AWAY_KEY = 'hangar.away';

/** Drops a server and everything read from it. */
async function drop(id: string) {
  await store.remove(id);
  prefs.set(lockKey(id), null);
  grants.set(grantKey(id), null);
  prefs.set(listKey(id), null);
  forgetChats();
}

/** What the server lists this phone as, so he can tell his devices apart. */
function deviceName(): string {
  if (Platform.OS === 'web') {
    const agent = typeof navigator === 'undefined' ? '' : navigator.userAgent;
    const browser = /Edg\//.test(agent)
      ? 'Edge'
      : /Firefox\//.test(agent)
        ? 'Firefox'
        : /Chrome\//.test(agent)
          ? 'Chrome'
          : /Safari\//.test(agent)
            ? 'Safari'
            : 'Browser';
    const system = /Android/.test(agent)
      ? 'Android'
      : /iPhone|iPad/.test(agent)
        ? 'iOS'
        : /Windows/.test(agent)
          ? 'Windows'
          : /Mac OS/.test(agent)
            ? 'macOS'
            : /Linux/.test(agent)
              ? 'Linux'
              : '';
    return [browser, system].filter(Boolean).join(' · ');
  }
  return Constants.deviceName || (Platform.OS === 'ios' ? 'iPhone' : 'Android');
}

/** The link the web build was opened with, cleared from the address bar once read. */
function takeWebLink(): PairLink | null {
  if (Platform.OS !== 'web' || typeof window === 'undefined') return null;
  const found = parseLink(window.location.href);
  if (!found) return null;
  // The token or code must not stay in the history or a bookmark.
  window.history.replaceState(null, '', window.location.pathname);
  // In development the page comes from Metro, not from Hangar, so the API is elsewhere.
  const dev = process.env.EXPO_PUBLIC_HANGAR_BASE;
  return dev ? { ...found, base: dev } : found;
}

function pairError(t: Strings, error: unknown): string {
  if (error instanceof ApiError) {
    if (error.status === 401) return t.pairBadCode;
    if (error.status === 410) return t.pairExpired;
    if (error.status === 429) return t.pairTooMany;
    return t.pairFailed(error.message);
  }
  return t.pairFailed(error instanceof Error ? error.message : String(error));
}

export function AppProvider({ children }: { children: React.ReactNode }) {
  const scheme = useColorScheme();
  const isDark = scheme !== 'light';
  const lang = useMemo(() => pickLang(getLocales().map((l) => l.languageCode)), []);
  const t = stringsFor(lang);
  const [ready, setReady] = useState(false);
  const [server, setServer] = useState<Paired | null>(null);
  const [servers, setServers] = useState<Server[]>([]);
  const [pairNote, setPairNote] = useState('');
  const [linkPairing, setLinkPairing] = useState({ busy: false, error: '' });
  const [lock, setLockState] = useState({ on: false, open: true });

  const readLock = useCallback((id: string) => {
    const on = prefs.get(lockKey(id)) === 'on';
    setLockState({ on, open: !on || !!grants.get(grantKey(id)) });
  }, []);

  /** Notes what the server says of this phone's lock, and shows it. */
  const holdLock = useCallback(
    (id: string, on: boolean, grant: string | null) => {
      prefs.set(lockKey(id), on ? 'on' : null);
      grants.set(grantKey(id), grant);
      readLock(id);
    },
    [readLock],
  );

  const reload = useCallback(async () => {
    const [list, active] = [await store.list(), await store.active()];
    if (active) readLock(active.id);
    else setLockState({ on: false, open: true });
    setServers(list);
    setServer(active);
  }, [readLock]);

  const learnHost = useCallback(
    async (paired: Paired) => {
      try {
        const info = await createClient({ base: paired.base, token: paired.token }).info();
        if (info.host) {
          await store.rename(paired.id, info.host);
          await reload();
        }
      } catch {
        // An older Hangar has no /api/info; the host from the URL stays.
      }
    },
    [reload],
  );

  const pairLink = useCallback(
    async (link: PairLink) => {
      let paired: Paired;
      if (link.kind === 'token') {
        paired = await store.add({ base: link.base, token: link.token });
      } else {
        const reply = await pair(link.base, normalizeCode(link.code), deviceName());
        paired = await store.add({ base: link.base, token: reply.token, device: reply.device });
      }
      setPairNote('');
      await reload();
      void learnHost(paired);
    },
    [reload, learnHost],
  );

  const pairManual = useCallback(
    async (baseText: string, code: string) => {
      const base = normalizeBase(baseText);
      if (!base) throw new Error(t.pairBadBase);
      try {
        await pairLink({ kind: 'pair', base, code });
      } catch (error) {
        throw new Error(pairError(t, error));
      }
    },
    [pairLink, t],
  );

  useEffect(() => {
    let alive = true;
    (async () => {
      await prefs.load();
      await reload();
      if (!alive) return;
      setReady(true);
      const link = takeWebLink();
      if (link) {
        setLinkPairing({ busy: true, error: '' });
        try {
          await pairLink(link);
          setLinkPairing({ busy: false, error: '' });
        } catch (error) {
          setLinkPairing({ busy: false, error: pairError(t, error) });
        }
      }
    })();
    return () => {
      alive = false;
    };
    // Runs once: the link is read when the app opens.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const revoked = useCallback(async (id: string) => {
    await drop(id);
    setPairNote(t.pairRevoked);
    await reload();
  }, [reload, t]);

  const client = useMemo(
    () =>
      server
        ? createClient({
            base: server.base,
            token: server.token,
            onUnauthorized: () => void revoked(server.id),
            unlock: () => grants.get(grantKey(server.id)),
            onLocked: () => holdLock(server.id, true, null),
          })
        : null,
    [server, revoked, holdLock],
  );

  // Put away for a while, it closes: whoever picks the phone up next has to be him.
  useEffect(() => {
    if (!server || !client || !lock.on) return;
    const back = () => {
      const away = Number(grants.get(AWAY_KEY)) || null;
      grants.set(AWAY_KEY, null);
      if (!closesAfter(away, Date.now())) return;
      if (grants.get(grantKey(server.id))) void client.lock({ do: 'close' }).catch(() => {});
      holdLock(server.id, true, null);
    };
    back();
    const sub = Phone.addEventListener('change', (next) => {
      if (next === 'active') back();
      else if (next === 'background') grants.set(AWAY_KEY, String(Date.now()));
    });
    return () => sub.remove();
  }, [server, client, lock.on, holdLock]);

  const openLock = useCallback(async () => {
    if (!server || !client) return;
    const state = await client.lockState();
    if (!state.on || !state.credential) return holdLock(server.id, false, null);
    const { challenge } = await client.lock({ do: 'challenge' });
    const signed = await recognise(challenge ?? '', state.credential);
    if (!signed) throw new Error(t.lockCancelled);
    holdLock(server.id, true, (await client.lock(signed)).grant ?? null);
  }, [server, client, holdLock, t]);

  const setLock = async (on: boolean) => {
    if (!server || !client) return;
    if (!on) {
      await client.lock({ do: 'off' });
      return holdLock(server.id, false, null);
    }
    const { challenge, device } = await client.lock({ do: 'challenge' });
    const made = await makeKey(challenge ?? '', device ?? '', 'Hangar · ' + server.host);
    if (!made) throw new Error(t.lockCancelled);
    holdLock(server.id, true, (await client.lock(made)).grant ?? null);
  };

  const value: AppState = {
    ready,
    lang,
    t,
    colors: isDark ? dark : light,
    isDark,
    server,
    servers,
    client,
    pairNote,
    linkPairing,
    hasLock: lock.on,
    locked: !!server && !lock.open,
    openLock,
    setLock,
    pairManual,
    pairLink,
    switchTo: async (id) => {
      await store.setActive(id);
      await reload();
    },
    forget: async (id) => {
      await drop(id);
      await reload();
    },
    disconnectThis: async () => {
      const current = server;
      if (!current) return;
      if (client && current.device) {
        try {
          await client.revoke(current.device);
        } catch {
          // Already gone on the server, or an older Hangar: forgetting it here is what matters.
        }
      }
      await drop(current.id);
      await reload();
    },
  };

  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useApp(): AppState {
  const found = useContext(Ctx);
  if (!found) throw new Error('useApp outside AppProvider');
  return found;
}

/** The client of the server in use; screens under the tabs only render with one. */
export function useClient(): Client {
  const { client } = useApp();
  if (!client) throw new Error('no paired server');
  return client;
}
