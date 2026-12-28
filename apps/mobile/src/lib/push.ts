/**
 * What stands between this phone and its notices: nothing, the permission he refused, the app
 * not being on the home screen, or a browser without them.
 */
export type PushPlace = 'ready' | 'blocked' | 'install' | 'none';

export function fromBase64Url(text: string): Uint8Array<ArrayBuffer> {
  const plain = atob(text.replace(/-/g, '+').replace(/_/g, '/'));
  const bytes = new Uint8Array(plain.length);
  for (let i = 0; i < plain.length; i++) bytes[i] = plain.charCodeAt(i);
  return bytes;
}

export function toBase64Url(buffer: ArrayBuffer): string {
  let plain = '';
  for (const byte of new Uint8Array(buffer)) plain += String.fromCharCode(byte);
  return btoa(plain).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

/** The body of `POST /api/push` that turns notices on for one subscription. */
export function subscriptionBody(
  subscription: { endpoint?: string; keys?: Record<string, string> },
  origin: string,
  all: boolean,
) {
  return {
    do: 'on' as const,
    endpoint: subscription.endpoint ?? '',
    p256dh: subscription.keys?.p256dh ?? '',
    auth: subscription.keys?.auth ?? '',
    origin,
    all,
  };
}
