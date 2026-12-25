import { create } from 'zustand'
import { setLang, getLang, strings } from '../i18n'
import { ApiError, get as fetchJson, post, put, type Automation, type Footage, type Notice, type Person, type ServerEvent, type Settings, type Status, type User } from './api'
import { told } from './format'
import { go } from './router'
import { phoneOf, sayHere, setPhoneKey } from './phone'
import { faceRooms } from './face'
import { assignRooms, same } from './geometry'
import type { Candidate, Device, Home, Id, Placement, Transport, Value } from './types'

export interface Toast { id: number; text: string; tone: 'info' | 'error'; action?: { label: string; run: () => void } }

const t = strings({
  en: { unsaved: 'The hub does not have your last changes to the plan.', anyway: 'Sign out without them' },
  ru: { unsaved: 'Последние изменения плана не сохранены на хабе.', anyway: 'Выйти без них' },
})

interface State {
  status: Status | null
  /** `connecting` before the first snapshot; `offline` keeps showing the last known home. */
  link: 'connecting' | 'live' | 'offline'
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
  seen: (Footage & { at: number })[]
  pluginsVersion: number
  toasts: Toast[]
  /** The hub was updated while this page was open. */
  outdated: boolean
  /** My plan, refused because someone else saved theirs first. Kept until the person decides. */
  conflict: Home | null
}

