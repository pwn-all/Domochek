import { locale } from '../i18n'
import { isCamera } from './device-ui'
import { capName, locate, matches } from './format'
import type { Footage } from './api'
import type { Device, Home, Id } from './types'

/** What cameras tell apart, as the hub calls it. */
const SEEN = ['person', 'vehicle', 'animal', 'package', 'doorbell', 'motion', 'occupancy']

/** What typed words stand for, for the hub to search by: every kind of visit of every camera whose name, room and kind have all of them. */
export const pairsFor = (query: string, devices: Record<Id, Device>, home: Home | null) =>
  Object.values(devices).filter((d) => d.kind === 'camera' || isCamera(d)).flatMap((d) =>
    SEEN.filter((l) => matches(query, `${d.name} ${locate(home, d.id)?.title ?? ''} ${capName({ id: l })} ${l}`)).map((l) => `${d.id} ${l}`))

/** From midnight to midnight where this page is; days with a change of the clock are longer or shorter. `day` is 2026-12-24. */
export const dayRange = (day: string): [number, number] => {
  const [y, m, d] = day.split('-').map(Number) as [number, number, number]
  return [new Date(y, m - 1, d).getTime(), new Date(y, m - 1, d + 1).getTime()]
}
export const dayOf = (t: number) => { const d = new Date(t); return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}` }

/** “Thursday, 24 December”, with the year when it is another one. */
export const dayName = (t: number) => new Date(t).toLocaleDateString(locale(), { weekday: 'long', day: 'numeric', month: 'long', ...(new Date(t).getFullYear() !== new Date().getFullYear() && { year: 'numeric' }) })

export const PAGE = 100
interface Known { list: Footage[]; more: boolean; /** The newest one that was asked for. What came by itself since says nothing about what is missing below it. */ top?: number }
/** Puts a part of the list to what is known already: the next one behind `earlier`, or the newest once more. */
export function joined(known: Known | null, part: Footage[], earlier?: number): Known {
  // The list may have begun anew since this was asked for: then there would be a gap before it.
  if (earlier && known && known.list.at(-1)?.id !== earlier) return known
  const more = part.length === PAGE, end = part.at(-1)?.id ?? 0, top = (earlier && known ? known.top : part[0]?.id) ?? 0
  if (earlier) return { list: [...(known?.list ?? []), ...part], more, top }
  // What was loaded behind the newest stays, unless so much has come meanwhile that there is a gap between them.
  const behind = more && (known?.top ?? 0) >= end ? known!.list.filter((f) => f.id < end) : []
  return { list: [...part, ...behind], more: behind.length ? known!.more : more, top }
}
/** The list with what has been noticed since, newest first. A visit only ever gains: a photo, a video, a better word for what was
 *  seen. So of two tellings it does not matter which one is older. */
export function noticed(list: Footage[], since: Footage[]): Footage[] {
  const all = new Map(list.map((f) => [f.id, f]))
  for (const f of since) {
    const k = all.get(f.id)
    const label = k && SEEN.indexOf(k.label) < SEEN.indexOf(f.label) ? k.label : f.label
    all.set(f.id, k ? { ...f, label, photo: k.photo || f.photo, clip: k.clip || f.clip } : f)
  }
  return [...all.values()].sort((a, b) => b.id - a.id)
}
