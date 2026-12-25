import { AirVent, AlarmSmoke, BatteryCharging, BellRing, Blinds, Bone, Bot, Camera, CarFront, Cat, CircleHelp, CloudSun, Coffee, CookingPot, DoorClosed, DoorOpen, Droplet, Droplets, DropletOff, Fan, Faucet, Flame, Gauge, Heater, House, Lamp, Lock, Microwave, Pause, PersonStanding, Play, Plug, Refrigerator, Shirt, ShowerHead, Shrub, SkipBack, SkipForward, Sparkles, Speaker, SprayCan, Sprout, Square, Sun, Thermometer, ThermometerSun, ToggleLeft, Tractor, Tv, Utensils, Warehouse, WashingMachine, Wind, type LucideIcon } from 'lucide-react'
import { valueText } from './format'
import type { Capability, Device, DeviceKind } from './types'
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

/** The reading that says most about a device, by kind. */
const HEADLINE: Partial<Record<DeviceKind, string[]>> = table({
  weather: ['temperature'], climate_sensor: ['temperature', 'humidity', 'co2'], camera: ['motion'], plug: ['power', 'on'], light: ['on'], switch: ['on'], thermostat: ['temperature'], motion: ['motion', 'occupancy'],
  contact: ['contact'], leak: ['leak'], smoke: ['smoke'], gas_leak: ['gas_leak'], water_meter: ['water'], gas_meter: ['gas'], lock: ['lock'], cover: ['position'], gate: ['status', 'position'], meter: ['power'], solar: ['power'], battery: ['soc', 'power'], ev_charger: ['power'], appliance: ['power', 'on'], media: ['status', 'on'], tv: ['status', 'on'],
  heater: ['temperature', 'power'], ac: ['temperature', 'mode'], boiler: ['water_temperature', 'mode'], heat_pump: ['power', 'temperature', 'mode'], valve: ['on', 'position'], dehumidifier: ['humidity'], planter: ['soil_moisture'], feeder: ['food', 'portions'], sprinkler: ['on'],
})
export function headline(d: Device): string {
  const danger = dangerOf(d), left = d.capabilities.find((c) => c.id === 'remaining')
  // A machine at work says when it will be done.
  const ids = danger ? [danger] : left && doing(d) === 'work' && Number(d.state.remaining) > 0 ? ['remaining'] : (HEADLINE[d.kind] ?? ['status'])
  const cap = ids.map((id) => d.capabilities.find((c) => c.id === id)).find((c) => c && d.state[c.id] !== undefined) ?? readable(d).find((c) => d.state[c.id] !== undefined)
  return cap ? valueText(cap, d.state[cap.id], d.kind) : '—'
}
export const canSwitch = (d: Device) => d.capabilities.find((c) => c.id === 'on' && c.writable)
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
  const s = d.state, power = typeof s.power === 'number' ? s.power : null
  if (typeof s.status === 'string' && s.status) return WORDS.find(([, words]) => words.test((s.status as string).toLowerCase()))?.[0]
  if (s.on === false || s.mode === 'off') return 'rest'
  if (typeof s.compressor === 'boolean') return s.compressor ? 'work' : 'rest'
  if (d.kind === 'heat_pump' && power !== null) return power > 50 ? 'work' : 'rest'
  // Heating stops when it is warm enough, and only the socket or the thermometer tells.
  if (d.kind === 'heater' || d.kind === 'boiler') {
    const now = s.temperature ?? s.water_temperature
    return (power !== null ? power > 20 : typeof now === 'number' && typeof s.target_temperature === 'number' ? now < s.target_temperature : s.on === true) ? 'work' : 'rest'
  }
  if (s.on === true || (typeof s.mode === 'string' && (d.kind === 'ac' || d.kind === 'heat_pump'))) return 'work'
  return power === null ? undefined : power > 10 ? 'work' : 'rest'
}

const ACTION_ICON: Record<string, LucideIcon> = table({ start: Play, play: Play, pause: Pause, stop: Square, dock: House, locate: BellRing, next: SkipForward, previous: SkipBack, feed: Bone, water: Droplets, clean: Sparkles, open: DoorOpen, close: DoorClosed })
export const actionIcon = (name: string) => ACTION_ICON[name] ?? Play
/** How far a gate stands open, 0…1. One that does not know its place stands at the end it runs to. */
export function gateAt(d: Device | undefined): number {
  const s = d?.state
  return typeof s?.position === 'number' ? s.position / 100 : s?.status === 'open' || s?.status === 'opening' ? 1 : s?.status === 'stopped' ? 0.5 : 0
}
/** False for a button that could do nothing now: “Pause” on a machine that stands still. */
export function useful(d: Device, action: string): boolean {
  const now = doing(d)
  if (action === 'open') return d.state.status !== 'opening' && (gateAt(d) < 1 || d.state.status === 'closing')
  if (action === 'close') return d.state.status !== 'closing' && (gateAt(d) > 0 || d.state.status === 'opening')
  if (!now) return true
  if (action === 'start' || action === 'play' || action === 'clean' || action === 'feed' || action === 'water') return now !== 'work'
  if (action === 'pause') return now === 'work'
  if (action === 'stop' || action === 'next' || action === 'previous') return now === 'work' || now === 'pause'
  return action !== 'dock' || (d.state.status !== 'docked' && d.state.status !== 'returning')
}
/** The one button that fits on a card. */
export function mainAction(d: Device): { cap: string; name: string } | undefined {
  const cap = d.capabilities.find((c) => c.type === 'action' && !c.setting), can = cap?.options ?? []
  const name = ['pause', 'start', 'play', 'feed', 'water', 'clean', 'stop', 'close', 'open', 'press'].find((n) => can.includes(n) && useful(d, n))
  return cap && name ? { cap: cap.id, name } : undefined
}
export type Danger = 'smoke' | 'gas_leak' | 'leak' | 'co2'
/** CO₂ from which people get drowsy. The hub warns at the same number (src/stats.rs). */
export const STUFFY = 1200
/** What is wrong around a device right now, the gravest first. */
export const dangerOf = (d: Device | undefined): Danger | null =>
  !d?.online ? null : (['smoke', 'gas_leak', 'leak'] as const).find((k) => d.state[k] === true) ?? (typeof d.state.co2 === 'number' && d.state.co2 >= STUFFY ? 'co2' : null)
/** Something here needs attention right now. */
export const isAlarm = (d: Device) => d.state.leak === true || d.state.smoke === true || d.state.gas_leak === true
export const GUARDS: DeviceKind[] = ['contact', 'gate', 'lock', 'motion', 'leak', 'smoke', 'gas_leak']
export const isOpen = (d: Device) => d.state.contact === true || d.state.lock === false || (d.kind === 'gate' && gateAt(d) > 0) || isAlarm(d)
/** Water or gas, if that is what the device counts. A second channel is called "water_2". */
export const counts = (d: Device) => (['water', 'gas'] as const).find((k) => d.capabilities.some((c) => c.type === 'number' && c.id.replace(/_\d+$/, '') === k))
