import { localize } from '../i18n/server'
import { tr } from '../i18n'
import type { Candidate, Device, Home, Id, Value } from './types'

/** `guard`: only watches the cameras, the doors and the sensors. */
export interface User { id: Id; name: string; admin: boolean; guard: boolean }
export interface Status { needsSetup: boolean; user: User | null; https: boolean; host: string; /** Only for somebody who is signed in. */ /** The name whose certificate every device accepts. */ publicName?: string | null; httpPort?: number; httpsPort?: number; version?: string }
/** A browser that is signed in. */
export interface Signed { id: Id; user: string; created: number; used: number; ip: string; agent: string; current: boolean }
/** A line of the journal: `what` is a word, or the method and the pattern of the address that was called. */
export interface Entry { id: number; t: number; who: string; ip: string; what: string; about: string; ok: boolean }
export interface Zone { name: string; from: string; to: string; price: number; days: number[] }
export interface Settings {
  lang: string
  currency: string
  tariff: { price: number; feedIn: number; zones: Zone[] }
  location: { lat: number; lon: number; name: string } | null
  forecast: boolean
  /** GitHub is asked once a day for a newer version. */
  updates: boolean
  mqtt: { host: string; port: number; username: string; password: string; prefix: string; tls: boolean } | null
  homeassistant: { url: string; token: string } | null
  go2rtcUrl: string
  historyDays: number
  httpsOnly: boolean
  /** The house is told what to do in words: the chat in the corner of every page. */
  assistant: boolean
  presence: { enabled: boolean; awayAfterMin: number; historyDays: number }
  /** Which cameras look for faces, and whether they see people coming in or going out. */
  faces: { enabled: boolean; cameras: Record<Id, 'in' | 'out'> }
}
export interface Person {
  id: Id
  name: string
  color: number
  /** `seen`: the phone has told the hub at least once that it is here; `mine`: it was linked from this account. */
  phone: { seen: boolean; mine: boolean } | null
  /** Number of enrolled photos. */
  faces: number
  home: boolean | null
  since: number | null
  source: 'phone' | 'wifi' | 'manual' | 'face' | null
}
export type Op = '==' | '!=' | '>' | '<'
export interface StateTest { deviceId: Id; cap: string; op: Op; value: Value }
export type Trigger =
  | ({ type: 'state'; forSec: number } & StateTest)
  | { type: 'time'; at: string; days: number[] }
  | { type: 'sun'; rise: boolean; offsetMin: number }
  | { type: 'presence'; event: 'arrives' | 'leaves' | 'first_arrives' | 'last_leaves'; personId: Id | null }
export type Condition =
  | ({ type: 'state' } & StateTest)
  | { type: 'time'; from: string; to: string; days: number[] }
  | { type: 'presence'; anyone: boolean }
  | { type: 'dark'; dark: boolean }
export type Target =
  | { scope: 'device'; id: Id }
  | { scope: 'room'; id: Id; kind: string }
  | { scope: 'level'; id: Id; kind: string }
  | { scope: 'home'; kind: string }
export type Action =
  | { type: 'command'; target: Target; cap: string; value: Value }
  | { type: 'delay'; sec: number }
  | { type: 'notify'; text: string; alarm: boolean }
