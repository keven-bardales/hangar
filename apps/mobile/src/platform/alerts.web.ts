// Web alerts while the page runs: vibration where the browser has it, a short beep, a system
// notification when the page is in the background, and the installed app's badge.
import { pushOn } from './push';
import { prefs } from './storage';

const KEY = 'hangar.ring';

export function alertOn(): boolean {
  return prefs.get(KEY) !== 'no';
}

/** Turning alerts on asks for notification permission once. */
export async function setAlert(on: boolean): Promise<boolean> {
  prefs.set(KEY, on ? 'yes' : 'no');
  if (on && typeof Notification !== 'undefined' && Notification.permission === 'default') {
    try {
      await Notification.requestPermission();
    } catch {
      // Safari without a user gesture: the beep and vibration still work.
    }
  }
  return on;
}

export function alertBlocked(): boolean {
  return typeof Notification !== 'undefined' && Notification.permission === 'denied';
}

let audio: AudioContext | null = null;

export function beep(): void {
  try {
    const Context = window.AudioContext || (window as unknown as { webkitAudioContext: typeof AudioContext }).webkitAudioContext;
    if (!Context) return;
    audio = audio || new Context();
    const osc = audio.createOscillator();
    const gain = audio.createGain();
    osc.frequency.value = 880;
    gain.gain.setValueAtTime(0.08, audio.currentTime);
    gain.gain.exponentialRampToValueAtTime(0.0001, audio.currentTime + 0.25);
    osc.connect(gain).connect(audio.destination);
    osc.start();
    osc.stop(audio.currentTime + 0.25);
  } catch {
    // A page that never had a user gesture cannot play sound; vibration still runs.
  }
}

export function notify(title: string, body: string): void {
  if (typeof Notification === 'undefined' || Notification.permission !== 'granted') return;
  if (typeof document !== 'undefined' && !document.hidden) return;
  // The computer sends the same notice whether the app is open or not.
  if (pushOn()) return;
  const options = { body, icon: '/icon-192.png', badge: '/icon-192.png', tag: title };
  const plain = () => {
    new Notification(title, options);
  };
  const workers = navigator.serviceWorker;
  if (!workers) {
    plain();
    return;
  }
  workers.getRegistration().then((worker) => {
    if (worker) void worker.showNotification(title, options);
    else plain();
  }, plain);
}

export function setBadge(count: number): void {
  const nav = navigator as Navigator & {
    setAppBadge?: (n: number) => Promise<void>;
    clearAppBadge?: () => Promise<void>;
  };
  try {
    if (count) void nav.setAppBadge?.(count);
    else void nav.clearAppBadge?.();
  } catch {
    // Not installed, or a browser without badges.
  }
}
