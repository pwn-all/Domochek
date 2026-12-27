import { beforeEach, expect, it, vi } from 'vitest'
import type { Home } from './types'

// Its own keys are the entries, as in a browser.
const memory: Record<string, string> = Object.create({ getItem: (k: string) => memory[k] ?? null, setItem: (k: string, v: string) => { memory[k] = v }, removeItem: (k: string) => { delete memory[k] } })
const plans = () => Object.keys(memory).filter((k) => k.startsWith('domochek-draft-u'))
vi.stubGlobal('localStorage', memory)
vi.stubGlobal('location', { protocol: 'http:', host: 'hub', assign: () => {} })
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
  Object.keys(memory).forEach((k) => delete memory[k])
  hub = { rev: 1, home: plan('start') }
  fail = hold = null
  await open()
})
/** A page load; the last page is closed by then. */
async function open() {
  vi.clearAllTimers()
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
  expect(plans()).toEqual([])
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

it('each message gets the photo that comes after it', async () => {
  const here = globalThis.navigator, shown: string[] = [], tell = (e: object) => Socket.last.onmessage!({ data: JSON.stringify(e) })
  vi.stubGlobal('document', { hidden: true, addEventListener: () => {}, querySelector: () => null })
  vi.stubGlobal('window', { Notification: {} })
  vi.stubGlobal('Notification', { permission: 'granted' })
  vi.stubGlobal('navigator', { language: 'en', serviceWorker: { ready: Promise.resolve({ showNotification: (_: string, o: { tag: string }) => shown.push(o.tag) }) } })
  for (const id of [1, 2]) tell({ type: 'notification', id, t: 0, level: 'info', title: 'Seen', body: '', footage: id * 10, deviceId: null })
  for (const id of [10, 20, 10]) tell({ type: 'footage', footage: { id, deviceId: 'cam', t: 0, label: 'person', photo: true, clip: false } })
  await settle()
  expect(shown).toEqual(['1', '2', '1', '2'])
  for (const name of ['document', 'window', 'Notification']) vi.stubGlobal(name, undefined)
  vi.stubGlobal('navigator', here)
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

it('every page keeps what it has not saved, and it is brought back one plan after the other', async () => {
  store.changeHome(plan('first'))
  // As 0.1.0 kept it, one for all pages.
  memory['domochek-draft-u'] = JSON.stringify({ rev: 1, home: plan('second'), tab: 'older' })
  expect(plans()).toHaveLength(2)
  await open()
  await settle()
  expect(hub.home.name).toMatch(/first|second/)
  const rest = ['first', 'second'].find((x) => x !== hub.home.name)
  expect(store.useStore.getState().conflict?.name, 'the other one is asked about').toBe(rest)
  store.resolveConflict(true)
  await settle()
  expect(hub.home.name).toBe(rest)
  expect(plans()).toEqual([])
})

it('leaves the unsaved plan of another open page alone, but nothing at all for the next person', async () => {
  store.changeHome(plan('mine'))
  const other = JSON.stringify({ rev: 1, home: plan('other') })
  memory['domochek-draft-u-other'] = other
  memory['domochek-draft-u2'] = other
  await settle()
  expect(hub.home.name).toBe('mine')
  expect(memory['domochek-draft-u-other']).toBe(other)
  await store.signOut()
  expect(memory['domochek-draft-u-other'], 'somebody has to say that it may go').toBe(other)
  expect(store.useStore.getState().toasts.at(-1)?.action?.label).toBe('Sign out without them')
  await store.signOut(true, true)
  expect(Object.keys(memory).filter((k) => k.includes('draft'))).toEqual(['domochek-draft-u2'])
})

it('asks whose plan is to stay only when it knows the other one, so the answer counts', async () => {
  store.changeHome(plan('mine'))
  hub = { rev: 2, home: plan('theirs') }
  await settle()
  expect(store.useStore.getState()).toMatchObject({ link: 'offline', conflict: { name: 'mine' } })
  snapshot()
  expect(store.useStore.getState()).toMatchObject({ link: 'live', rev: 2, home: { name: 'theirs' } })
  store.resolveConflict(true)
  await settle()
  expect(hub).toMatchObject({ rev: 3, home: { name: 'mine' } })
})

it('what somebody else saves while ours is on its way is shown afterwards', async () => {
  let release = () => {}
  hold = new Promise((r) => { release = r })
  store.changeHome(plan('mine'))
  await settle()
  Socket.last.onmessage!({ data: JSON.stringify({ type: 'home', home: { rev: 3, home: plan('theirs') } }) })
  expect(name()).toBe('mine')
  release()
  await settle()
  expect([name(), store.useStore.getState().rev]).toEqual(['theirs', 3])
})

it('asks the hub once more for an edit made during the save', async () => {
  let release = () => {}
  hold = new Promise((r) => { release = r })
  store.changeHome(plan('one'))
  await settle()
  store.changeHome(plan('two'))
  const saved = store.homeSaved()
  release()
  await settle()
  expect(await saved).toBe(true)
  expect(hub.home.name).toBe('two')
})

it('a control springs back to what the device has said, not to another refused wish', async () => {
  const online = globalThis.fetch, answers: (() => void)[] = []
  vi.stubGlobal('fetch', (path: string, o: { method: string }) => (path.endsWith('/command') ? new Promise((r) => answers.push(() => r(answer(502, { error: 'no' })))) : online(path, o as RequestInit)))
  const level = () => store.useStore.getState().devices.d?.state.brightness
  store.useStore.setState({ devices: { d: { id: 'd', state: { brightness: 10 } } as never } })
  void store.command('d', 'brightness', 50)
  void store.command('d', 'brightness', 80)
  expect(level()).toBe(80)
  answers.forEach((a) => a())
  await settle()
  expect(level()).toBe(10)
  vi.stubGlobal('fetch', online)
})

const lamp = (state: Record<string, unknown>) => ({ id: 'd', state }) as never
const report = (state: Record<string, unknown>) => Socket.last.onmessage!({ data: JSON.stringify({ type: 'state', deviceId: 'd', state, online: true, ts: 1 }) })
const shown = () => store.useStore.getState().devices.d!.state

it('of several wishes the last one that was granted counts, whatever order the answers come in', async () => {
  const online = globalThis.fetch, answers: ((status: number) => void)[] = []
  vi.stubGlobal('fetch', (path: string, o: RequestInit) => (path.endsWith('/command') ? new Promise((r) => answers.push((status) => r(answer(status, {})))) : online(path, o)))
  const dim = (...to: number[]) => {
    answers.length = 0
    store.useStore.setState({ devices: { d: lamp({ brightness: 10 }) } })
    for (const v of to) void store.command('d', 'brightness', v)
  }
  const say = async (i: number, status: number) => { answers[i]!(status); await settle() }
  dim(50, 80)
  await say(0, 200)
  await say(1, 502)
  expect(shown().brightness).toBe(50)
  await settle(100_000)
  expect(shown().brightness, 'the lamp has never said so').toBe(10)
  dim(50, 80)
  await say(1, 502)
  expect(shown().brightness).toBe(10)
  await say(0, 200)
  expect(shown().brightness).toBe(50)
  await settle(100_000)
  dim(40, 50, 80)
  await say(1, 200)
  await say(0, 200)
  await say(2, 502)
  expect(shown().brightness).toBe(50)
  await settle(100_000)
  dim(50, 80)
  report({ brightness: 45 })
  await say(0, 200)
  await say(1, 502)
  expect(shown().brightness, 'its own word counts more').toBe(45)
  vi.stubGlobal('fetch', online)
})

it('a wish the device keeps silent about does not stay on the screen for ever', async () => {
  store.useStore.setState({ devices: { d: lamp({ on: false }) } })
  await store.command('d', 'on', true)
  await settle(60_000)
  expect(shown().on, 'a cloud may take its time').toBe(true)
  await settle(60_000)
  expect(shown().on).toBe(false)
  await store.command('d', 'on', true)
  report({ on: true })
  await settle(200_000)
  expect(shown().on, 'confirmed').toBe(true)
})

it('a refused wish gives way to the last report, also when that came with a new connection', async () => {
  const online = globalThis.fetch
  store.useStore.setState({ devices: { d: lamp({ brightness: 10 }) } })
  await store.command('d', 'brightness', 80)
  report({ brightness: 75 })
  vi.stubGlobal('fetch', async (path: string, o: RequestInit) => {
    if (!path.endsWith('/command')) return online(path, o)
    if (o.body!.toString().includes('on')) Socket.last.onmessage!({ data: JSON.stringify({ type: 'snapshot', user, home: hub, devices: [lamp({ on: true, brightness: 75 })], settings: { lang: 'en' }, people: [], automations: [] }) })
    return answer(502, { error: 'no' })
  })
  await store.command('d', 'brightness', 90)
  expect(shown().brightness).toBe(75)
  await store.command('d', 'color', '#fff')
  expect('color' in shown(), 'what was not known is not known again').toBe(false)
  await store.command('d', 'on', true)
  expect(shown().on, 'it did switch before the connection was lost').toBe(true)
  vi.stubGlobal('fetch', online)
})
