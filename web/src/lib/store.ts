import { create } from 'zustand'
import { setLang, getLang, strings } from '../i18n'
import { ApiError, get as fetchJson, post, put, type Automation, type Footage, type Notice, type Person, type ServerEvent, type Settings, type Status, type User } from './api'
import { told } from './format'
import { go } from './router'
import { phoneOf, sayHere, setPhoneKey } from './phone'
import { faceRooms } from './face'
import { assignRooms, same } from './geometry'
import { base, switches } from './device-ui'
import type { Candidate, Device, Home, Id, Placement, Transport, Value } from './types'

export interface Toast { id: number; text: string; tone: 'info' | 'error'; action?: { label: string; run: () => void } }

const t = strings({
  en: { unsaved: 'The hub does not have your last changes to the plan.', anyway: 'Sign out without them' },
  ru: { unsaved: 'Последние изменения плана не сохранены на хабе.', anyway: 'Выйти без них' },
})

interface InstallPrompt extends Event { prompt: () => Promise<unknown> }
interface State {
  status: Status | null
  /** `connecting` before the first snapshot; `offline` keeps showing the last known home. */
  link: 'connecting' | 'live' | 'offline'
  /** The hub answers, but the live connection has never come about. */
  stuck: boolean
  user: User | null
  rev: number
  home: Home | null
  devices: Record<Id, Device>
  settings: Settings | null
  people: Person[]
  automations: Automation[]
  /** What this person keeps on the home page; null until they change what comes with it. */
  widgets: string[] | null
  discovery: { session: string; found: Candidate[]; done: boolean; errors: string[] } | null
  unread: number
  /** The device a tapped message was about: the house goes there. */
  visit: Id | null
  /** The room that is open on the home page: what is said without a place is about it. */
  here: Id | null
  /** What cameras have noticed since this page was opened, newest first; `at` is when the photo came, by this device's clock. */
  seen: (Footage & { at: number; /** When the hub said something about it last. */ told: number })[]
  pluginsVersion: number
  toasts: Toast[]
  /** The hub was updated while this page was open. */
  outdated: boolean
  /** The browser offers to install this app; it says so once, right after the page is opened. */
  install: InstallPrompt | null
  /** My plan, refused because someone else saved theirs first. Kept until the person decides. */
  conflict: Home | null
}

export const useStore = create<State>(() => ({
  status: null, link: 'connecting', stuck: false, user: null, rev: 0, home: null, devices: {}, settings: null, people: [], automations: [], widgets: null,
  discovery: null, unread: 0, visit: null, here: null, seen: [], pluginsVersion: 0, toasts: [], outdated: false, install: null, conflict: null,
}))
const { setState: set, getState: get } = useStore

export function toast(text: string, tone: Toast['tone'] = 'info', action?: Toast['action']) {
  const id = Date.now() + Math.random()
  set((s) => ({ toasts: [...s.toasts.slice(-2), { id, text, tone, ...(action && { action }) }] }))
  setTimeout(() => dismissToast(id), action ? 8000 : 4500)
}
export const dismissToast = (id: number) => set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) }))
/** Runs something that talks to the hub; a failure becomes a toast and `undefined`. */
export async function attempt<T>(job: Promise<T>): Promise<T | undefined> {
  try {
    return await job
  } catch (e) {
    toast(e instanceof Error ? e.message : String(e), 'error')
    return undefined
  }
}

// ── Connection ──────────────────────────────────────────────────────────────

let socket: WebSocket | null = null
let retry = 0
let timer: ReturnType<typeof setTimeout> | undefined
/** The hub says something every 25 seconds. Who is silent for longer than this is gone, though nobody has closed the connection: its power was cut, or this phone was asleep. */
const SILENCE = 60_000
let heardAt = 0
let silence: ReturnType<typeof setTimeout> | undefined
function listen() {
  heardAt = Date.now()
  clearTimeout(silence)
  silence = setTimeout(renew, SILENCE)
}
function renew() {
  const ws = socket
  if (!ws) return
  socket = null
  ws.close()
  set((s) => (s.link === 'live' ? { link: 'offline' } : {}))
  retry = 0
  void reconnect()
}

