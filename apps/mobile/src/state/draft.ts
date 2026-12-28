// The message he is writing in each session. It lives outside the screens, so a keystroke draws
// only the message box, and other tabs can start a message for him.
import { useSyncExternalStore } from 'react';

import { prefs } from '../platform/storage';

const SAVE_MS = 400;
const drafts = new Map<string, string>();
const watching = new Set<() => void>();
const saving = new Map<string, ReturnType<typeof setTimeout>>();
const keyOf = (id: string) => 'hangar.draft.' + id;

export function draftOf(id: string): string {
  let found = drafts.get(id);
  if (found === undefined) {
    found = prefs.get(keyOf(id)) ?? '';
    drafts.set(id, found);
  }
  return found;
}

function save(id: string) {
  clearTimeout(saving.get(id));
  saving.delete(id);
  prefs.set(keyOf(id), drafts.get(id) || null);
}

export function setDraft(id: string, text: string) {
  drafts.set(id, text);
  clearTimeout(saving.get(id));
  // Sent or erased, it must not come back if the app closes now.
  if (text) saving.set(id, setTimeout(() => save(id), SAVE_MS));
  else save(id);
  for (const tell of watching) tell();
}

/** Writes what is still waiting: a phone may never wake a page it put to sleep. */
export function saveDrafts() {
  for (const id of [...saving.keys()]) save(id);
}

const watch = (tell: () => void) => {
  watching.add(tell);
  return () => {
    watching.delete(tell);
  };
};

export function useDraft(id: string): string {
  return useSyncExternalStore(watch, () => draftOf(id), () => '');
}
