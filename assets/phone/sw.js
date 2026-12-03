// What makes the page installable on the phone, and nothing more.
//
// The data is never cached: a conversation read from a cache would be a lie about what the agent
// is doing. Only the shell is kept, and only so the app opens when the laptop is unreachable.

const SHELL = "hangar-shell-v2";
const KEEP = ["/", "/icon.svg", "/manifest.webmanifest"];

self.addEventListener("install", (event) => {
  event.waitUntil(caches.open(SHELL).then((cache) => cache.addAll(KEEP)));
  self.skipWaiting();
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    caches.keys().then((names) =>
      Promise.all(names.filter((name) => name !== SHELL).map((name) => caches.delete(name)))
    )
  );
  self.clients.claim();
});

self.addEventListener("fetch", (event) => {
  const url = new URL(event.request.url);
  if (event.request.method !== "GET" || url.pathname.startsWith("/api/")) return;
  // Network first, so a new version of Hangar ships a new page; the cache is the fallback.
  event.respondWith(
    fetch(event.request)
      .then((response) => {
        const copy = response.clone();
        caches.open(SHELL).then((cache) => cache.put(event.request, copy));
        return response;
      })
      .catch(() => caches.match(event.request).then((hit) => hit || caches.match("/")))
  );
});

// A tap on a notice opens the session it is about, reusing the window when one is open.
self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  const id = event.notification.data && event.notification.data.id;
  const target = id ? "/#s=" + id : "/";
  event.waitUntil(
    self.clients.matchAll({ type: "window", includeUncontrolled: true }).then((windows) => {
      for (const window of windows) {
        if (window.url.includes(self.registration.scope)) {
          window.navigate ? window.navigate(target) : null;
          return window.focus();
        }
      }
      return self.clients.openWindow(target);
    })
  );
});
