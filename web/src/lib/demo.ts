import { pick } from '../i18n'
import { addDevice, del, post, request, type Action, type Automation } from './api'
import { kindOf } from './catalog'
import { assignRooms } from './geometry'
import { homeSaved, search, useStore } from './store'
import type { Device, DeviceKind, Home, Id, Value } from './types'
import { CONDITIONS } from './weather'
import { SHOWS } from './widgets'
import { table } from './table'

/** What a cubic metre costs next to a kilowatt-hour, roughly: that holds in any currency. */
const METER_PRICE: Partial<Record<DeviceKind, number>> = table({ water_meter: 14, gas_meter: 3.5 })

/** Puts a virtual device behind every empty placement of the home. */
export async function bindDemo(home: Home): Promise<Home> {
  const empty = assignRooms(home).levels.flatMap((l) => l.placements.filter((p) => !p.deviceId).map((p) => ({ p, room: l.rooms.find((r) => r.id === p.roomId)?.name })))
  const bound = new Map<Id, Id>()
  // A search offers one fresh device of each kind, so repeat it until every placement has its own.
  while (bound.size < empty.length) {
    const { session, found, errors } = await search('demo')
    if (errors[0]) throw new Error(errors[0])
    const jobs = found.flatMap((c) => {
      const place = empty.find((x) => x.p.kind === c.kind && !bound.has(x.p.id))
      if (!place) return []
      bound.set(place.p.id, '')
      const kind = pick(kindOf(c.kind)), name = place.room ? `${kind}, ${place.room}` : kind
      const twins = empty.filter((x) => x.p.kind === c.kind && x.room === place.room)
      return [addDevice({ session, key: c.key, name: twins.length > 1 ? `${name} ${twins.indexOf(place) + 1}` : name }).then(async (d) => {
        bound.set(place.p.id, d.id)
        const price = (METER_PRICE[c.kind] ?? 0) * (useStore.getState().settings?.tariff.price ?? 0)
        if (price) await request('PATCH', `/devices/${d.id}`, { price: +price.toFixed(2) })
      })]
    })
    if (!jobs.length) break
    await Promise.all(jobs)
  }
  return { ...home, levels: home.levels.map((l) => ({ ...l, placements: l.placements.map((p) => ({ ...p, deviceId: p.deviceId ?? (bound.get(p.id) || null) })) })) }
}

const LEAK_STOP = 'leak-stop'
/** Three buttons: every alarm in the house for a while, every kind of weather, and every appliance at work. Each puts things right again.
 *  And one rule: a leak shuts the water. */
export async function addShows(home: Home, alarms: string, weather: string, work: string, leakStop: string) {
  const airs = home.levels.flatMap((l) => l.placements).filter((p) => p.kind === 'climate_sensor' && p.deviceId)
  const set = (on: boolean): Action[] => [
    ...['leak', 'gas_leak', 'smoke'].map((cap) => ({ type: 'command' as const, target: { scope: 'home' as const, kind: cap as DeviceKind }, cap, value: on })),
    // The leak has shut the water by itself; when all is dry it runs again.
    ...(on ? [] : [{ type: 'command' as const, target: { scope: 'home' as const, kind: 'valve' }, cap: 'on', value: true }]),
    ...airs.slice(-1).map((p) => ({ type: 'command' as const, target: { scope: 'device' as const, id: p.deviceId! }, cap: 'co2', value: on ? 2200 : 650 })),
  ]
  const sky = (value: string): Action => ({ type: 'command', target: { scope: 'home', kind: 'weather' }, cap: 'condition', value })
  const show = (id: string, name: string, actions: Action[]) => post('/automations', { id, name, enabled: true, triggers: [], conditions: [], all: true, actions } satisfies Automation)
  await show(SHOWS[0]!, alarms, [...set(true), { type: 'delay', sec: 45 }, ...set(false)])
  await show(SHOWS[1]!, weather, [...CONDITIONS.flatMap((c): Action[] => [sky(c), { type: 'delay', sec: 9 }]), sky('auto')])
  await show(SHOWS[2]!, work, workShow(home))
  const leak = placed(home).find((p) => p.kind === 'leak')
  if (leak) await post('/automations', { id: LEAK_STOP, name: leakStop, enabled: true, conditions: [], all: true, triggers: [{ type: 'state', deviceId: leak.id, cap: 'leak', op: '==', value: true, forSec: 0 }], actions: [{ type: 'command', target: { scope: 'home', kind: 'valve' }, cap: 'on', value: false }] } satisfies Automation)
}

