// Which devices speak for the air in the rooms, and which for the air outside.
import { isOutdoors } from '../scene/yard'
import { locate } from './format'
import type { Device, DeviceKind, Home } from './types'

/** They measure the air around them. A boiler or a fridge has a temperature too, but not that of the room. */
const AIR: DeviceKind[] = ['climate_sensor', 'thermostat', 'heater', 'ac', 'dehumidifier', 'freshener', 'motion', 'contact', 'smoke']
export const measuresAir = (d: Device) => AIR.includes(d.kind)
const warmth = (d: Device) => typeof d.state.temperature === 'number' || d.capabilities.some((c) => c.id === 'temperature' && !c.writable)
export const standsOutside = (home: Home | null, d: Device) => { const at = locate(home, d.id); return !!at && isOutdoors(at.level, at.placement) }

/** The weather station, or a thermometer that hangs outside. */
export const outsideSensor = (home: Home | null, all: Device[]) => all.find((d) => d.kind === 'weather') ?? all.find((d) => d.kind === 'climate_sensor' && standsOutside(home, d))

/** What tells how warm it is inside. */
export const roomSensors = (home: Home | null, all: Device[]) => all.filter((d) => measuresAir(d) && warmth(d) && !standsOutside(home, d))

/** What the rooms say together. `count` includes sensors that do not answer. */
export function insideNow(home: Home | null, all: Device[]) {
  const sensors = roomSensors(home, all)
  const read = (id: string) => sensors.flatMap((d) => (d.online && typeof d.state[id] === 'number' ? [{ d, v: d.state[id] as number }] : [])).sort((a, b) => a.v - b.v)
  const mean = (of: { v: number }[]) => (of.length ? of.reduce((a, x) => a + x.v, 0) / of.length : null)
  const temps = read('temperature')
  return { count: sensors.length, temp: mean(temps), humidity: mean(read('humidity')), ...(temps.length > 1 && { cold: temps[0]!, hot: temps.at(-1)! }) }
}
