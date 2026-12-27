import { AirVent, AlarmSmoke, BatteryCharging, BellRing, Blinds, Bone, Bot, Camera, CarFront, Cat, CircleHelp, CloudSun, Coffee, CookingPot, DoorClosed, DoorOpen, Droplet, Droplets, DropletOff, Fan, Faucet, Flame, Gauge, Heater, House, Lamp, Lock, Microwave, Pause, PersonStanding, Play, Plug, Refrigerator, Shirt, ShowerHead, Shrub, SkipBack, SkipForward, Sparkles, Speaker, SprayCan, Sprout, Square, Sun, Thermometer, ThermometerSun, ToggleLeft, Tractor, Tv, Utensils, Warehouse, WashingMachine, Wind, type LucideIcon } from 'lucide-react'
import { valueText } from './format'
import { ownSwitch, powerOf } from './power'
import type { Capability, Device, DeviceKind, Value } from './types'
import { table } from './table'

export const KIND_ICON: Record<DeviceKind, LucideIcon> = table({
  weather: CloudSun, climate_sensor: Thermometer, camera: Camera, plug: Plug, light: Lamp, switch: ToggleLeft, thermostat: ThermometerSun, motion: PersonStanding, contact: DoorOpen, leak: Droplets,
  smoke: AlarmSmoke, gas_leak: Wind, water_meter: Droplet, gas_meter: Flame, lock: Lock, cover: Blinds, gate: Warehouse, meter: Gauge, solar: Sun, battery: BatteryCharging, ev_charger: CarFront, other: CircleHelp,
  heater: Heater, ac: AirVent, boiler: ShowerHead, heat_pump: Fan, valve: Faucet, dehumidifier: DropletOff, freshener: SprayCan, vacuum: Bot, washer: WashingMachine, dryer: Shirt, dishwasher: Utensils, stove: CookingPot, microwave: Microwave,
  coffee_machine: Coffee, planter: Sprout, feeder: Bone, litter_box: Cat, mower: Tractor, sprinkler: Shrub, tv: Tv, media: Speaker, appliance: Refrigerator,
})
export const KindIcon = ({ kind, size = 20 }: { kind: DeviceKind; size?: number }) => {
  const Icon = KIND_ICON[kind] ?? CircleHelp
  return <Icon size={size} strokeWidth={1.75} aria-hidden />
}

/** The second channel of "contact" is "contact_2". */
export const base = (id: string) => id.replace(/_\d+$/, '')
/** One of its channels says so: the second door of a sensor for two is a door too. */
export const says = (d: Device, id: string, value: Value = true) => Object.entries(d.state).some(([k, v]) => v === value && base(k) === id && !d.capabilities.some((c) => c.id === k && c.setting))
/** What switches it as a whole: a switch for two lamps has `on` and `on_2`. */
export const switches = (d: Device) => d.capabilities.filter((c) => c.writable && !c.setting && c.type === 'bool' && base(c.id) === 'on')
/** What can be switched says it, where there is anything: the button beside it has to change it. */
export const isOn = (d: Device) => (canSwitch(d) ? switches(d).some((c) => d.state[c.id] === true) : says(d, 'on') || isLit(d))
/** A dimmer that only tells how bright it is. */
const isLit = (d: Device) => d.kind === 'light' && ![...d.capabilities.map((c) => c.id), ...Object.keys(d.state)].some((k) => base(k) === 'on') && Object.entries(d.state).some(([k, v]) => base(k) === 'brightness' && Number(v) > 0)

