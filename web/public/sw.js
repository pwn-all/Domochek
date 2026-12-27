// Makes the app open without waiting for the network. Live data and commands always go to the hub.
const CACHE = 'domochek-1'

self.addEventListener('install', (e) => e.waitUntil(caches.open(CACHE).then((c) => c.add('/')).then(() => self.skipWaiting())))
self.addEventListener('activate', (e) => e.waitUntil(self.clients.claim()))

self.addEventListener('fetch', (e) => {
  const url = new URL(e.request.url)
  if (e.request.method !== 'GET' || url.origin !== location.origin || url.pathname.startsWith('/api/') || url.pathname === '/ca.crt') return
  if (url.pathname.startsWith('/assets/')) {
    // Names contain a content hash, so a cached copy is always right.
    e.respondWith(caches.match(e.request).then((hit) => hit ?? fetchAndKeep(e.request)))
  } else {
    // Pages and icons: fresh when the hub answers, the last known copy when it does not.
    const key = e.request.mode === 'navigate' ? '/' : e.request
    e.respondWith(fetchAndKeep(e.request, key).catch(async () => (await caches.match(key)) ?? Response.error()))
  }
})

async function fetchAndKeep(request, key = request) {
  const res = await fetch(request)
  // A full or broken cache must not spoil an answer that has arrived.
  if (res.ok) await keep(key, res.clone()).catch(() => {})
  return res
}

async function keep(key, res) {
  const cache = await caches.open(CACHE)
  await cache.put(key, res)
  // A new page means a new build: drop bundles it no longer mentions once they pile up.
  if (key === '/') {
    const old = (await cache.keys()).filter((r) => new URL(r.url).pathname.startsWith('/assets/'))
    if (old.length > 80) await Promise.all(old.slice(0, old.length - 40).map((r) => cache.delete(r)))
  }
}

self.addEventListener('notificationclick', (e) => {
  e.notification.close()
  const device = e.notification.data
  e.waitUntil(self.clients.matchAll({ type: 'window' }).then((all) => {
    if (!all[0]) return self.clients.openWindow(device ? '/?visit=' + encodeURIComponent(device) : '/?notices')
    all[0].postMessage(device ? { visit: device } : { notices: true })
    return all[0].focus()
  }))
})