export async function refreshStatus() {
  const status = await fetchJson<Status>('/status')
  const was = get().user
  // Somebody else has signed in on another page of this browser: what the one before had not saved is not theirs.
  if (was && status.user && was.id !== status.user.id) disconnect()
  set({ status, user: status.user })
  if (status.user) connect()
  return status
}

export function connect() {
  clearTimeout(timer)
  if (socket && socket.readyState <= WebSocket.OPEN) return
  const ws = new WebSocket(`${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/api/ws`)
  socket = ws
  listen()
  ws.onmessage = (m) => {
    if (socket !== ws) return
    listen()
    receive(JSON.parse(m.data as string) as ServerEvent)
  }
  ws.onclose = () => {
    if (socket !== ws) return
    socket = null
    set((s) => (s.link === 'connecting' ? { stuck: retry > 2 } : { link: 'offline' }))
    timer = setTimeout(reconnect, Math.min(15_000, 500 * 2 ** retry++))
  }
}
let trying = false
async function reconnect() {
  clearTimeout(timer)
  // Whoever comes back to the page asks at once, and the timer may just have done so.
  if (trying) return
  trying = true
  try {
    // Tells "the hub is away" apart from "this session has ended".
    if (!(await refreshStatus()).user) disconnect()
  } catch {
    timer = setTimeout(reconnect, Math.min(15_000, 500 * 2 ** retry++))
  } finally {
    trying = false
  }
}
function disconnect() {
  clearTimeout(timer)
  const ws = socket
  socket = null
  ws?.close()
  forgetEdits()
  untold = false
  elsewhere = echo = null
  set({ user: null, link: 'connecting', stuck: false, home: null, rev: 0, devices: {}, people: [], automations: [], widgets: null, settings: null, conflict: null, discovery: null, unread: 0, seen: [] })
}
/** `handOver`: whoever uses this browser next is somebody else. After a new password it is the same person. */
export async function signOut(handOver = true, anyway = false) {
  // Also what another page of this account, open or closed, has not got to the hub.
  if ((!(await homeSaved()) || drafts().length) && handOver && !anyway) return toast(t('unsaved'), 'error', { label: t('anyway'), run: () => void signOut(true, true) })
  // Only the hub can end a session: as long as it cannot be reached, nobody is signed out. 401: it has ended already.
  const gone = post('/logout').catch((e: unknown) => { if (!(e instanceof ApiError && e.status === 401)) throw e; return true })
  if (!(await attempt(gone))) return
  if (handOver) {
    setPhoneKey(null)
    // What the other pages of this account have not saved goes too.
    for (const key of drafts()) drop(key)
    for (const n of (await (await navigator.serviceWorker?.getRegistration())?.getNotifications()) ?? []) n.close()
  }
  disconnect()
  // A fresh page knows nothing of the last person, whatever is added to it one day.
  location.assign('/')
}
if (typeof window !== 'undefined') window.addEventListener('beforeinstallprompt', (e) => { e.preventDefault(); set({ install: e as InstallPrompt }) })
if (typeof document !== 'undefined')
  document.addEventListener('visibilitychange', () => {
    if (document.hidden) void saveHome()
    else if (get().user && socket && Date.now() - heardAt < SILENCE) void sayHere()
    else if (get().user && socket) renew()
    else if (get().user) (retry = 0), void reconnect()
  })

type Rung = Omit<Notice, 'read'>
/** Those whose photo is still to come. */
let waiting: Rung[] = []
/** A message of the phone or the computer, for a page nobody is looking at. */
function ring(e: Rung) {
  if (!('Notification' in window) || Notification.permission !== 'granted') return
  const { title, text, place } = told(e, get().devices, get().home)
  const about: NotificationOptions & { image?: string } = { body: [text, place].filter(Boolean).join(' · '), icon: '/icon-192.png', tag: String(e.id), data: e.deviceId, ...(e.footage && { image: `/api/footage/${e.footage}.jpg` }) }
  void navigator.serviceWorker?.ready.then((r) => r.showNotification(title, about))
}
/** Somebody has tapped it, see sw.js. */
if (typeof navigator !== 'undefined')
  navigator.serviceWorker?.addEventListener('message', (m) => {
    if (m.data?.notices) return go('/?notices')
    if (typeof m.data?.visit !== 'string') return
    set({ visit: m.data.visit })
    go('/')
  })