/** The reading that says most about a device, by kind. */
const HEADLINE: Partial<Record<DeviceKind, string[]>> = table({
  weather: ['temperature'], climate_sensor: ['temperature', 'humidity', 'co2'], camera: ['motion', 'occupancy'], plug: ['power', 'on'], light: ['on'], switch: ['on'], thermostat: ['temperature'], motion: ['motion', 'occupancy'],
  contact: ['contact'], leak: ['leak'], smoke: ['smoke'], gas_leak: ['gas_leak'], water_meter: ['water'], gas_meter: ['gas'], lock: ['lock'], cover: ['position', 'status'], gate: ['status', 'position'], meter: ['power'], solar: ['power'], battery: ['soc', 'power'], ev_charger: ['power'], appliance: ['power', 'on'], media: ['status', 'on'], tv: ['status', 'on'],
  heater: ['temperature', 'power'], ac: ['temperature', 'mode'], boiler: ['water_temperature', 'mode'], heat_pump: ['power', 'temperature', 'mode'], valve: ['on', 'position'], dehumidifier: ['humidity'], planter: ['soil_moisture'], feeder: ['food', 'portions'], sprinkler: ['on'],
})
export function headline(d: Device): string {
  const danger = dangerOf(d), left = d.capabilities.find((c) => c.id === 'remaining')
  // A machine at work says when it will be done.
  const ids = danger ? [danger] : left && doing(d) === 'work' && Number(d.state.remaining) > 0 ? ['remaining'] : (HEADLINE[d.kind] ?? ['status'])
  const said = ids.map((id) => channels(d, id)), guard = !!SAYS[d.kind], either = guard || d.kind === 'camera' || d.kind === 'cover'
  // One channel of a guard that sees something is enough, and all of them have to say that they do not.
  const cap = (either ? said.flat().find((c) => loud(d, c)) ?? (guard && d.online && !known(d) ? undefined : said.flat()[0]) : said.map((l) => l.find((c) => loud(d, c)) ?? l[0]).find(Boolean) ?? readable(d).find((c) => d.state[c.id] !== undefined && !wished(c)))
  // A strip of which nobody knows one outlet is not off.
  if (cap && base(cap.id) === 'on' && d.state[cap.id] === false && switches(d).some((c) => typeof d.state[c.id] !== 'boolean')) return '—'
  // What is sold counts below zero, and that nothing is sold does not tell what is bought.
  const id = cap && base(cap.id)
  return cap ? valueText(cap, id === 'power_export' ? powerOf(d) : id === 'power' ? (powerOf(d) ?? d.state[cap.id]) : d.state[cap.id], d.kind) : '—'
}
/** How warm it shall be or how much it may draw says nothing about how it is. */
const wished = (c: Capability) => !!c.writable && ['temperature', 'target_temperature', 'power', 'energy'].includes(base(c.id))
const channels = (d: Device, id: string) => d.capabilities.filter((c) => base(c.id) === id && !c.setting && !wished(c) && (id !== 'power' || !c.unit || c.unit === 'W') && d.state[c.id] !== undefined)
/** Of several channels the one that is open, wet or on. */
function loud(d: Device, c: Capability) {
  const id = base(c.id), v = d.state[c.id]
  return id === 'co2' ? Number(v) >= STUFFY : id === 'position' ? Number(v) > 0 : id === 'status' ? v !== 'closed' && (d.kind === 'cover' ? /^(open|closing)/.test(String(v)) || (v === 'stopped' && !d.capabilities.some((x) => base(x.id) === 'position')) : d.kind !== 'gate' || PLACES.test(String(v))) : v === (id !== 'lock')
}
/** Its first switch, if it has any: one whose first lamp was taken away begins with `on_2`. */
export const canSwitch = (d: Device) => switches(d)[0]
/** How far a dial goes for those that do not say it, and never less far than where it stands: a tank is hotter than any room. */
export function dialEnds(d: Device, cap: Capability) {
  const now = d.state[cap.id], [min, max] = d.kind === 'boiler' || typeof d.state.water_temperature === 'number' ? [30, 65] : [5, 30], at = typeof now === 'number' ? now : min!
  // Limits that were Fahrenheit once are no place to count half degrees from.
  const half = (v: number, to: (v: number) => number) => (cap.step ? v : to(v * 2) / 2)
  const ends = { min: cap.min === undefined ? Math.min(min!, Math.floor(at)) : half(cap.min, Math.ceil), max: cap.max === undefined ? Math.max(max!, Math.ceil(at)) : half(cap.max, Math.floor), step: cap.step ?? 0.5 }
  return cap.step === ONE_F ? { ...ends, ...inWholeF(ends.min, ends.max) } : ends
}
/** One degree Fahrenheit in °C, as the hub gives it. */
export const ONE_F = 5 / 9
/** What counts in whole °F stops only there, whatever its limits are; they come rounded to a tenth of a degree Celsius. */
export const inWholeF = (min: number, max: number) => ({ min: (Math.ceil(min * 1.8 + 31.9) - 32) / 1.8, max: (Math.floor(max * 1.8 + 32.1) - 32) / 1.8 })
export const within = (cap: Capability, v: number) => Math.min(cap.max ?? v, Math.max(cap.min ?? v, v))
/** It has a value: video and buttons have none. */
export const reads = (c: Capability) => c.type !== 'stream' && c.type !== 'action'
export const readable = (d: Device): Capability[] => d.capabilities.filter((c) => reads(c) && !c.setting)