export interface Automation { id: Id; name: string; enabled: boolean; triggers: Trigger[]; conditions: Condition[]; all: boolean; actions: Action[] }
export interface Notice { id: number; t: number; level: 'info' | 'warning' | 'alarm'; title: string; body: string; read: boolean; /** What a camera saw at that moment. */ footage: number | null; /** What it is about. */ deviceId: Id | null }
/** A visit a camera has noticed: `label` is what it was, the files are /api/footage/<id>.jpg and .mp4. */
export interface Footage { id: number; deviceId: Id; t: number; label: string; photo: boolean; clip: boolean }
export interface Insight { code: string; level: 'info' | 'warning' | 'alarm'; deviceId: Id | null; values: Record<string, number> }
export interface Point { t: number; avg: number; min: number; max: number }
export interface History { points: Point[]; changes: { t: number; value: Value }[] }
export interface Balance { t: number; import: number; export: number; solar: number; /** The part of `solar` that stayed at home, and what it would have cost. */ own: number; saved: number; charge: number; discharge: number; consumption: number; /** Where it came from, hour by hour; the rest is the grid's. */ fromSun: number; fromBattery: number; unmetered: number; /** What `cost` was paid for. */ paid: number; cost: number; income: number; /** What of `solar` was seen to go into the grid, and the part of `income` that it has earned. */ sent: number; sold: number }
/** `local` is the wall-clock start of the slot at the hub; `before` the same stretch before; `yearAgo` the same month a year earlier; `today` and `since` dates at the hub. */
export interface Energy { hasMeter: boolean; buckets: (Balance & { local: string })[]; total: Balance; devices: { deviceId: Id; kwh: number; cost: number }[]; before: Balance; yearAgo: Balance; volumes: Volume[]; /** When it is no longer today at the hub. */ until: number; today: string; since: Partial<Record<'electricity' | 'solar' | 'water' | 'gas', string>> }
/** One water or gas meter in the slots of the report, m³. */
export interface Volume { deviceId: Id; cap: 'water' | 'gas'; total: number; cost: number; before: number; yearAgo: number; buckets: number[]; costs: number[] }

export type ServerEvent =
  | { type: 'snapshot'; user: User; widgets: string[] | null; home: { rev: number; home: Home | null }; devices: Device[]; settings: Settings; people: Person[]; automations: Automation[] }
  | { type: 'device'; device: Device }
  | { type: 'device_removed'; id: Id }
  | { type: 'ping' }
  | { type: 'state'; deviceId: Id; state: Record<string, Value>; online: boolean; ts: number }
  | { type: 'home'; home: { rev: number; home: Home | null } }
  | { type: 'settings'; settings: Settings }
  | { type: 'candidate'; session: string; candidate: Candidate }
  | { type: 'discovery_done'; session: string; errors: string[] }
  | ({ type: 'notification' } & Omit<Notice, 'read'>)
  | { type: 'read' }
  | { type: 'widgets'; widgets: string[] }
  | { type: 'footage'; footage: Footage }
  | { type: 'people'; people: Person[] }
  | { type: 'presence'; personId: Id; name: string; home: boolean; source: string; t: number }
  | { type: 'automations'; automations: Automation[] }
  | { type: 'plugins' }

export class ApiError extends Error {
  constructor(readonly status: number, message: string) {
    super(message)
  }
}

let ask: () => Promise<boolean> = async () => false
let asking: Promise<boolean> | null = null
/** Who asks the person for the password when the hub wants to hear it again. */
export const onPassword = (f: typeof ask) => { ask = f }

export async function request<T>(method: string, path: string, body?: unknown): Promise<T> {
  let res: Response
  const raw = body instanceof Blob || typeof body === 'string'
  try {
    res = await fetch('/api' + path, { method, ...(body !== undefined && { body: raw ? body : JSON.stringify(body), headers: raw ? {} : { 'content-type': 'application/json' } }) })
  } catch {
    throw new ApiError(0, tr('The hub cannot be reached', 'Нет связи с хабом'))
  }
  // Several requests at once share one question.
  if (res.status === 428 && (await (asking ??= ask().finally(() => { asking = null })))) return request(method, path, body)
  // Somebody has allowed only HTTPS, and a page asked for anew is sent there.
  if (res.status === 426) location.reload()
  const json = res.headers.get('content-type')?.includes('json')
  if (!res.ok) throw new ApiError(res.status, localize(json ? ((await res.json()) as { error: string }).error : `HTTP ${res.status}`))
  return (json ? res.json() : res.text()) as Promise<T>
}
export const get = <T,>(path: string) => request<T>('GET', path)
export const post = <T,>(path: string, body: unknown = {}) => request<T>('POST', path, body)
export const put = <T,>(path: string, body: unknown) => request<T>('PUT', path, body)
export const del = (path: string) => request<{ ok: true }>('DELETE', path)

export const replaceDevice = (id: string, b: { session: string; key: string; answers?: Record<string, string> }) => post<Device>(`/devices/${id}/replace`, b)
export const addDevice = (b: { session: string; key: string; name?: string; kind?: string; answers?: Record<string, string> }) => post<Device>('/devices', b)
