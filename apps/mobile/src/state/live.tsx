import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import { AppState, Platform, Vibration } from 'react-native';

import { badgeCount, newlyNeeding, pollDelay } from '../lib/chat';
import { troubleOf, type Trouble } from '../lib/follow';
import { keepSame, keepSessions, readList, storeList, type StoredList } from '../lib/keep';
import type { SavedView, Session, SessionsReply, SessionState, ViewGroup } from '../lib/types';
import { alertOn, beep, notify, setBadge } from '../platform/alerts';
import { keepPush } from '../platform/push';
import { prefs } from '../platform/storage';
import { listKey, useApp } from './app';
import { warmChats } from './chats';
import { saveDrafts } from './draft';
import { startFollowing } from './useFollow';

export type ScreenKind = 'list' | 'chat' | 'code' | 'other';

interface Live {
  sessions: Session[];
  views: SavedView[];
  /** The desktop's own list, when this Hangar sends it. */
  desktop?: ViewGroup[];
  /** The session of "Mi computadora"; null while there is none, undefined on an older Hangar. */
  computer?: string | null;
  notices: number;
  /** False after Hangar failed to answer twice in a row, until it answers. */
  online: boolean;
  /** Why, while it is not online. */
  trouble: Trouble;
  loaded: boolean;
  /** The computer can turn a recording into text. */
  dictation: boolean;
  refresh(): Promise<void>;
  /** Which conversation is on screen, so it does not buzz for itself and polls faster. */
  setReading(id: string | null): void;
  setScreen(kind: ScreenKind): void;
  /** Applies a change before the server confirms it, so a thumb does not wait for the poll. */
  patch(id: string, change: Partial<Session>): void;
}

const Ctx = createContext<Live | null>(null);

/** With a Hangar that does not hold requests, how often the list is asked for behind another screen. */
const LIST_IN_BACKGROUND_MS = 5000;
/** The ages on the cards move without anything else changing. */
const AGES_MS = 60_000;
const STORE_MS = 2000;
/** Conversations read ahead: the ones he is most likely to open. */
const WARM = 4;
const MOST_WARM = 8;

/**
 * The session list, followed while the app is in front. Every screen reads it from here, so the
 * list, the bell and the alerts come from one request.
 */
export function LiveProvider({ children }: { children: React.ReactNode }) {
  const { client, t, server } = useApp();
  const stored = server ? listKey(server.id) : null;
  // What the list said last time shows at once; `loaded` stays false until Hangar answers.
  const [before] = useState(() => (stored ? readList(prefs.get(stored)) : null));
  const [sessions, setSessions] = useState<Session[]>(before?.sessions ?? []);
  const [views, setViews] = useState<SavedView[]>(before?.views ?? []);
  const [notices, setNotices] = useState(before?.notices ?? 0);
  const [desktop, setDesktop] = useState<ViewGroup[] | undefined>(before?.desktop);
  const [computer, setComputer] = useState(before?.computer);
  const [online, setOnline] = useState(true);
  const [trouble, setTrouble] = useState<Trouble>('computer');
  const [loaded, setLoaded] = useState(false);
  const [dictation, setDictation] = useState(false);
  const reading = useRef<string | null>(null);
  const screen = useRef<ScreenKind>('list');
  const states = useRef(new Map<string, SessionState>());
  const sessionsRef = useRef<Session[]>([]);
  const warmed = useRef(new Set<string>());
  const toStore = useRef<StoredList | null>(null);
  const storing = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

  const storeNow = useCallback(() => {
    clearTimeout(storing.current);
    storing.current = undefined;
    if (stored && toStore.current) prefs.set(stored, storeList(toStore.current));
    toStore.current = null;
  }, [stored]);

  useEffect(() => {
    const sub = AppState.addEventListener('change', (next) => {
      if (next === 'active') return;
      storeNow();
      saveDrafts();
    });
    return () => {
      sub.remove();
      // Not stored here: this also runs when he disconnects, which erases it.
      clearTimeout(storing.current);
    };
  }, [storeNow]);

  const show = useCallback(
    (list: SessionsReply) => {
      for (const session of newlyNeeding(states.current, list.sessions, reading.current)) {
        if (alertOn()) {
          Vibration.vibrate([0, 40, 60, 40]);
          beep();
          notify(t.needsYouNotice(session.title), [session.project, session.branch].filter(Boolean).join(' · '));
        }
      }
      states.current = new Map(list.sessions.map((s) => [s.id, s.state]));
      sessionsRef.current = list.sessions;
      setSessions((held) => keepSessions(held, list.sessions));
      setViews((held) => keepSame(held, list.views || []));
      setDesktop((held) => keepSame(held, list.desktop));
      setNotices(list.notices || 0);
      setComputer(list.computer);
      setBadge(badgeCount(list.sessions));
      setLoaded(true);
      toStore.current = list;
      storing.current ??= setTimeout(storeNow, STORE_MS);
      const waiting = list.sessions.filter((s) => s.hasChat && (s.state === 'needs-you' || s.unread));
      const cold = waiting.filter((s) => s.id !== reading.current && !warmed.current.has(s.id)).slice(0, Math.min(WARM, MOST_WARM - warmed.current.size));
      // Read again the next time each one turns to him.
      warmed.current = new Set(waiting.filter((s) => cold.includes(s) || warmed.current.has(s.id)).map((s) => s.id));
      if (client && cold.length) setTimeout(() => void warmChats(client, cold.map((s) => s.id)), 300);
    },
    [t, client, storeNow],
  );

  const health = useCallback((failures: number, error: unknown) => {
    // One failure is a phone changing networks; two are worth saying.
    if (failures === 1) return;
    setOnline(failures === 0);
    if (failures) setTrouble(troubleOf(error, typeof navigator === 'undefined' || navigator.onLine !== false));
  }, []);

  const refresh = useCallback(async () => {
    if (!client) return;
    try {
      show(await client.sessions());
      health(0, null);
    } catch {
      // The follower below is the one that says when Hangar is gone.
    }
  }, [client, show, health]);

  useEffect(() => {
    client?.info().then(
      (info) => setDictation(!!info.dictation),
      () => {},
    );
  }, [client, online]);

  useEffect(() => {
    if (client) keepPush(client).catch(() => {});
  }, [client]);

  useEffect(() => {
    if (!client) return;
    const following = startFollowing<SessionsReply>({
      ask: client.sessionsAfter,
      changed: show,
      health,
      pause: () => (screen.current === 'list' ? pollDelay('list', sessionsRef.current, null) : LIST_IN_BACKGROUND_MS),
      wholeEveryMs: AGES_MS,
    });
    return following.stop;
  }, [client, show, health]);

  const [doing] = useState(() => ({
    setReading: (id: string | null) => {
      reading.current = id;
    },
    setScreen: (kind: ScreenKind) => {
      screen.current = kind;
    },
    patch: (id: string, change: Partial<Session>) => {
      setSessions((list) => list.map((s) => (s.id === id ? { ...s, ...change } : s)));
    },
  }));
  const value = useMemo<Live>(
    () => ({ sessions, views, desktop, computer, notices, online, trouble, loaded, dictation, refresh, ...doing }),
    [sessions, views, desktop, computer, notices, online, trouble, loaded, dictation, refresh, doing],
  );
  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useLive(): Live {
  const found = useContext(Ctx);
  if (!found) throw new Error('useLive outside LiveProvider');
  return found;
}

/** Whether this platform can show a system notification while the app is open. */
export const canNotify = Platform.OS === 'web';
