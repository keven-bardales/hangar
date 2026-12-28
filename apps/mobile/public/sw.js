// Hangar's service worker: what makes the page installable and lets it open with no network.
// It caches only the app itself. Answers from /api/ are never cached: they hold the agents'
// work and a token, and a stale list would show sessions as they were, not as they are.

const CACHE = 'hangar-shell-v2';
const ICONS = ['/manifest.json', '/icon-192.png', '/icon-512.png'];
/** Every bundle of the build, written by scripts/shell.mjs. */
const LIST = '/shell.json';
/** A new version replaces the page only this soon after it opened, before he does anything. */
const SWAP_MS = 4000;

self.addEventListener('install', (event) => {
  event.waitUntil(
    caches.open(CACHE).then(async (cache) => {
      await cache.addAll(ICONS);
      await keepVersion(cache, await fresh('/'));
    }),
  );
  self.skipWaiting();
});

self.addEventListener('activate', (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((keys) => Promise.all(keys.filter((key) => key !== CACHE).map((key) => caches.delete(key))))
      .then(() => self.clients.claim()),
  );
});

async function fresh(path) {
  const response = await fetch(path, { cache: 'no-cache', signal: AbortSignal.timeout(20000) });
  if (!response.ok) throw new Error(path + ' ' + response.status);
  return response;
}

const listIn = async (response) => (response ? response.json().catch(() => []) : []);

/**
 * Keeps `page` and every bundle it needs, the page last: the one kept always opens whole. The
 * bundles of the version before stay too, since a page still open may ask for one of them.
 */
async function keepVersion(cache, page) {
  // A build exported without its list still opens; its bundles are then kept as the page names them.
  const list = await fresh(LIST).catch((e) => {
    if (String(e).includes('404')) return new Response('[]');
    throw e;
  });
  const before = await listIn(await cache.match(LIST));
  // The page's own scripts count even when the list is another build's: one that is missing
  // stops here, and the version already kept stays.
  const named = (await page.clone().text()).matchAll(/src="(\/_expo\/static\/[^"]+)"/g);
  const needed = [...new Set([...(await list.clone().json()), ...Array.from(named, (m) => m[1])])];
  await Promise.all(
    needed.map(async (path) => {
      if (!(await cache.match(path))) await cache.put(path, await fresh(path));
    }),
  );
  await cache.put(LIST, list);
  await cache.put('/', page);
  const kept = new Set([...needed, ...before, ...ICONS, LIST, '/']);
  const old = (await cache.keys()).filter((request) => !kept.has(new URL(request.url).pathname));
  await Promise.all(old.map((request) => cache.delete(request)));
}

/** Looks for a new version behind the page just opened from the phone. */
async function refresh(clientId, opened) {
  const cache = await caches.open(CACHE);
  const page = await fresh('/');
  const held = await cache.match('/');
  if (held && (await held.text()) === (await page.clone().text())) return;
  await keepVersion(cache, page);
  if (Date.now() - opened > SWAP_MS) return;
  const client = clientId && (await self.clients.get(clientId));
  if (client && 'navigate' in client) await client.navigate(client.url);
}

self.addEventListener('fetch', (event) => {
  const request = event.request;
  if (request.method !== 'GET') return;
  const url = new URL(request.url);
  if (url.origin !== self.location.origin || url.pathname.startsWith('/api/')) return;

  // Every address of the app is the same page. The copy on the phone opens at once, without
  // waiting for the VPN to wake up or for a computer that is asleep.
  if (request.mode === 'navigate') {
    const held = caches.match('/', { ignoreVary: true });
    event.respondWith(held.then((hit) => hit || fetch(request)));
    event.waitUntil(
      held.then((hit) => hit && refresh(event.resultingClientId, Date.now())).catch(() => {}),
    );
    return;
  }

  // Bundles have a hash in their name, so a cached one never goes stale.
  if (url.pathname.startsWith('/_expo/static/') || url.pathname.startsWith('/assets/')) {
    event.respondWith(caches.match(request, { ignoreVary: true }).then((hit) => hit || fetch(request)));
  }
});

// A notice from Hangar with the app closed. Safari draws the declarative ones by itself, and
// offers them as `event.notification`; the other browsers draw them here.
self.addEventListener('push', (event) => {
  if (event.notification) return;
  let said;
  try {
    said = event.data.json();
  } catch {
    return;
  }
  const notice = said.notification || {};
  const badge = Number(said.app_badge);
  event.waitUntil(
    Promise.all([
      self.registration.showNotification(notice.title || 'Hangar', {
        body: notice.body || '',
        tag: notice.tag,
        renotify: !!notice.tag,
        icon: '/icon-192.png',
        badge: '/icon-192.png',
        data: { open: notice.navigate },
      }),
      badge && self.navigator.setAppBadge ? self.navigator.setAppBadge(badge).catch(() => {}) : null,
    ]),
  );
});

// A tapped notice opens its session: in the app when it is open, or opening it.
self.addEventListener('notificationclick', (event) => {
  event.notification.close();
  const asked = (event.notification.data || {}).open;
  const url = new URL(asked || '/', self.location.origin);
  const path = url.origin === self.location.origin ? url.pathname : '/';
  event.waitUntil(
    self.clients.matchAll({ type: 'window', includeUncontrolled: true }).then((windows) => {
      const open = windows.find((w) => 'focus' in w);
      if (!open) return self.clients.openWindow(path);
      // Only a notice that names a place moves him; the others just bring the app forward.
      if (asked) open.postMessage({ open: path });
      return open.focus();
    }),
  );
});
