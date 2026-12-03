import Constants from 'expo-constants';
import { getLocales } from 'expo-localization';
import { createContext, useCallback, useContext, useEffect, useMemo, useState } from 'react';
import { Platform, useColorScheme } from 'react-native';

import { ApiError, createClient, pair, type Client } from '../lib/api';
import { pickLang, stringsFor, type Lang, type Strings } from '../lib/i18n';
import { normalizeBase, normalizeCode, parseLink, type PairLink } from '../lib/pairing';
import { serverStore, type Paired, type Server } from '../lib/servers';
import { dark, light, type Colors } from '../lib/theme';
import { prefs, secure } from '../platform/storage';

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
}

const Ctx = createContext<AppState | null>(null);

const store = serverStore(secure);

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

  const reload = useCallback(async () => {
    setServers(await store.list());
    setServer(await store.active());
  }, []);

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
    await store.remove(id);
    setPairNote(t.pairRevoked);
    await reload();
  }, [reload, t]);

  const client = useMemo(
    () =>
      server
        ? createClient({ base: server.base, token: server.token, onUnauthorized: () => void revoked(server.id) })
        : null,
    [server, revoked],
  );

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
    pairManual,
    pairLink,
    switchTo: async (id) => {
      await store.setActive(id);
      await reload();
    },
    forget: async (id) => {
      await store.remove(id);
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
      await store.remove(current.id);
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
