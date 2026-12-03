// Native alerts while the app is open: vibration only. Push while closed is a later task.
import { prefs } from './storage';

const KEY = 'hangar.ring';

export function alertOn(): boolean {
  return prefs.get(KEY) !== 'no';
}

export async function setAlert(on: boolean): Promise<boolean> {
  prefs.set(KEY, on ? 'yes' : 'no');
  return on;
}

/** Whether the system refused notifications, which only the web build asks for. */
export function alertBlocked(): boolean {
  return false;
}

export function beep(): void {}

export function notify(_title: string, _body: string): void {}

export function setBadge(_count: number): void {}