export const useStore = create<State>(() => ({
  status: null, link: 'connecting', user: null, rev: 0, home: null, devices: {}, settings: null, people: [], automations: [], widgets: null,
  discovery: null, unread: 0, visit: null, here: null, seen: [], pluginsVersion: 0, toasts: [], outdated: false, conflict: null,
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

export async function refreshStatus() {
  const status = await fetchJson<Status>('/status')
  set({ status, user: status.user })
  if (status.user) connect()
  return status
}

export function connect() {
  clearTimeout(timer)
  if (socket && socket.readyState <= WebSocket.OPEN) return
  const ws = new WebSocket(`${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/api/ws`)
  socket = ws
  ws.onmessage = (m) => receive(JSON.parse(m.data as string) as ServerEvent)
  ws.onclose = () => {
    if (socket !== ws) return
    socket = null
    set((s) => ({ link: s.link === 'connecting' ? 'connecting' : 'offline' }))
    timer = setTimeout(reconnect, Math.min(15_000, 500 * 2 ** retry++))
  }
}
async function reconnect() {
  try {
    // Tells "the hub is away" apart from "this session has ended".
    if (!(await refreshStatus()).user) disconnect()
  } catch {
    timer = setTimeout(reconnect, Math.min(15_000, 500 * 2 ** retry++))
  }
}
function disconnect() {
  const ws = socket
  socket = null
  ws?.close()
  forgetEdits()
  set({ user: null, link: 'connecting', home: null, rev: 0, devices: {}, people: [], automations: [], widgets: null, settings: null, conflict: null, discovery: null, unread: 0, seen: [] })
}
/** `handOver`: whoever uses this browser next is somebody else. After a new password it is the same person. */
export async function signOut(handOver = true, anyway = false) {
  if (!(await homeSaved()) && handOver && !anyway) return toast(t('unsaved'), 'error', { label: t('anyway'), run: () => void signOut(true, true) })
  // Only the hub can end a session: as long as it cannot be reached, nobody is signed out. 401: it has ended already.
  const gone = post('/logout').catch((e: unknown) => { if (!(e instanceof ApiError && e.status === 401)) throw e; return true })
  if (!(await attempt(gone))) return
  if (handOver) {
    setPhoneKey(null)
    keepDraft(null)
    for (const n of (await (await navigator.serviceWorker?.getRegistration())?.getNotifications()) ?? []) n.close()
  }
  disconnect()
  // A fresh page knows nothing of the last person, whatever is added to it one day.
  location.assign('/')
}
if (typeof document !== 'undefined')
  document.addEventListener('visibilitychange', () => {
    if (document.hidden) void saveHome()
    else if (get().user && socket) void sayHere()
    else if (get().user) (retry = 0), void reconnect()
  })

type Rung = Omit<Notice, 'read'>
let lastNotice: Rung | null = null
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
      set({
        link: 'live', user: e.user, devices: Object.fromEntries(e.devices.map((d) => [d.id, d])),
        settings: e.settings, people: e.people, automations: e.automations, widgets: e.widgets,
        // Edits that are still on their way win over the snapshot; the hub refuses them if it has moved on.
        ...(!pending && !saving && { rev: e.home.rev, home: e.home.home && faceRooms(e.home.home) }),
      })
      // What was found while the connection was down is lost: let the person search again.
      if (get().conflict && same(get().conflict, get().home)) resolveConflict(false)
      if (get().discovery?.done === false) set({ discovery: { ...get().discovery!, done: true } })
      if (pending) scheduleSave()
      else if (!saving) restoreDraft()
      if (!e.user.guard) void fetchJson<Notice[]>('/notifications?limit=50').then((n) => set({ unread: n.filter((x) => !x.read).length }), () => {})
      break
    case 'device':
      set((s) => ({ devices: { ...s.devices, [e.device.id]: e.device } }))
      break
    case 'device_removed':
      set((s) => {
        const { [e.id]: _, ...devices } = s.devices
        return { devices }
      })
      break
    case 'state':
      set((s) => {
        const d = s.devices[e.deviceId]
        if (!d) return {}
        // null: not known any more.
        const state = Object.fromEntries(Object.entries({ ...d.state, ...e.state }).filter(([, v]) => v !== null))
        return { devices: { ...s.devices, [d.id]: { ...d, online: e.online, lastSeen: e.online ? e.ts : d.lastSeen, state } } }
      })
      break
    case 'home':
      if (!pending && !saving && e.home.rev > get().rev) set({ rev: e.home.rev, home: e.home.home && faceRooms(e.home.home) })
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
      if (document.hidden) ring((lastNotice = e))
      break
    }
    case 'footage': {
      const f = e.footage
      set((s) => { const was = s.seen.find((x) => x.id === f.id); return { seen: [{ ...f, at: was?.photo ? was.at : Date.now() }, ...s.seen.filter((x) => x !== was)].slice(0, 100) } })
      // The photo comes a moment after the message it belongs to: the message is shown again with it.
      if (f.photo && lastNotice?.footage === f.id) ring(lastNotice), (lastNotice = null)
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
let failures = 0
let saveTimer: ReturnType<typeof setTimeout> | undefined
/** Moves on when the account changes, so a late answer cannot touch the next one's plan. */
let epoch = 0

/** Unsaved edits also live in the browser: closing the page or a hub that is away does not lose them. */
const draftKey = () => `domochek-draft-${get().user?.id}`
function keepDraft(draft: { rev: number; home: Home } | null) {
  try {
    if (draft) localStorage.setItem(draftKey(), JSON.stringify(draft))
    else localStorage.removeItem(draftKey())
  } catch { /* storage full or blocked: the plan is still sent to the hub */ }
}
function restoreDraft() {
  let draft: { rev: number; home: Home } | null = null
  try {
    draft = JSON.parse(localStorage.getItem(draftKey()) ?? 'null')
  } catch { /* unreadable: nothing to restore */ }
  if (!draft || get().conflict) return
  if (draft.rev === get().rev) changeHome(draft.home)
  else if (!same(draft.home, get().home)) set({ conflict: draft.home })
  else keepDraft(null)
}
function forgetEdits() {
  clearTimeout(saveTimer)
  epoch++
  pending = saving = false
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
/** Changes or removes (empty list) the place of a device on the plan. */
export function updatePlacements(device: Id, f: (p: Placement) => Placement[]) {
  const { home } = get()
  if (home?.levels.some((l) => l.placements.some((p) => p.deviceId === device)))
    changeHome({ ...home, levels: home.levels.map((l) => ({ ...l, placements: l.placements.flatMap((p) => (p.deviceId === device ? f(p) : [p])) })) })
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
    if (pending) scheduleSave()
  } catch (e) {
    if (mine !== epoch) return
    saving = false
    if (e instanceof ApiError && e.status === 409) {
      pending = false
      set({ conflict: get().home })
      // Show what the other person saved; reconnecting brings a fresh snapshot.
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
  while (saving) await new Promise((r) => setTimeout(r, 50))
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
    set({ discovery: { session, found: [], done: true, errors: [(e as Error).message] } })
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

const commands = new Map<string, number>()

/** The control answers under the finger; if the device refuses, it springs back. */
export async function command(id: Id, capability: string, value: Value) {
  const key = `${id} ${capability}`, turn = (commands.get(key) ?? 0) + 1
  commands.set(key, turn)
  const now = () => get().devices[id]?.state[capability] ?? null
  const before = now()
  const apply = (v: Value) => set((s) => (s.devices[id] ? { devices: { ...s.devices, [id]: { ...s.devices[id], state: { ...s.devices[id].state, [capability]: v } } } } : {}))
  apply(value)
  try {
    await post(`/devices/${id}/command`, { capability, value })
  } catch (e) {
    // Only undo what this command showed: a newer command or a report from the device stays.
    if (commands.get(key) === turn && now() === value) apply(before)
    toast(e instanceof Error ? e.message : String(e), 'error')
  }
}

/** Sends only what changes, so two people editing different settings do not undo each other. */
export const saveSettings = (patch: Partial<Settings>) => attempt(put('/settings', patch))
