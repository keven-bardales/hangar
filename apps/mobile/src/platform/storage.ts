// Native storage: tokens and the server list in the keychain (SecureStore), plain preferences
// such as drafts and the chosen chip in one JSON file, since SecureStore is meant for small
// values. The web build resolves `storage.web.ts` instead.
import { File, Paths } from 'expo-file-system';
import * as SecureStore from 'expo-secure-store';

import type { KeyValue } from '../lib/servers';

export const secure: KeyValue = {
  get: (key) => SecureStore.getItemAsync(key),
  set: (key, value) => SecureStore.setItemAsync(key, value),
  remove: (key) => SecureStore.deleteItemAsync(key),
};

const file = () => new File(Paths.document, 'hangar-prefs.json');
let cache: Record<string, string> = {};
let timer: ReturnType<typeof setTimeout> | null = null;

function flush() {
  timer = null;
  try {
    file().write(JSON.stringify(cache));
  } catch {
    // A preference that fails to persist is not worth interrupting anyone for.
  }
}

/** Preferences, read synchronously after `load` and written behind a short delay. */
export const prefs = {
  async load() {
    try {
      const found = file();
      if (found.exists) cache = JSON.parse(await found.text()) as Record<string, string>;
    } catch {
      cache = {};
    }
  },
  get(key: string): string | null {
    return cache[key] ?? null;
  },
  set(key: string, value: string | null) {
    if (value === null) delete cache[key];
    else cache[key] = value;
    if (!timer) timer = setTimeout(flush, 400);
  },
};
