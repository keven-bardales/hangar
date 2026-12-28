import { useFocusEffect } from 'expo-router';
import { useCallback, useEffect, useRef } from 'react';
import { AppState } from 'react-native';

import { follow, type Follower, type FollowOptions } from '../lib/follow';

/**
 * Keeps `options` followed while `on` and the app is in front, and asks again at once when it
 * comes back: iOS freezes a web app in the background with its request half done. Returns a
 * function that asks now. `subject` starts it over when what is followed changes.
 */
export function startFollowing<T extends object>(options: FollowOptions<T>): { now: () => void; stop: () => void } {
  let follower: Follower | null = AppState.currentState === 'background' ? null : follow(options);
  const sub = AppState.addEventListener('change', (next) => {
    if (next === 'active') {
      if (follower) follower.restart();
      else follower = follow(options);
    } else if (next === 'background') {
      follower?.stop();
      follower = null;
    }
  });
  return {
    now: () => follower?.restart(),
    stop: () => {
      sub.remove();
      follower?.stop();
      follower = null;
    },
  };
}

/** `startFollowing` for a screen: only while it is the one on top. */
export function useFollow<T extends object>(subject: string, options: FollowOptions<T>): () => void {
  const latest = useRef(options);
  useEffect(() => {
    latest.current = options;
  });
  const running = useRef<{ now: () => void; stop: () => void } | null>(null);
  useFocusEffect(
    useCallback(() => {
      const started = startFollowing<T>({
        ask: (known, wait, signal) => latest.current.ask(known, wait, signal),
        changed: (reply) => latest.current.changed(reply),
        same: () => latest.current.same?.(),
        known: () => latest.current.known?.() ?? '',
        health: (failures, error) => latest.current.health?.(failures, error),
        pause: () => latest.current.pause(),
        breathMs: latest.current.breathMs,
        wholeEveryMs: latest.current.wholeEveryMs,
      });
      running.current = started;
      return () => {
        running.current = null;
        started.stop();
      };
      // eslint-disable-next-line react-hooks/exhaustive-deps
    }, [subject]),
  );
  return useCallback(() => running.current?.now(), []);
}
