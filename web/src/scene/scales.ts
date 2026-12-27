// What the modes show: colour scales, per-room readings, energy flows, and how numbers are written.
import * as THREE from 'three'
import { roomOf, type Contour } from '../lib/geometry'
export { contoursOf, roomOf } from '../lib/geometry'
import { locale, strings } from '../i18n'
import { valueText } from '../lib/format'
import { measuresAir, warmth } from '../lib/climate'
import { co2Of, dangerOf, doing, gateAt, headline, isOn, says, switches, tellsPlace } from '../lib/device-ui'
import { powerOf } from '../lib/power'
import type { Device, DeviceKind, Id, Level } from '../lib/types'

export const t = strings({
  en: { canvas: '3D model of the home', w: '{v} W', kw: '{v} kW', open: 'open', unlocked: 'not locked', leak: 'Water!', gas_leak: 'Gas!', smoke: 'Smoke!', m: '{v} m', onRoof: 'Roof', outerWall: 'Outside wall', fence: 'Fence', innerWall: 'wall', floor: 'floor', grounds: 'Outside, on the ground' },
  ru: { canvas: '3D-модель дома', w: '{v} Вт', kw: '{v} кВт', open: 'открыто', unlocked: 'не заперто', leak: 'Вода!', gas_leak: 'Газ!', smoke: 'Дым!', m: '{v} м', onRoof: 'Крыша', outerWall: 'Стена снаружи', fence: 'Забор', innerWall: 'стена', floor: 'пол', grounds: 'Участок снаружи' },
})

const num = (v: number, digits: number) => new Intl.NumberFormat(locale(), { minimumFractionDigits: digits, maximumFractionDigits: digits }).format(v)
export const formatTemp = (c: number) => `${num(c, 1)}°`
export const formatPower = (w: number) => (Math.abs(w) >= 1000 ? t('kw', { v: num(w / 1000, 1) }) : t('w', { v: num(Math.round(w), 0) }))
export const formatLength = (m: number) => t('m', { v: num(m, 2) })
export const formatPercent = (v: number) => `${num(Math.round(v), 0)} %`

const stops = (list: [number, number][]) => (v: number) => {
  const next = list.findIndex(([at]) => v < at)
  const i = next < 0 ? list.length - 1 : Math.max(1, next)
  const [a, ca] = list[i - 1]!, [b, cb] = list[i]!
  return new THREE.Color(ca).lerp(new THREE.Color(cb), Math.min(1, Math.max(0, (v - a) / (b - a))))
}
/** Cold blue → calm green at a comfortable 21.5 °C, unlike the veil of rooms without a sensor → warm red. */
export const tempColor = stops([[15, 0x3f78c2], [19, 0x9fc0dc], [21.5, 0xb4cfa9], [24, 0xe9ae8c], [28, 0xc9523a]])
/** One hue, light to dark, on a square-root scale so small loads still register. */
export const powerColor = (w: number, max: number) => stops([[0, 0xf3e7dd], [0.5, 0xf0a57d], [1, 0xb04a1c]])(Math.sqrt(Math.max(0, w) / Math.max(max, 1)))

const numberOf = (d: Device | undefined, key: string) => (typeof d?.state[key] === 'number' ? (d.state[key] as number) : null)

/** What the view of the climate shows first. */
export const CLIMATE: DeviceKind[] = ['climate_sensor', 'thermostat', 'heater', 'ac']
// Sources and the grid connection are not a room's consumption.
const NOT_LOAD: DeviceKind[] = ['meter', 'solar', 'battery']

/** Mean temperature of what measures the air in each room, by the same rule as everywhere else. */
export function roomTemps(level: Level, list: Contour[], devices: Record<Id, Device>): Map<Id, number> {
  const sum = new Map<Id, [number, number]>()
  for (const p of level.placements) {
    const d = devices[p.deviceId ?? ''], v = d && measuresAir(d) && warmth(d) ? numberOf(d, 'temperature') : null
    const room = v === null ? undefined : roomOf(level, list, p)
    if (v === null || !room || devices[p.deviceId!]?.online === false) continue
    const [s, n] = sum.get(room) ?? [0, 0]
    sum.set(room, [s + v, n + 1])
  }
  return new Map([...sum].map(([id, [s, n]]) => [id, s / n]))
}

/** Power drawn by the devices in each room, watts. */
export function roomPower(level: Level, list: Contour[], devices: Record<Id, Device>): Map<Id, number> {
  const out = new Map<Id, number>()
  for (const p of level.placements) {
    const d = NOT_LOAD.includes(p.kind) ? undefined : devices[p.deviceId ?? ''], v = d ? powerOf(d) : null
    const room = v === null ? undefined : roomOf(level, list, p)
    if (v !== null && room) out.set(room, (out.get(room) ?? 0) + Math.max(0, v))
  }
  return out
}

export type FlowKind = 'solar' | 'battery' | 'ev_charger' | 'meter'
export const FLOW_KINDS: readonly DeviceKind[] = ['solar', 'battery', 'ev_charger', 'meter']
/** Which way power runs on the line between a device and the house: 1 into the house, -1 out of it, 0 idle. */
export function flowDirection(kind: FlowKind, power: number): 1 | 0 | -1 {
  if (Math.abs(power) < 1) return 0
  // Solar feeds the house and the grid does while drawing (> 0); a charging battery (> 0) and the car take from it.
  const intoHouse = kind === 'solar' || kind === 'meter' ? power > 0 : power < 0
  return intoHouse ? 1 : -1
}
/** What the house itself uses: everything coming in minus what leaves for the battery and the car. */
export const houseLoad = (flows: { kind: FlowKind; power: number }[]) =>
  flows.reduce((s, f) => s + (f.kind === 'solar' || f.kind === 'meter' ? f.power : -f.power), 0)