/** After an update the hub serves another page than the one that is open here. */
async function compare() {
  const own = typeof document === 'undefined' ? null : document.querySelector('script[type=module][src]')?.getAttribute('src')
  const page = own && (await fetch('/', { cache: 'no-store' }).then((r) => (r.ok ? r.text() : ''), () => ''))
  if (page && !page.includes(own)) set({ outdated: true })
}

function receive(e: ServerEvent) {
  switch (e.type) {
    case 'snapshot':
      retry = 0
      if (get().link === 'offline') void compare()
      phoneOf(e.user.id)
      void sayHere()
      if (e.settings.lang !== getLang()) setLang(e.settings.lang)
      for (const d of e.devices) heard(d.id, d.state, true)
      set({
        link: 'live', stuck: false, user: e.user, devices: Object.fromEntries(e.devices.map((d) => [d.id, d])),
        settings: e.settings, people: e.people, automations: e.automations, ...(!arranged && !untold && { widgets: e.widgets }),
        // Edits that are still on their way win over the snapshot; the hub refuses them if it has moved on.
        ...(!pending && !saving && { rev: e.home.rev, home: e.home.home && faceRooms(e.home.home) }),
      })
      if (saving) missed = e.home
      reached++
      if (untold) void saveWidgets(get().widgets!)
      // What was found while the connection was down is lost: let the person search again.
      if (get().conflict && same(get().conflict, get().home)) resolveConflict(false)
      if (get().discovery?.done === false) set({ discovery: { ...get().discovery!, done: true } })
      if (pending) scheduleSave()
      else if (!saving) restoreDraft()
      if (!e.user.guard) void fetchJson<Notice[]>('/notifications?limit=50').then((n) => set({ unread: n.filter((x) => !x.read).length }), () => {})
      break
    case 'device':
      heard(e.device.id, e.device.state, true)
      set((s) => ({ devices: { ...s.devices, [e.device.id]: e.device } }))
      break
    case 'device_removed':
      set((s) => {
        const { [e.id]: _, ...devices } = s.devices
        // What it saw went with it.
        return { devices, seen: s.seen.filter((f) => f.deviceId !== e.id) }
      })
      break
    case 'state':
      heard(e.deviceId, e.state)
      set((s) => {
        const d = s.devices[e.deviceId]
        if (!d) return {}
        // null: not known any more.
        const state = Object.fromEntries(Object.entries({ ...d.state, ...e.state }).filter(([, v]) => v !== null))
        return { devices: { ...s.devices, [d.id]: { ...d, online: e.online, lastSeen: e.ts || d.lastSeen, state } } }
      })
      break
    case 'home':
      if (saving) missed = e.home
      else if (!pending) take(e.home)
      break
    case 'settings':
      if (e.settings.lang !== getLang()) setLang(e.settings.lang)
      set({ settings: e.settings })
      break
    case 'candidate':
      set((s) =>
        s.discovery?.session === e.session
          ? { discovery: { ...s.discovery, found: [...s.discovery.found.filter((c) => c.key !== e.candidate.key), e.candidate] } }
          : {},
      )
      break
    case 'discovery_done':
      set((s) => (s.discovery?.session === e.session ? { discovery: { ...s.discovery, done: true, errors: e.errors } } : {}))
      break
    case 'notification': {
      const { title, text, place } = told(e, get().devices, get().home), body = [text, place].filter(Boolean).join(' · ')
      set((s) => ({ unread: s.unread + 1 }))
      toast(body ? `${title}. ${body}` : title, e.level === 'info' ? 'info' : 'error')
      if (document.hidden) ring(e), (waiting = [...waiting, e].filter((x) => x.footage).slice(-20))
      break
    }
    case 'widgets':
      // Arranged on another screen of this person. What this one is about to save is newer, unless the other one comes after it.
      if (arranged || untold) elsewhere = e.widgets
      // Ours comes back, and a card may be carried by now.
      else if (String(e.widgets) !== echo) set({ widgets: e.widgets })
      echo = null
      break
    case 'read':
      set({ unread: 0 })
      break
    case 'footage': {
      const f = e.footage
      set((s) => { const was = s.seen.find((x) => x.id === f.id); return { seen: [{ ...f, at: was?.photo ? was.at : Date.now(), told: Date.now() }, ...s.seen.filter((x) => x !== was)].slice(0, 100) } })
      // The photo comes a moment after the message it belongs to: the message is shown again with it.
      if (f.photo) waiting.filter((x) => x.footage === f.id).forEach(ring), (waiting = waiting.filter((x) => x.footage !== f.id))
      break
    }
    case 'people':
      set({ people: e.people })
      break
    case 'automations':
      set({ automations: e.automations })
      break
    case 'plugins':
      set((s) => ({ pluginsVersion: s.pluginsVersion + 1 }))
      break
    case 'presence':
      break
  }
}