export type Doing = 'work' | 'pause' | 'done' | 'fault' | 'rest'
/** The words of many makers for the same few states; the first that fits wins. */
const WORDS: [Doing, RegExp][] = [
  ['fault', /error|fault|fail|jam/], ['pause', /pause|hold/], ['done', /^end|_end|ended|finish|done|complete/], ['rest', /^open$|closed|idle|off|dock|ready|stop|standby|inactive|initial|none|not_|charg|unknown|delay|wait/],
  ['work', /opening|closing|run|clean|wash|rins|spin|dry|heat|brew|cook|cool|return|feed|water|mow|occupied|play|buffer|in_?use|active|^on$/],
]
/** What a device is up to right now; undefined when it does not say, or says something nobody has heard of. */
export function doing(d: Device): Doing | undefined {
  if (!d.online) return 'rest'
  const s = d.state, power = powerOf(d), on = ownSwitch(d)
  if (typeof s.status === 'string' && s.status) return WORDS.find(([, words]) => words.test((s.status as string).toLowerCase()))?.[0]
  if (on === false || s.mode === 'off') return 'rest'
  if (typeof s.compressor === 'boolean') return s.compressor ? 'work' : 'rest'
  if (d.kind === 'heat_pump' && power !== null) return power > 50 ? 'work' : 'rest'
  // Switched on it still rests while the air is dry enough or its tank is full.
  if (d.kind === 'dehumidifier' && ((power !== null && power <= 10) || Number(s.tank) >= 100 || (typeof s.humidity === 'number' && typeof s.target_humidity === 'number' && s.humidity <= s.target_humidity))) return 'rest'
  // Heating stops when it is warm enough, and only the socket or the thermometer tells.
  if (d.kind === 'heater' || d.kind === 'boiler') {
    const now = s.temperature ?? s.water_temperature
    return (power !== null ? power > 20 : typeof now === 'number' && typeof s.target_temperature === 'number' ? now < s.target_temperature : on === true) ? 'work' : 'rest'
  }
  if (on === true || (typeof s.mode === 'string' && (d.kind === 'ac' || d.kind === 'heat_pump'))) return 'work'
  return power === null ? undefined : power > 10 ? 'work' : 'rest'
}

/** A heat pump takes warmth out of the house: what comes back is warmer than what it sends. In "auto", or for the tank, the mode says nothing. */
export const cools = ({ state: { supply_temperature: to, return_temperature: back, mode } }: Device) => (typeof to === 'number' && typeof back === 'number' && to !== back ? to < back : /^cool/.test(String(mode)))

const ACTION_ICON: Record<string, LucideIcon> = table({ start: Play, play: Play, pause: Pause, stop: Square, dock: House, locate: BellRing, next: SkipForward, previous: SkipBack, feed: Bone, water: Droplets, clean: Sparkles, open: DoorOpen, close: DoorClosed })
export const actionIcon = (name: string) => ACTION_ICON[name] ?? Play
const PLACES = /^(open|closed|opening|closing|stopped)$/
/** The numbers of the drives that tell this. “Node status: alive” is none of a gate. */
const placesOf = (d: Device, id: 'status' | 'position') =>
  d.capabilities.filter((c) => base(c.id) === id && !c.setting && (id !== 'status' || c.options?.includes('closed') || PLACES.test(String(d.state[c.id])))).map((c) => c.id.slice(id.length))
