import { beforeEach, expect, it, vi } from 'vitest'
import type { Home } from './types'

const memory = new Map<string, string>()
vi.stubGlobal('localStorage', { getItem: (k: string) => memory.get(k) ?? null, setItem: (k: string, v: string) => memory.set(k, v), removeItem: (k: string) => memory.delete(k) })
vi.stubGlobal('location', { protocol: 'http:', host: 'hub' })
class Socket {
  static OPEN = 1
  static last: Socket
  readyState = 1
  onmessage?: (m: { data: string }) => void
  onclose?: () => void
  constructor() { Socket.last = this }
  close() { this.readyState = 3; this.onclose?.() }
}
vi.stubGlobal('WebSocket', Socket)

const plan = (name: string) => ({ name, levels: [] }) as unknown as Home
const user = { id: 'u', name: 'U', admin: true, guard: false }
let hub: { rev: number; home: Home }
let fail: number | null
let hold: Promise<void> | null
const answer = (status: number, body: unknown) => new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } })
vi.stubGlobal('fetch', async (path: string, o: { method: string; body?: string }) => {
  if (path !== '/api/home') return answer(200, path === '/api/status' ? { user } : [])
  const b = JSON.parse(o.body!) as { rev: number; home: Home }
  await hold
  if (fail) return answer(fail, { error: 'broken' })
  if (b.rev !== hub.rev) return answer(409, { error: 'changed' })
  hub = { rev: hub.rev + 1, home: b.home }
  return answer(200, { rev: hub.rev })
})
const snapshot = () => Socket.last.onmessage!({ data: JSON.stringify({ type: 'snapshot', user, home: hub, devices: [], settings: { lang: 'en' }, people: [], automations: [] }) })

let store: typeof import('./store')
beforeEach(async () => {
  vi.useFakeTimers()
  vi.resetModules()
  memory.clear()
  hub = { rev: 1, home: plan('start') }
  fail = hold = null
  await open()
})
/** A page load. */
async function open() {
  vi.resetModules()
  store = await import('./store')
  store.connect()
  snapshot()
}
const name = () => store.useStore.getState().home?.name
const settle = (ms = 600) => vi.advanceTimersByTimeAsync(ms)

it('a reconnect during a save does not bring the old plan back', async () => {
  let release = () => {}
  hold = new Promise((r) => { release = r })
  store.changeHome(plan('mine'))
  await settle()
  snapshot()
  expect(name()).toBe('mine')
  release()
  await settle()
  store.changeHome({ ...store.useStore.getState().home!, name: 'mine 2' })
  await settle()
  expect(hub).toMatchObject({ rev: 3, home: { name: 'mine 2' } })
})

it('keeps a refused plan until the person decides, also over a reload', async () => {
  store.changeHome(plan('mine'))
  hub = { rev: 2, home: plan('theirs') }
  await settle()
  await open()
  expect(name()).toBe('theirs')
  expect(store.useStore.getState().conflict?.name).toBe('mine')
  store.resolveConflict(true)
  await settle()
  expect(hub.home.name).toBe('mine')
  expect(memory.size).toBe(0)
})

it('an edit survives closing the page at once and a hub that is broken for a while', async () => {
  store.changeHome(plan('quick'))
  await open()
  expect(name()).toBe('quick')
  fail = 500
  await settle(5000)
  expect(hub.rev).toBe(1)
  fail = null
  await settle(30_000)
  expect(hub.home.name).toBe('quick')
})

it('a lost answer is not a conflict with oneself', async () => {
  store.changeHome(plan('mine'))
  hub = { rev: 2, home: plan('mine') }
  await settle()
  snapshot()
  expect(store.useStore.getState().conflict).toBeNull()
  expect(name()).toBe('mine')
})

it('says so when the hub was updated while the page was open', async () => {
  vi.stubGlobal('document', { hidden: false, addEventListener: () => {}, querySelector: () => ({ getAttribute: () => '/assets/index-old.js' }) })
  const online = globalThis.fetch
  let page = '<script type="module" src="/assets/index-old.js">'
  vi.stubGlobal('fetch', async (path: string, o: { method: string }) => (path === '/' ? new Response(page) : online(path, o)))
  const again = async () => { Socket.last.close(); await settle(20_000); snapshot(); await settle() }
  await again()
  expect(store.useStore.getState().outdated).toBe(false)
  page = page.replace('old', 'new')
  await again()
  expect(store.useStore.getState().outdated).toBe(true)
  vi.stubGlobal('fetch', online)
  vi.stubGlobal('document', undefined)
})