// ── Saving the plan ─────────────────────────────────────────────────────────

let pending = false
let saving = false
/** The plan somebody else has saved while ours was on its way. */
let missed: { rev: number; home: Home | null } | null = null
const take = (h: { rev: number; home: Home | null }) => { if (h.rev > get().rev) set({ rev: h.rev, home: h.home && faceRooms(h.home) }) }
let failures = 0
let saveTimer: ReturnType<typeof setTimeout> | undefined
/** Moves on when the account changes, so a late answer cannot touch the next one's plan. */
let epoch = 0

/** Unsaved edits also live in the browser: closing the page or a hub that is away does not lose them. Every page has an entry
 *  of its own, or two that are open would write over each other. 0.1.0 had one for all, without the last part. */
const account = () => `domochek-draft-${get().user?.id}`
const TAB = Math.random().toString(36).slice(2)
const drafts = () => {
  try {
    return Object.keys(localStorage).filter((k) => k === account() || k.startsWith(account() + '-'))
  } catch { /* blocked */ return [] }
}
const drop = (key: string) => { try { localStorage.removeItem(key) } catch { /* blocked */ } }
function keepDraft(draft: { rev: number; home: Home } | null) {
  const key = `${account()}-${TAB}`
  if (!draft) return drop(key)
  try {
    localStorage.setItem(key, JSON.stringify(draft))
  } catch { /* storage full or blocked: the plan is still sent to the hub */ }
}
/** What pages have left behind that were closed before this one was opened. The later ones look after themselves. */
let left: string[] | null = null
/** Brings unsaved plans back, one after the other: the next one waits until the person has decided about the last. */
function restoreDraft() {
  left ??= drafts()
  const own = `${account()}-${TAB}`
  while (!get().conflict) {
    const key = drafts().find((k) => k === own || left!.includes(k))
    if (!key) return
    let draft: { rev: number; home: Home } | null = null
    try {
      draft = JSON.parse(localStorage.getItem(key)!)
    } catch { /* unreadable: nothing to restore */ }
    drop(key)
    if (!draft || same(draft.home, get().home)) continue
    // From here on it is this page's.
    keepDraft(draft)
    return draft.rev === get().rev ? changeHome(draft.home) : set({ conflict: draft.home })
  }
}
function forgetEdits() {
  clearTimeout(saveTimer)
  epoch++
  pending = saving = false
  missed = left = null
  failures = 0
}