/** One device may drive two gates: `status_2` and `position_2` belong to `action_2`. */
function drives(d: Device): [string, Device][] {
  const told = placesOf(d, 'status'), at = placesOf(d, 'position')
  const sent = d.capabilities.filter((c) => base(c.id) === 'action' && !c.setting && c.options?.includes('open')).map((c) => c.id.slice(6))
  // Each drive has its buttons, but not each one says where it is.
  const all = [...new Set([...told, ...at, ...(sent.length > Math.max(told.length, at.length) ? sent : [])])].sort()
  if (all.length < 2 && !all[0]) return [['', d]]
  // What only one of them tells does not say by its number which of them it is.
  const read = (id: string, mine: string[], n: string) => (mine.length < all.length ? null : d.state[id + n]) ?? null
  return all.map((n) => [n, { ...d, state: { ...d.state, status: read('status', told, n), position: read('position', at, n) } }])
}
function driveOf(d: Device, action: string): Device {
  const n = action.slice(base(action).length)
  if (d.kind === 'gate' || d.kind === 'cover') return drives(d).find(([x]) => x === n)?.[1] ?? d
  // The second one of two ovens.
  return n && d.capabilities.some((c) => c.id === 'status' + n && !c.setting) ? { ...d, state: { ...d.state, status: d.state['status' + n] ?? null } } : d
}
const standsAt = ({ state: s }: Device) => (typeof s.position === 'number' ? s.position / 100 : s.status === 'open' || s.status === 'opening' ? 1 : s.status === 'stopped' ? 0.5 : 0)
/** How far a gate stands open, 0…1, the widest of several. One that does not know its place stands at the end it runs to. */
export const gateAt = (d: Device | undefined): number => (d ? Math.max(0, ...ends(d).map(standsAt)) : 0)
const ajar = (x: Device) => standsAt(x) > 0 || x.state.status === 'closing' || x.state.status === 'opening'
/** Each drive. If only one of them tells, nobody knows which, but something is open. */
function ends(d: Device): Device[] {
  const all = drives(d).map(([, x]) => x)
  if (all.some(tells)) return all
  const told = [...new Set([...placesOf(d, 'status'), ...placesOf(d, 'position')])]
  const open = told.map((n) => ({ ...d, state: { ...d.state, status: d.state['status' + n] ?? null, position: d.state['position' + n] ?? null } })).filter(ajar)
  return open.length ? open : all
}
/** False for a button that could do nothing now: “Pause” on a machine that stands still. `cap`: the buttons it is one of. */
export function useful(device: Device, action: string, cap = 'action'): boolean {
  const d = driveOf(device, cap)
  let now = doing(d)
  // That a television is on does not tell whether it plays, nor that a robot is, whether it cleans.
  if (now === 'work' && (!d.state.status || (d.state.status === 'on' && (d.kind === 'tv' || d.kind === 'media')))) now = undefined
  if (action === 'open') return d.state.status !== 'opening' && (standsAt(d) < 1 || d.state.status === 'closing')
  if (action === 'close') return d.state.status !== 'closing' && (typeof d.state.position !== 'number' && !PLACES.test(String(d.state.status)) || standsAt(d) > 0 || d.state.status === 'opening')
  // Many blinds tell only where they are, not that they move, and many gates only that they have reached one end.
  if (action === 'stop' && (d.kind === 'cover' || d.kind === 'gate')) return d.online
  if (!now) return true
  // A programme that waits for the night can be taken back, and is not started twice.
  if (/delay/i.test(String(d.state.status)) && (action === 'stop' || action === 'start')) return (action === 'stop') === !!d.capabilities.some((c) => c.id === cap && c.options?.includes('stop'))
  if (action === 'start' || action === 'play' || action === 'clean' || action === 'feed' || action === 'water') return now !== 'work'
  if (action === 'pause') return now === 'work'
  if (action === 'stop' || action === 'next' || action === 'previous') return now === 'work' || now === 'pause'
  return action !== 'dock' || (d.state.status !== 'docked' && d.state.status !== 'returning')
}
/** The one button that fits on a card. */
export function mainAction(d: Device): { cap: string; name: string } | undefined {
  // A robot is started before its dust is emptied, whichever of the two buttons it has told about first.
  const all = d.capabilities.filter((c) => c.type === 'action' && !c.setting), own = all.find((c) => base(c.id) === 'action') ?? all[0], caps = all.filter((c) => base(c.id) === base(own!.id))
  // What opens and closes is stopped only while it is known to move.
  const moves = (c: Capability) => ['work', 'pause'].includes(doing(driveOf(d, c.id)) ?? '')
  for (const name of ['start', 'play', 'pause', 'feed', 'water', 'clean', 'stop', 'close', 'open', 'halt', 'press']) {
    const n = name === 'halt' ? 'stop' : name, cap = caps.find((c) => c.options?.includes(n) && useful(d, n, c.id) && (name !== 'stop' || moves(c)))
    if (cap) return { cap: cap.id, name: n }
  }
  return undefined
}
export type Danger = 'smoke' | 'gas_leak' | 'leak' | 'co2'
/** CO₂ from which people get drowsy. The hub warns at the same number (src/stats.rs). */
export const STUFFY = 1200
/** What is wrong around a device right now, the gravest first. */
export const dangerOf = (d: Device | undefined): Danger | null =>
  !d?.online ? null : (['smoke', 'gas_leak', 'leak'] as const).find((k) => says(d, k)) ?? ((co2Of(d) ?? 0) >= STUFFY ? 'co2' : null)
