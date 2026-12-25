import type { Device, DeviceKind } from './types'

/** Power of a device now, over all its channels (`power`, `power_2` …); null when it is away or does not measure. */
export function powerOf(d: Device): number | null {
  const list = d.online ? Object.entries(d.state).filter(([k, v]) => /^power(_\d+)?$/.test(k) && typeof v === 'number') : []
  return list.length ? list.reduce((a, [, v]) => a + (v as number), 0) : null
}

/** A car takes power from this charger now. */
export const charging = (d: Device) => { const w = powerOf(d); return d.online && (w !== null ? w > 20 : d.state.on === true || d.state.status === 'charging') }

/** What flows through the house right now. Without a main meter the house is the sum of what measures itself. */
export function powerNow(devices: Device[]) {
  const list = devices.flatMap((d) => { const w = powerOf(d); return w === null ? [] : [{ kind: d.kind, w }] })
  const of = (kind: DeviceKind) => { const x = list.filter((d) => d.kind === kind); return x.length ? x.reduce((a, d) => a + d.w, 0) : null }
  const grid = of('meter'), sun = of('solar'), battery = of('battery')
  const used = list.filter((d) => d.kind !== 'solar' && d.kind !== 'battery').reduce((a, d) => a + d.w, 0)
  return { grid, sun, battery, car: of('ev_charger'), house: !list.length ? null : grid !== null ? Math.max(0, grid + (sun ?? 0) - (battery ?? 0)) : used }
}
