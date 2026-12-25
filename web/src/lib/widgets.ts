// Which widgets there can be, and which ones a new person starts with. A widget is just a word: 'energy', 'group:light', 'device:<id>' …
import type { Automation, Person } from './api'
import { counts } from './device-ui'
import { locate } from './format'
import type { Device, DeviceKind, Home, Id } from './types'

export interface House { devices: Record<Id, Device>; home: Home | null; automations: Automation[]; people: Person[]; forecast: boolean }
export type Section = 'house' | 'groups' | 'rooms' | 'devices' | 'scenes'

/** Kinds of which a home has several alike, so one card for all of them makes sense. */
export const GROUPS = ['light', 'plug', 'switch', 'cover', 'gate', 'thermostat', 'climate_sensor', 'contact', 'motion', 'lock', 'camera', 'heater', 'ac', 'tv', 'media', 'appliance', 'leak', 'smoke', 'gas_leak'] as const satisfies DeviceKind[]
export type Group = (typeof GROUPS)[number]

/** The virtual home's own automations: every alarm at once, every kind of weather in turn, and all the appliances at work. */
export const SHOWS = ['alarm-show', 'weather-show', 'device-show']
/** It measures the CO₂ of a room. */
export const breathes = (d: Device) => d.kind !== 'weather' && d.capabilities.some((c) => c.id === 'co2')

export function available(h: House): Record<Section, string[]> {
  const all = Object.values(h.devices).sort((a, b) => a.name.localeCompare(b.name))
  const measured = all.some((d) => d.capabilities.some((c) => c.id === 'power' || c.id === 'energy'))
  return {
    house: [...(measured ? ['energy', 'usage'] : []), ...(h.forecast || all.some((d) => d.kind === 'weather') ? ['weather'] : []), ...(h.people.length ? ['people'] : []), ...(all.some(breathes) ? ['air'] : []), ...['water', 'gas'].filter((k) => all.some((d) => counts(d) === k))],
    groups: GROUPS.filter((k) => all.some((d) => d.kind === k)).map((k) => 'group:' + k),
    rooms: (h.home?.levels ?? []).flatMap((l) => l.rooms.filter((r) => r.name).map((r) => 'room:' + r.id)),
    devices: all.map((d) => 'device:' + d.id),
    scenes: h.automations.filter((a) => a.enabled).map((a) => 'run:' + a.id),
  }
}

export function defaults(h: House): string[] {
  const all = Object.values(h.devices), can = new Set(Object.values(available(h)).flat())
  // A device that has its place on the plan says more than one nobody has put anywhere yet.
  const first = (kind: DeviceKind) => 'device:' + (all.filter((d) => d.kind === kind).sort((a, b) => Number(!!locate(h.home, b.id)) - Number(!!locate(h.home, a.id)) || a.name.localeCompare(b.name))[0]?.id ?? '')
  const list = ['energy', ...SHOWS.map((s) => 'run:' + s), 'group:light', 'group:plug', first('thermostat'), 'weather', 'people', first('camera'), first('vacuum'), first('washer'), first('tv'), first('gate'), 'group:contact', 'group:climate_sensor', 'air', 'water', 'gas', 'usage'].filter((w) => can.has(w))
  // A home that is still being set up starts with its rooms.
  return list.length > 2 ? list : [...list, ...available(h).rooms]
}

/** Puts `id` where `target` stands; the ones between them move up. */
export function moveTo(list: string[], id: string, target: string): string[] {
  const from = list.indexOf(id), to = list.indexOf(target)
  if (from < 0 || to < 0 || from === to) return list
  const next = list.filter((x) => x !== id)
  next.splice(to, 0, id)
  return next
}
