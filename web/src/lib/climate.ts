// Which devices speak for the air in the rooms, and which for the air outside.
import { isOutdoors } from '../scene/yard'
import { locate } from './format'
import { contoursOf, dist, houseWalls, placementPose, visibility } from './geometry'
import type { Device, DeviceKind, Home, Level, Placement } from './types'

/** They measure the air around them. A boiler or a fridge has a temperature too, but not that of the room. */
const AIR: DeviceKind[] = ['climate_sensor', 'thermostat', 'heater', 'ac', 'dehumidifier', 'freshener', 'motion', 'contact', 'smoke']
export const measuresAir = (d: Device) => AIR.includes(d.kind)
/** What can be set is what somebody wants, and not what is. Nor is it warm in a room of 3000 K: that is the colour of its light. */
export const warmth = (d: Device) => { const c = d.capabilities.find((c) => c.id === 'temperature'); return c ? !c.writable && (c.unit ?? '°C') === '°C' : typeof d.state.temperature === 'number' }
/** The same for the rest of the air. The sensors of the demo house can be set by its shows. */
export const measured = (d: Device, id: string) => { const c = d.capabilities.find((c) => c.id === id); return c ? !c.setting && (!c.writable || d.adapter === 'demo') : typeof d.state[id] === 'number' }
/** The words of the hub (src/assistant/lang) for what is outside. */
const OUT = Object.values(import.meta.glob<string>('../../../src/assistant/lang/*.json', { import: 'outside', eager: true })).flatMap((l) => l.split(' '))
const soundsOutside = (name: string) => name.toLowerCase().split(/[^\p{L}\p{N}]+/u).some((w) => OUT.some((o) => (o.endsWith('*') ? w.startsWith(o.slice(0, -1)) : w === o)))
/** Where no room is closed: some way leads past all the walls, such as those of a shelter in a garden. */
const inTheOpen = (level: Level, p: Placement) => {
  const at = level.elevation < 0 || contoursOf(level).length || (p.anchor.type === 'wall' && ['contact', 'lock'].includes(p.kind)) ? null : placementPose(level, p)
  return !!at && visibility({ ...level, walls: houseWalls(level.walls), openings: [] }, at, 0, 360, 1000, 720).some((q) => dist(q, at) > 900)
}
/** On the plan, a terrace included, as in the hub (src/plan.rs); what is not on it only has its name. */
export const standsOutside = (home: Home | null, d: Device) => { const at = locate(home, d.id); return at ? at.room?.type === 'terrace' || (!at.room && inTheOpen(at.level, at.placement)) || isOutdoors(at.level, at.placement) : soundsOutside(d.name) }

/** The weather station, or a thermometer that hangs outside. */
export const outsideSensor = (home: Home | null, all: Device[]) => {
  const of = (l: Device[]) => l.find((d) => d.kind === 'weather') ?? l.find((d) => d.kind === 'climate_sensor' && standsOutside(home, d))
  // A virtual station makes its numbers up.
  return of(all.filter((d) => d.adapter !== 'demo')) ?? of(all)
}

/** The rain gauge, the wind sensor and the thermometer of a station may be devices of their own: together with whatever they add to it. */
export const partsOf = (home: Home | null, station: Device, all: Device[], silent = false) => all.filter((d) => (d.kind === 'weather' || (d.kind === 'climate_sensor' && standsOutside(home, d))) && (silent || d.online) && d.id !== station.id && (d.adapter === 'demo') === (station.adapter === 'demo'))
/** Without a temperature that somebody wants, or that is told in something else than °C. */
const honest = (d: Device): Device => {
  if (warmth(d) || d.state.temperature === undefined) return d
  const { temperature: _, ...state } = d.state
  return { ...d, state, capabilities: d.capabilities.filter((c) => c.id !== 'temperature') }
}
export function wholeStation(home: Home | null, station: Device, all: Device[]): Device {
  return partsOf(home, station, all).map(honest).reduce((whole, part) => {
    const more = part.capabilities.filter((c) => c.id !== 'battery' && part.state[c.id] !== undefined && whole.state[c.id] === undefined)
    return !more.length ? whole : { ...whole, name: `${whole.name}, ${part.name}`, capabilities: [...whole.capabilities.filter((c) => !more.some((m) => m.id === c.id)), ...more], state: { ...whole.state, ...Object.fromEntries(more.map((c) => [c.id, part.state[c.id]!])) } }
  }, honest(station))
}

/** What tells how warm it is inside. */
export const roomSensors = (home: Home | null, all: Device[]) => all.filter((d) => measuresAir(d) && warmth(d) && !standsOutside(home, d))

/** The room a sensor tells about, and which one it is if there are several of `all` in it. */
export function placeOf(home: Home | null, d: Device, all: Device[]): string {
  const at = locate(home, d.id), room = at?.room
  if (!room || !at?.title) return d.name
  const alone = !all.some((o) => o !== d && locate(home, o.id)?.room?.id === room.id)
  return alone ? at.title : d.name.includes(at.title) ? d.name : `${at.title}, ${d.name}`
}

/** What the rooms say together. `count` includes sensors that do not answer, `told` are those that say how warm it is. */
export function insideNow(home: Home | null, all: Device[]) {
  const sensors = roomSensors(home, all)
  const read = (id: string) => sensors.flatMap((d) => (d.online && typeof d.state[id] === 'number' ? [{ d, v: d.state[id] as number }] : [])).sort((a, b) => a.v - b.v)
  const mean = (of: { v: number }[]) => (of.length ? of.reduce((a, x) => a + x.v, 0) / of.length : null)
  const temps = read('temperature')
  return { count: sensors.length, told: temps.length, temp: mean(temps), humidity: mean(read('humidity').filter(({ d }) => measured(d, 'humidity') && (d.capabilities.find((c) => c.id === 'humidity')?.unit ?? '%') === '%')), ...(temps.length > 1 && { cold: temps[0]!, hot: temps.at(-1)! }) }
}
