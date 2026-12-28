// The lock exists in the web build, which is how the app is installed. A native build would use
// the system's own prompt.
import type { LockBody } from '../lib/lock';

export async function lockPossible(): Promise<boolean> {
  return false;
}

export async function makeKey(_challenge: string, _device: string, _name: string): Promise<LockBody | null> {
  return null;
}

export async function recognise(_challenge: string, _credential: string): Promise<LockBody | null> {
  return null;
}

const held = new Map<string, string>();

export const grants = {
  get: (key: string): string | null => held.get(key) ?? null,
  set(key: string, value: string | null) {
    if (value === null) held.delete(key);
    else held.set(key, value);
  },
};
