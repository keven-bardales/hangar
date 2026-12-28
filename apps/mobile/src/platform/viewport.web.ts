// Safari on iPhone draws the keyboard over the page without making the page shorter, so what is
// at the bottom, the message box, ends up behind it. While the keyboard is up the app takes the
// height that is really visible, through the variable `public/index.html` sizes the page with.
import { useSyncExternalStore } from 'react';

/** The least a keyboard takes; less than this is a browser bar hiding or showing. */
const KEYBOARD_PX = 140;

let open = false;
let started = false;
const listeners = new Set<() => void>();

function typing(): boolean {
  const at = document.activeElement;
  return !!at && (at.tagName === 'TEXTAREA' || at.tagName === 'INPUT');
}

function measure() {
  const seen = window.visualViewport;
  if (!seen) return;
  const root = document.documentElement;
  const next = seen.scale < 1.05 && typing() && root.clientHeight - seen.height > KEYBOARD_PX;
  if (next) {
    root.style.setProperty('--app-height', Math.round(seen.height) + 'px');
    // Safari pushes the page up to show the box; it already fits.
    window.scrollTo(0, 0);
  } else {
    root.style.removeProperty('--app-height');
  }
  if (next === open) return;
  open = next;
  for (const tell of listeners) tell();
}

function subscribe(tell: () => void): () => void {
  if (!started) {
    started = true;
    window.visualViewport?.addEventListener('resize', measure);
    window.visualViewport?.addEventListener('scroll', measure);
  }
  listeners.add(tell);
  return () => listeners.delete(tell);
}

export function useKeyboardOpen(): boolean {
  return useSyncExternalStore(
    subscribe,
    () => open,
    () => false,
  );
}
