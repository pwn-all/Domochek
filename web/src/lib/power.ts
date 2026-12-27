import type { Capability, Device, DeviceKind, Id } from './types'

/** Water or gas that was used and has no price: a sum of costs without it is not the whole. */
export const unpriced = (v: { deviceId: Id; total: number; cost: number }, devices: Record<Id, Device>) => v.total > 0 && !devices[v.deviceId]?.price && !(v.cost && !devices[v.deviceId])

const sums = (w: string) => /^(total|всего|общ|суммар)/.test(w)
const thing = (c?: Capability) => (c?.name ?? '').toLowerCase().split(/[^\p{L}\p{N}]+/u).filter((w) => w && !/^(energy|power)$|^(энерг|мощност)/.test(w))
/** “Total power” counts “Outlet 1 power” in. The hub adds up by the same rule (src/recorder.rs). */
function includes(total?: Capability, part?: Capability) {
  const all = thing(total), one = thing(part)
  return all.some(sums) && all.every((w) => sums(w) || one.includes(w)) && (!one.some(sums) || one.some((w) => !all.includes(w) && !/^\d+$/.test(w)))
}
/** Which way a reading of power flows: what a meter or a battery gives away counts against what it takes (src/recorder.rs). */
const flow = (d: Device, id: string) => (/^power(_\d+)?$/.test(id) ? 1 : /^power_export(_\d+)?$/.test(id) && (d.kind === 'meter' || d.kind === 'battery') ? -1 : 0)
/** Power of a device now in watts, over all its channels (`power`, `power_2` …); null when it is away or does not measure. What can be set is a limit. */
export function powerOf(d: Device): number | null {
  const list = d.online ? Object.entries(d.state).flatMap(([k, w]) => (flow(d, k) && typeof w === 'number' ? [{ w: w * flow(d, k), way: flow(d, k), c: d.capabilities.find((c) => c.id === k) }] : [])).filter(({ c }) => !c?.setting && !c?.writable && (!c?.unit || c.unit === 'W')) : []
  // A total has its outlets in it, and whatever goes below zero what is sold.
  const sum = list.filter((x) => !list.some((y) => (x.way === y.way ? includes(y.c, x.c) : y.way > 0 && y.w < 0))).reduce((a, x) => a + x.w, 0)
  // That nothing is sold does not tell what is bought, if the reading for that is missing.
  return !list.length || (sum >= 0 && measuresPower(d) && !list.some((x) => x.way > 0)) ? null : sum
}

/** The reading of its power, or of all of it if there are several. */
export const powerCap = (d: Device) => {
  const all = d.capabilities.filter((c) => /^power(_\d+)?$/.test(c.id) && !c.setting && !c.writable && (!c.unit || c.unit === 'W'))
  return all.find((c) => !all.some((o) => includes(o, c)))
}
/** The same, but only where this one reading is all of it: two strings of panels without their sum have none. */
export const wholePower = (d: Device) => {
  const all = powerCap(d)
  return all && d.capabilities.every((c) => c === all || !flow(d, c.id) || c.setting || c.writable || (!!c.unit && c.unit !== 'W') || (flow(d, c.id) > 0 && includes(all, c))) ? all : undefined
}
/** It tells what it draws, or how much it has used. */
export const measuresPower = (d: Device) => !!powerCap(d) || d.capabilities.some((c) => !c.setting && !c.writable && /^energy(_\d+)?$/.test(c.id) && (!c.unit || c.unit === 'kWh'))

/** Whether it is on, unless that is what one of its settings says: the child lock of a radiator does not heat. */
export const ownSwitch = (d: Device) => (d.capabilities.some((c) => c.id === 'on' && c.setting) ? undefined : d.state.on)
/** A car takes power from this charger now. That it may is not that it does. */
export const charging = (d: Device) => { const w = powerOf(d); return d.online && (w !== null ? w > 20 : typeof d.state.status === 'string' ? d.state.status === 'charging' : ownSwitch(d) === true) }

/** What flows through the house right now. Without a main meter the house is the sum of what measures itself. */
export function powerNow(devices: Device[]) {
  const list = devices.flatMap((d) => { const w = powerOf(d); return w === null ? [] : [{ kind: d.kind, w }] })
  const of = (kind: DeviceKind) => { const x = list.filter((d) => d.kind === kind); return x.length ? x.reduce((a, d) => a + d.w, 0) : null }
  const grid = of('meter'), sun = of('solar'), battery = of('battery')
  // More is sold than comes from anywhere: what makes it does not answer, and nobody knows what the house takes.
  const rest = (grid ?? 0) + (sun ?? 0) - (battery ?? 0), lost = rest < 0 && devices.some((d) => (d.kind === 'solar' || d.kind === 'battery') && powerOf(d) === null)
  // A main meter that says nothing right now is not a home without one: a few sockets are not the whole house.
  const mute = devices.some((d) => d.kind === 'meter' && measuresPower(d) && powerOf(d) === null)
  const loads = mute ? [] : list.filter((d) => d.kind !== 'solar' && d.kind !== 'battery')
  return { mute, grid, sun, battery, car: of('ev_charger'), house: grid !== null ? (lost || mute ? null : Math.max(0, rest)) : loads.length ? loads.reduce((a, d) => a + d.w, 0) : null }
}
