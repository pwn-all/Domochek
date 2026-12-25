import { locale } from '../i18n'
import { capName, locate, matches } from './format'
import type { Device, Home, Id } from './types'

/** What cameras tell apart, as the hub calls it. */
const SEEN = ['person', 'vehicle', 'animal', 'package', 'doorbell', 'motion', 'occupancy']

/** What typed words stand for, for the hub to search by: every kind of visit of every camera whose name, room and kind have all of them. */
export const pairsFor = (query: string, devices: Record<Id, Device>, home: Home | null) =>
  Object.values(devices).filter((d) => d.kind === 'camera').flatMap((d) =>
    SEEN.filter((l) => matches(query, `${d.name} ${locate(home, d.id)?.room?.name ?? ''} ${capName({ id: l })} ${l}`)).map((l) => `${d.id} ${l}`))

/** From midnight to midnight where this page is; days with a change of the clock are longer or shorter. `day` is 2026-12-24. */
export const dayRange = (day: string): [number, number] => {
  const [y, m, d] = day.split('-').map(Number) as [number, number, number]
  return [new Date(y, m - 1, d).getTime(), new Date(y, m - 1, d + 1).getTime()]
}
export const dayOf = (t: number) => { const d = new Date(t); return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}` }

/** “Thursday, 24 December”, with the year when it is another one. */
export const dayName = (t: number) => new Date(t).toLocaleDateString(locale(), { weekday: 'long', day: 'numeric', month: 'long', ...(new Date(t).getFullYear() !== new Date().getFullYear() && { year: 'numeric' }) })
