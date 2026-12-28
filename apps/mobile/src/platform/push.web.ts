// Notices with the app closed: the browser's push subscription, handed to Hangar.
import type { Client } from '../lib/api';
import { fromBase64Url, subscriptionBody, type PushPlace } from '../lib/push';
import { prefs } from './storage';

const KEY = 'hangar.push';

/** Whether this phone asked for them, as remembered here. */
export function pushOn(): boolean {
  return prefs.get(KEY) !== null;
}

export function pushAll(): boolean {
  return prefs.get(KEY) === 'all';
}

/** What stands between this browser and a notice, if anything. */
export function pushPlace(): PushPlace {
  const phone = /iPhone|iPad/.test(navigator.userAgent);
  const installed =
    (navigator as { standalone?: boolean }).standalone || window.matchMedia?.('(display-mode: standalone)').matches;
  if (!('serviceWorker' in navigator) || !('PushManager' in window) || typeof Notification === 'undefined') {
    // Safari on a phone only has them in an app added to the home screen.
    return phone && !installed ? 'install' : 'none';
  }
  return Notification.permission === 'denied' ? 'blocked' : 'ready';
}

async function subscription(key: string): Promise<PushSubscription> {
  const worker = await navigator.serviceWorker.getRegistration();
  if (!worker) throw new Error('no service worker');
  const wanted = fromBase64Url(key);
  const held = await worker.pushManager.getSubscription();
  if (held) {
    const used = new Uint8Array(held.options.applicationServerKey ?? new ArrayBuffer(0));
    if (used.length === wanted.length && used.every((byte, i) => byte === wanted[i])) return held;
    // Another Hangar's key: its notices would never verify.
    await held.unsubscribe();
  }
  return worker.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: wanted });
}

/** Turns them on, or changes which ones. Call it from a tap: Safari asks permission only then. */
export async function setPush(client: Client, on: boolean, all: boolean): Promise<void> {
  if (!on) {
    prefs.set(KEY, null);
    const worker = await navigator.serviceWorker.getRegistration();
    const held = await worker?.pushManager.getSubscription();
    if (!held) return;
    await client.push({ do: 'off', endpoint: held.endpoint });
    await held.unsubscribe();
    return;
  }
  if (Notification.permission !== 'granted' && (await Notification.requestPermission()) !== 'granted') {
    throw new Error('denied');
  }
  const { key } = await client.pushState('');
  const held = await subscription(key);
  await client.push(subscriptionBody(held.toJSON(), window.location.origin, all));
  prefs.set(KEY, all ? 'all' : 'needs');
}

/** Hands the subscription over again when Hangar does not have it: browsers change it alone. */
export async function keepPush(client: Client): Promise<void> {
  if (!pushOn() || pushPlace() !== 'ready' || Notification.permission !== 'granted') return;
  const { key } = await client.pushState('');
  const held = await subscription(key);
  const known = await client.pushState(held.endpoint);
  if (!known.on) await client.push(subscriptionBody(held.toJSON(), window.location.origin, pushAll()));
}

export async function testPush(client: Client): Promise<void> {
  const worker = await navigator.serviceWorker.getRegistration();
  const held = await worker?.pushManager.getSubscription();
  await client.push({ do: 'test', endpoint: held?.endpoint ?? '' });
}

/** Calls `open` with the path of a notice tapped while the app was already open. */
export function onNoticeTapped(open: (path: string) => void): () => void {
  const workers = navigator.serviceWorker;
  if (!workers) return () => {};
  const listen = (event: MessageEvent) => {
    const path = (event.data as { open?: unknown } | null)?.open;
    if (typeof path === 'string' && /^\/(session\/[\w-]+)?$/.test(path)) open(path);
  };
  workers.addEventListener('message', listen);
  return () => workers.removeEventListener('message', listen);
}