/** Lamp colour and brightness 0…1 from a light's state; brightness 0 when off. */
export function lampState(d: Device | undefined): { color: THREE.Color; level: number } {
  const on = !!d?.online && isOn(d)
  // Of several channels the brightest one that is on. What has no number of its own is for all of them.
  const own = (cap: string, part: string) => (d?.capabilities.some((c) => c.id === cap + part) ? cap + part : cap)
  const share = (part: string) => { const id = own('brightness', part), max = d?.capabilities.find((c) => c.id === id)?.max ?? 100; return (numberOf(d, id) ?? max) / max }
  const lit = on ? switches(d).filter((c) => d.state[c.id] === true).map((c) => c.id.slice(2)) : []
  const part = lit.length ? lit.reduce((a, b) => (share(b) > share(a) ? b : a)) : ''
  const level = on ? Math.min(1, Math.max(0.08, share(part))) : 0
  const paint = d?.state[own('color', part)], hex = typeof paint === 'string' && /^#[0-9a-f]{6}$/i.test(paint) ? paint : null
  if (hex) return { color: new THREE.Color(hex), level }
  // Kelvin; values under 1000 are mireds.
  const raw = numberOf(d, own('color_temp', part)) ?? 2700, kelvin = raw < 1000 ? 1e6 / raw : raw
  return { color: stops([[2000, 0xff9a3c], [2700, 0xffc27a], [4000, 0xffe6c4], [6500, 0xeaf1ff]])(kelvin), level }
}

const MACHINES: DeviceKind[] = ['washer', 'dryer', 'dishwasher', 'stove', 'microwave', 'coffee_machine', 'tv']
/** The reading a marker carries next to its icon. */
export function markerValue(kind: DeviceKind, d: Device | undefined): string | null {
  if (!d) return null
  const danger = dangerOf(d)
  if (danger) return danger === 'co2' ? `${num(co2Of(d) ?? 0, 0)} ppm` : t(danger)
  if (kind === 'contact') return says(d, 'contact') ? t('open') : says(d, 'lock', false) ? t('unlocked') : null
  if (kind === 'gate') return gateAt(d) > 0 || doing(d) === 'work' ? headline(d) : null
  if (kind === 'valve') return typeof d.state.on === 'boolean' ? headline(d) : null
  const temp = numberOf(d, 'temperature'), power = powerOf(d), soc = numberOf(d, 'soc')
  if ((kind === 'weather' || CLIMATE.includes(kind)) && temp !== null && warmth(d)) return formatTemp(temp)
  const water = kind === 'boiler' || kind === 'heat_pump' ? numberOf(d, 'water_temperature') : null, level = { planter: 'soil_moisture', feeder: 'food', dehumidifier: 'humidity' }[kind as string] ?? '', share = numberOf(d, level)
  if (water !== null) return formatTemp(water)
  // Food may be told in grams, and the soil in microsiemens.
  const other = d.capabilities.find((c) => c.id === level && c.unit && c.unit !== '%')
  if (share !== null) return other ? valueText(other, share) : formatPercent(share)
  const left = numberOf(d, 'remaining')
  if (left && doing(d) === 'work') return valueText(d.capabilities.find((c) => c.id === 'remaining') ?? { id: 'remaining', type: 'number', unit: 'min' }, left)
  if (kind === 'battery' && soc !== null && (power === null || Math.abs(power) < 1)) return formatPercent(soc)
  if (['plug', 'meter', 'solar', 'battery', 'ev_charger', 'appliance', ...MACHINES].includes(kind) && power !== null && (['meter', 'solar', 'battery', 'ev_charger'].includes(kind) || power >= 1)) return formatPower(power)
  return null
}
/** Kinds each mode is about; the rest are quietened. */
export const MODE_KINDS: Record<'climate' | 'energy' | 'security', readonly DeviceKind[]> = {
  climate: [...CLIMATE, 'heat_pump', 'dehumidifier', 'freshener', 'weather'],
  energy: ['plug', 'light', 'meter', 'water_meter', 'gas_meter', 'solar', 'battery', 'ev_charger', 'appliance', 'heater', 'ac', 'boiler', 'heat_pump', 'valve', 'dehumidifier', ...MACHINES],
  security: ['camera', 'contact', 'gate', 'motion', 'lock', 'smoke', 'gas_leak', 'leak', 'valve'],
}

/** How far the leaf of an opening stands open, 0…1, by the devices on it. Only a drive knows the place; a contact, true while the door is not shut, counts where no drive tells, and what they said before they went away where neither does. */
export function leafAt(on: { kind: DeviceKind; d: Device | undefined }[]): number {
  const all = on.map(({ kind, d }) => {
    // A drive that does not know its place may have a contact of its own.
    const drive = (kind === 'cover' || kind === 'gate') && !!d && tellsPlace(d), contact = !!d && says(d, 'contact')
    const tells = !!d?.online && (drive || contact || says(d, 'contact', false))
    return { at: drive ? gateAt(d) : contact ? 1 : 0, weight: !tells ? 0 : drive ? 2 : 1 }
  }), best = Math.max(...all.map((x) => x.weight))
  return Math.max(0, ...all.filter((x) => x.weight === best).map((x) => x.at))
}