/** Shows the change at once and saves it a moment later, so a drag is one request. */
export function changeHome(next: Home) {
  // From anybody else the hub refuses it, and the page would try again for ever.
  if (!get().user?.admin) return
  const home = assignRooms(faceRooms(next))
  set({ home })
  pending = true
  keepDraft({ rev: get().rev, home })
  scheduleSave()
}
/** Changes the place of a device on the plan. */
export function updatePlacements(device: Id, to: Partial<Placement>) {
  const { home } = get()
  if (home?.levels.some((l) => l.placements.some((p) => p.deviceId === device)))
    changeHome({ ...home, levels: home.levels.map((l) => ({ ...l, placements: l.placements.map((p) => (p.deviceId === device ? { ...p, ...to } : p)) })) })
}
function scheduleSave(wait = 500) {
  clearTimeout(saveTimer)
  saveTimer = setTimeout(() => void saveHome(), wait)
}
/** Settles a conflict: `mine` goes over what the hub has, otherwise mine is dropped. */
export function resolveConflict(mine: boolean) {
  const { conflict } = get()
  set({ conflict: null })
  keepDraft(null)
  if (mine && conflict) changeHome(conflict)
  else restoreDraft()
}
export async function saveHome(): Promise<void> {
  const { home, rev } = get()
  if (!pending || saving || !home) return
  clearTimeout(saveTimer)
  const mine = epoch
  pending = false
  saving = true
  try {
    const r = await put<{ rev: number }>('/home', { rev, home })
    if (mine !== epoch) return
    saving = false
    failures = 0
    set({ rev: r.rev })
    keepDraft(pending ? { rev: r.rev, home: get().home! } : null)
    // With edits of our own on top of it the hub will ask whose plan is to stay.
    if (pending) scheduleSave()
    else if (missed) take(missed)
    missed = null
    if (!pending) restoreDraft()
  } catch (e) {
    if (mine !== epoch) return
    saving = false
    if (e instanceof ApiError && e.status === 409) {
      pending = false
      failures = 0
      // Show what the other person saved; reconnecting brings a fresh snapshot. Nothing can be decided before that.
      set({ conflict: get().home, link: 'offline' })
      const ws = socket
      socket = null
      ws?.close()
      connect()
      return
    }
    // A refused plan is not sent again until it changes; everything else is retried, ever more slowly.
    const refused = e instanceof ApiError && e.status >= 400 && e.status < 500
    if (!refused) {
      pending = true
      scheduleSave(Math.min(30_000, 1000 * 2 ** failures))
    }
    if (refused || failures === 0) toast(e instanceof Error ? e.message : String(e), 'error')
    failures++
  }
}
/** Saves what is left to save and tells whether the hub now has this very plan. */
export async function homeSaved(): Promise<boolean> {
  await saveHome()
  // Something may have been changed while the first part was on its way.
  while (saving || (pending && !failures && !get().conflict)) await (saving ? new Promise((r) => setTimeout(r, 50)) : saveHome())
  return !pending && failures === 0 && !get().conflict
}

// ── Finding devices ─────────────────────────────────────────────────────────

/** Results arrive in `discovery` as they are found; the promise resolves when the search is over. */
export async function search(transport: Transport, kind?: string): Promise<{ session: string; found: Candidate[]; errors: string[] }> {
  const session = `s${Date.now().toString(36)}${Math.random().toString(36).slice(2, 12)}`
  set({ discovery: { session, found: [], done: false, errors: [] } })
  try {
    await post('/discovery', { session, transport, kind })
  } catch (e) {
    if (get().discovery?.session === session) set({ discovery: { session, found: [], done: true, errors: [(e as Error).message] } })
  }
  return new Promise((resolve) => {
    const check = () => {
      const d = get().discovery
      // Replaced by a newer search, or finished.
      if (d?.session === session && !d.done) return
      stop()
      resolve({ session, found: d?.session === session ? d.found : [], errors: d?.session === session ? d.errors : [] })
    }
    const stop = useStore.subscribe(check)
    check()
  })
}

// ── Devices ─────────────────────────────────────────────────────────────────

/** Wishes that the device has not confirmed: the last one, how many are on their way to it, what it has really said and how often, and the
 *  latest that it has taken since then without a word. `lost`: the last one was refused. */
const commands = new Map<string, { turn: number; open: number; wish: Value; sure: Value; said: number; taken?: { turn: number; v: Value } | undefined; lost: boolean; timer?: ReturnType<typeof setTimeout> }>()
/** A device that has not done what it was told says nothing new, so the hub does not either. Clouds are asked once a minute. */
const PATIENCE = 75_000