const placed = (home: Home) => assignRooms(home).levels.flatMap((l) => l.placements.flatMap((p) => (p.deviceId ? [{ kind: p.kind, id: p.deviceId }] : [])))

type Step = [cap: string, value: Value]
/** What each virtual appliance is told to begin with, and at the end. */
const WORK: Partial<Record<DeviceKind, [begin: Step[], end: Step[]]>> = table({
  vacuum: [[['action', 'start']], [['action', 'dock']]], mower: [[['action', 'start']], [['action', 'dock']]], sprinkler: [[['on', true]], [['on', false]]], tv: [[['on', true]], [['on', false]]], media: [[['on', true]], [['on', false]]], planter: [[['action', 'water']], []], feeder: [[['action', 'feed']], []], litter_box: [[['action', 'clean']], []], lock: [[['lock', false]], [['lock', true]]], gate: [[['action', 'open']], [['action', 'close']]], cover: [[['position', 0]], [['position', 100]]],
  ac: [[['mode', 'cool'], ['target_temperature', 18]], [['mode', 'auto'], ['target_temperature', 23]]], heater: [[['on', true], ['target_temperature', 28]], [['target_temperature', 21]]], boiler: [[['mode', 'performance'], ['target_temperature', 70]], [['mode', 'eco'], ['target_temperature', 55]]], heat_pump: [[['mode', 'heat'], ['target_temperature', 26]], [['mode', 'auto'], ['target_temperature', 21.5]]], valve: [[['on', false]], [['on', true]]],
  dehumidifier: [[['on', true], ['target_humidity', 30]], [['target_humidity', 50]]], freshener: [[['on', true], ['intensity', 'high']], [['intensity', 'low']]],
  ...Object.fromEntries((['washer', 'dryer', 'dishwasher', 'stove', 'microwave', 'coffee_machine'] as const).map((k) => [k, [[['action', 'start']], [['action', 'stop']]]])),
})
/** Told one by one and not by kind: a real oven added later must never join in. */
export function workShow(home: Home): Action[] {
  const list = placed(home), tell = (id: Id, [cap, value]: Step): Action => ({ type: 'command', target: { scope: 'device', id }, cap, value })
  const all = (end: 0 | 1) => list.flatMap((p) => (WORK[p.kind]?.[end] ?? []).map((s) => tell(p.id, s)))
  return [...all(0), { type: 'delay', sec: 60 }, ...all(1)]
}

/** Virtual devices that stand nowhere in the home. */
export const leftovers = (home: Home, devices: Record<Id, Device>): Id[] => {
  const placed = new Set(home.levels.flatMap((l) => l.placements.map((p) => p.deviceId)))
  return Object.values(devices).filter((d) => d.adapter === 'demo' && !placed.has(d.id)).map((d) => d.id)
}

/** Ends the wizard: once the new plan is saved, the old one's virtual devices go, or their made-up energy would mix with the real one. */
export async function settleHome() {
  if (!(await homeSaved())) return
  const { home, devices, automations } = useStore.getState()
  await Promise.all([...leftovers(home!, devices).map((id) => `/devices/${id}`), ...automations.filter((a) => [...SHOWS, LEAK_STOP].includes(a.id)).map((a) => `/automations/${a.id}`)].map((path) => del(path)))
}
