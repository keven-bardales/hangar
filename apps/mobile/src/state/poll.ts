import { useFocusEffect } from 'expo-router';
import { useCallback, useEffect, useRef } from 'react';
import { AppState } from 'react-native';

/**
 * Runs `tick` now and again after each `delay()` while the screen is focused and the app is in
 * front. The next tick waits for the last one, so a slow network never stacks requests.
 */
export function usePoll(tick: () => Promise<void>, delay: () => number) {
  const tickRef = useRef(tick);
  const delayRef = useRef(delay);
  useEffect(() => {
    tickRef.current = tick;
    delayRef.current = delay;
  });

  useFocusEffect(
    useCallback(() => {
      let stopped = false;
      let timer: ReturnType<typeof setTimeout> | null = null;
      let active = AppState.currentState !== 'background';
      let inFlight = false;
      const run = async () => {
        if (stopped) return;
        inFlight = true;
        if (active) {
          try {
            await tickRef.current();
          } catch {
            // Each screen shows its own errors; the loop keeps going.
          }
        }
        inFlight = false;
        if (!stopped) timer = setTimeout(run, delayRef.current());
      };
      void run();
      const sub = AppState.addEventListener('change', (next) => {
        const now = next === 'active';
        if (now && !active) {
          active = true;
          if (!inFlight) {
            if (timer) clearTimeout(timer);
            void run();
          }
        } else {
          active = now;
        }
      });
      return () => {
        stopped = true;
        if (timer) clearTimeout(timer);
        sub.remove();
      };
    }, []),
  );
}