/** What the hub says about a device is sure. `all`: what is not in it, is not known. */
function heard(id: Id, state: Record<string, Value>, all = false) {
  for (const [key, c] of commands) {
    const cap = key.slice(id.length + 1)
    if (!key.startsWith(id + ' ') || !(all || cap in state)) continue
    c.sure = state[cap] ?? null
    c.said++
    c.taken = undefined
    if (!c.open) clearTimeout(c.timer), commands.delete(key)
  }
}

/** What a door says of itself. It is never taken for done before the door has said so: somebody may go to bed because of it. */
const isDoor = (id: Id, capability: string) => base(capability) === 'lock' || (get().devices[id]?.kind === 'gate' && base(capability) === 'position')

/** The control answers under the finger; if the device refuses or keeps silent, it springs back to what was sure before. False when it was refused. */
export async function command(id: Id, capability: string, value: Value): Promise<boolean> {
  if (isDoor(id, capability)) return !!(await attempt(post(`/devices/${id}/command`, { capability, value })))
  const now = () => get().devices[id]?.state[capability] ?? null
  const key = `${id} ${capability}`, all = commands.get(key) ?? { turn: 0, open: 0, wish: value, sure: now(), said: 0, lost: false }, turn = ++all.turn, said = all.said
  clearTimeout(all.timer)
  all.open++
  all.wish = value
  all.lost = false
  commands.set(key, all)
  const apply = (v: Value) => set((s) => {
    const d = s.devices[id]
    if (!d) return {}
    const { [capability]: _, ...state } = d.state
    return { devices: { ...s.devices, [id]: { ...d, state: v === null ? state : { ...state, [capability]: v } } } }
  })
  // Only in place of what was wished last: a report from the device stays.
  const back = (v: Value) => {
    const stays = now() !== all.wish
    all.wish = v
    if (!stays) apply(v)
  }
  apply(value)
  try {
    await post(`/devices/${id}/command`, { capability, value })
    if (all.said === said && turn > (all.taken?.turn ?? 0)) all.taken = { turn, v: value }
  } catch (e) {
    if (all.turn === turn) all.lost = true
    toast(e instanceof Error ? e.message : String(e), 'error')
  }
  // The answers may come in any order: a wish before the refused one counts, even when it is granted later.
  if (all.lost) back(all.taken ? all.taken.v : all.sure)
  const done = !all.lost
  if (--all.open) return done
  if (now() === all.wish && all.sure !== all.wish) all.timer = setTimeout(() => (back(all.sure), commands.delete(key)), PATIENCE)
  else commands.delete(key)
  return done
}

/** All its outlets at once. */
export const turn = (d: Device, on: boolean) => switches(d).forEach((c) => d.state[c.id] !== on && void command(d.id, c.id, on))

/** Sends only what changes, so two people editing different settings do not undo each other. */
let arranged = 0, arranging: Promise<unknown> = Promise.resolve()
/** What the hub could not be told: it hears of it when it is back. */
let untold = false
/** The last arrangement that the hub has told while this one was being saved. */
let elsewhere: string[] | null = null
/** What this screen has saved and the hub has not told yet. */
let echo: string | null = null
/** How often the hub has been reached. */
let reached = 0
export async function saveWidgets(widgets: string[]) {
  set({ widgets })
  if (!arranged) elsewhere = null
  arranged++
  const then = reached
  // One after the other: the older one may not come last.
  arranging = arranging.then(() => (arranged > 1 && get().widgets !== widgets ? null : attempt(put('/widgets', widgets).then(() => (untold = false), (e: unknown) => { untold = !(e instanceof ApiError && e.status >= 400 && e.status < 500); throw e }))))
  await arranging
  // It failed on the old connection after the new one had come: nothing else would tell the hub.
  if (--arranged || untold) return void (untold && !arranged && reached > then && saveWidgets(get().widgets!))
  // Our own comes back as well, and may not undo what is being dragged meanwhile.
  if (!elsewhere) echo = String(widgets)
  else if (String(elsewhere) !== String(widgets)) set({ widgets: elsewhere })
  elsewhere = null
}

export const saveSettings = (patch: Partial<Settings>) => attempt(put('/settings', patch))
