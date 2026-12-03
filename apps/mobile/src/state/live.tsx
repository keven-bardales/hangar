import { createContext, useCallback, useContext, useEffect, useRef, useState } from 'react';
import { AppState as RNAppState, Platform, Vibration } from 'react-native';

import { badgeCount, newlyNeeding, pollDelay } from '../lib/chat';
import type { SavedView, Session, SessionState } from '../lib/types';
import { alertOn, beep, notify, setBadge } from '../platform/alerts';
import { useApp } from './app';

export type ScreenKind = 'list' | 'chat' | 'code' | 'other';

interface Live {
  sessions: Session[];
  views: SavedView[];
  notices: number;
  /** False after a poll failed, until one succeeds. */
  online: boolean;
  loaded: boolean;
  refresh(): Promise<void>;
  /** Which conversation is on screen, so it does not buzz for itself and polls faster. */
  setReading(id: string | null): void;
  setScreen(kind: ScreenKind): void;
  /** Applies a change before the server confirms it, so a thumb does not wait for the poll. */
  patch(id: string, change: Partial<Session>): void;
}

const Ctx = createContext<Live | null>(null);

/** How often the list refreshes while another screen is in front. */
const LIST_IN_BACKGROUND_MS = 8000;

/**
 * The session list, polled while the app is in front. Every screen reads it from here, so the
 * list, the bell and the alerts come from one request.
 */
export function LiveProvider({ children }: { children: React.ReactNode }) {
  const { client, t } = useApp();
  const [sessions, setSessions] = useState<Session[]>([]);
  const [views, setViews] = useState<SavedView[]>([]);
  const [notices, setNotices] = useState(0);
  const [online, setOnline] = useState(true);
  const [loaded, setLoaded] = useState(false);
  const reading = useRef<string | null>(null);
  const screen = useRef<ScreenKind>('list');
  const states = useRef(new Map<string, SessionState>());
  const sessionsRef = useRef<Session[]>([]);
  const busy = useRef(false);
  const active = useRef(true);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);

  const refresh = useCallback(async () => {
    if (!client || busy.current) return;
    busy.current = true;
    try {
      const list = await client.sessions();
      for (const session of newlyNeeding(states.current, list.sessions, reading.current)) {
        if (alertOn()) {
          Vibration.vibrate([0, 40, 60, 40]);
          beep();
          notify(t.needsYouNotice(session.title), [session.project, session.branch].filter(Boolean).join(' · '));
        }
      }
      states.current = new Map(list.sessions.map((s) => [s.id, s.state]));
      sessionsRef.current = list.sessions;
      setSessions(list.sessions);
      setViews(list.views || []);
      setNotices(list.notices || 0);
      setBadge(badgeCount(list.sessions));
      setOnline(true);
      setLoaded(true);
    } catch {
      setOnline(false);
    } finally {
      busy.current = false;
    }
  }, [client, t]);

  useEffect(() => {
    if (!client) return;
    let stopped = false;
    const loop = (wait: number) => {
      if (stopped) return;
      timer.current = setTimeout(async () => {
        if (active.current) await refresh();
        // A conversation or the code polls on its own; the list only needs to catch alerts then.
        loop(screen.current === 'list' ? pollDelay('list', sessionsRef.current, null) : LIST_IN_BACKGROUND_MS);
      }, wait);
    };
    loop(0);
    const sub = RNAppState.addEventListener('change', (next) => {
      active.current = next === 'active';
      if (active.current) void refresh();
    });
    return () => {
      stopped = true;
      if (timer.current) clearTimeout(timer.current);
      sub.remove();
    };
  }, [client, refresh]);

  const value: Live = {
    sessions,
    views,
    notices,
    online,
    loaded,
    refresh,
    setReading: (id) => {
      reading.current = id;
    },
    setScreen: (kind) => {
      screen.current = kind;
    },
    patch: (id, change) => {
      setSessions((list) => list.map((s) => (s.id === id ? { ...s, ...change } : s)));
    },
  };
  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useLive(): Live {
  const found = useContext(Ctx);
  if (!found) throw new Error('useLive outside LiveProvider');
  return found;
}

/** Whether this platform can show a system notification while the app is open. */
export const canNotify = Platform.OS === 'web';
