// Reading what the desktop hands the phone: the QR link `https://<base>/#pair=<code>`, the
// legacy link `https://<base>/?t=<token>`, or a base URL typed by hand.
//
// Parsed with a regex rather than `URL`, because React Native's `URL` does not implement
// `hash`, `origin` or `searchParams` on every platform.

export type PairLink =
  | { kind: 'pair'; base: string; code: string }
  | { kind: 'token'; base: string; token: string };

const LINK = /^(https?):\/\/([^/?#\s]+)([^?#\s]*)(\?[^#\s]*)?(#\S*)?$/i;

function param(part: string | undefined, name: string): string | null {
  if (!part) return null;
  for (const pair of part.replace(/^[?#]/, '').split('&')) {
    const at = pair.indexOf('=');
    if (at < 0) continue;
    if (pair.slice(0, at) === name) {
      const value = pair.slice(at + 1);
      try {
        return decodeURIComponent(value.replace(/\+/g, ' '));
      } catch {
        return value;
      }
    }
  }
  return null;
}

/** The base of a link: scheme, host and any path prefix, with no trailing slash. */
function baseOf(scheme: string, host: string, path: string): string {
  const kept = path.replace(/\/index\.html$/i, '').replace(/\/+$/, '');
  return `${scheme.toLowerCase()}://${host}${kept}`;
}

/** What a scanned or opened link asks for, or null when it is not a Hangar link. */
export function parseLink(text: string): PairLink | null {
  const match = LINK.exec(text.trim());
  if (!match) return null;
  const [, scheme, host, path, query, hash] = match;
  const base = baseOf(scheme, host, path ?? '');
  const code = param(hash, 'pair');
  if (code && code.trim()) return { kind: 'pair', base, code: code.trim() };
  const token = param(query, 't') ?? param(hash, 't');
  if (token && token.trim()) return { kind: 'token', base, token: token.trim() };
  return null;
}

const PRIVATE_HOST = /^(localhost|127\.|10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.|\[?::1\]?)/i;

/**
 * A base URL typed by hand, cleaned up. Without a scheme, a local address gets `http` and
 * anything else `https`, which is what `tailscale serve` publishes.
 */
export function normalizeBase(input: string): string | null {
  let text = input.trim();
  if (!text) return null;
  if (!/^https?:\/\//i.test(text)) {
    text = (PRIVATE_HOST.test(text) ? 'http://' : 'https://') + text;
  }
  const match = LINK.exec(text);
  if (!match) return null;
  const [, scheme, host, path] = match;
  return baseOf(scheme, host, path ?? '');
}

/** A pairing code as typed: spaces and dashes a person adds for reading are dropped. */
export function normalizeCode(input: string): string {
  return input.replace(/[\s-]+/g, '');
}

/** A stable id for a server record, from its base URL. */
export function serverId(base: string): string {
  return base
    .toLowerCase()
    .replace(/^https?:\/\//, '')
    .replace(/[^a-z0-9]+/g, '_')
    .replace(/^_+|_+$/g, '')
    .slice(0, 80);
}
