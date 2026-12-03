// Web storage: everything in localStorage, which is per origin and so per Hangar machine.
import type { KeyValue } from '../lib/servers';

function local(): Storage | null {
  try {
    return typeof localStorage === 'undefined' ? null : localStorage;
  } catch {
    return null;
  }
}

export const secure: KeyValue = {
  get: async (key) => local()?.getItem(key) ?? null,
  set: async (key, value) => {
    local()?.setItem(key, value);
  },
  remove: async (key) => {
    local()?.removeItem(key);
  },
};

export const prefs = {
  async load() {},
  get(key: string): string | null {
    return local()?.getItem(key) ?? null;
  },
  set(key: string, value: string | null) {
    try {
      if (value === null) local()?.removeItem(key);
      else local()?.setItem(key, value);
    } catch {
      // Private mode or a full quota: the preference is simply not kept.
    }
  },
};