/** What it measures, and not how much somebody has set. Only the shows of the demo house write the air itself. */
export const airOf = (d: Device) => d.capabilities.filter((c) => base(c.id) === 'co2' && (!c.unit || c.unit === 'ppm') && !c.setting && (!c.writable || d.adapter === 'demo'))
/** The most of all its channels. */
export function co2Of(d: Device): number | null {
  const all = airOf(d).flatMap((c) => { const v = d.state[c.id]; return typeof v === 'number' ? [v] : [] })
  return all.length ? Math.max(...all) : null
}
/** Something here needs attention right now. */
export const isAlarm = (d: Device) => says(d, 'leak') || says(d, 'smoke') || says(d, 'gas_leak')
export const GUARDS: DeviceKind[] = ['contact', 'gate', 'lock', 'motion', 'leak', 'smoke', 'gas_leak']
/** What each guard tells: whether it is shut, dry or quiet. The battery of a jammed lock says nothing about the door. */
const SAYS: Partial<Record<DeviceKind, string[]>> = table({ contact: ['contact'], lock: ['lock'], motion: ['motion', 'occupancy'], leak: ['leak'], smoke: ['smoke'], gas_leak: ['gas_leak'], gate: ['position', 'status'] })
const tells = ({ state: s }: Device) => typeof s.position === 'number' || PLACES.test(String(s.status))
/** At least one of its drives has said where it stands. */
export const tellsPlace = (d: Device) => ends(d).some(tells)
/** It answers and has told how things are, on every channel. */
export const known = (d: Device) => {
  const of = (id: string) => [...new Set([...Object.keys(d.state), ...d.capabilities.map((c) => c.id)])].filter((k) => base(k) === id && !d.capabilities.some((c) => c.id === k && c.setting)).map((k) => d.state[k] ?? null)
  if (d.kind === 'gate' || d.kind === 'cover') return d.online && drives(d).every(([, x]) => tells(x))
  const told = SAYS[d.kind]?.map(of).filter((all) => all.length) ?? []
  // One that sees somebody has said enough.
  return d.online && ((d.kind === 'motion' && isSeeing(d)) || (told.length > 0 && told.flat().every((v) => v !== null)))
}
/** A motion sensor or a camera sees somebody: some say that things move, some that a person is there. */
/** Whatever has a picture to show, and be it a doorbell. */
export const isCamera = (d: Device) => d.capabilities.some((c) => c.type === 'stream')
export const isSeeing = (d: Device) => says(d, 'motion') || says(d, 'occupancy')
/** A gate or a blind that closes is not shut yet, and one that begins to open is no more. */
export const isAjar = (d: Device) => ends(d).some(ajar)
export const isOpen = (d: Device) => says(d, 'contact') || says(d, 'lock', false) || (d.kind === 'gate' && isAjar(d)) || isAlarm(d)
/** Water or gas, if that is what the device counts, as the hub sees it: nobody knows how many m³ a kWh of gas is. A second channel is called "water_2". */
export const counts = (d: Device) => (['water', 'gas'] as const).find((k) => d.capabilities.some((c) => c.type === 'number' && base(c.id) === k && !c.writable && !c.setting && (!c.unit || c.unit === 'm³')))
