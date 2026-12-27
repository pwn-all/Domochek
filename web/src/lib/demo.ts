import { pick, strings } from '../i18n'
import { addDevice, ApiError, del, post, request, type Action, type Automation } from './api'
import { kindOf } from './catalog'
import { assignRooms, same } from './geometry'
import { changeHome, homeSaved, search, useStore } from './store'
import type { Device, DeviceKind, Home, Id, Value } from './types'
import { CONDITIONS } from './weather'
import { SHOWS } from './widgets'
import { table } from './table'

const t = strings({
  en: { incomplete: 'The hub did not make all of the virtual devices. Try again.' },
  ru: { incomplete: 'Хаб создал не все виртуальные устройства. Попробуйте ещё раз.' },
})

/** What a cubic metre costs next to a kilowatt-hour, roughly: that holds in any currency. */
const METER_PRICE: Partial<Record<DeviceKind, number>> = table({ water_meter: 14, gas_meter: 3.5 })

/** Puts a virtual device behind every empty placement of the home, or fails and leaves none behind. */
export async function bindDemo(home: Home): Promise<Home> {
  const empty = assignRooms(home).levels.flatMap((l) => l.placements.filter((p) => !p.deviceId).map((p) => ({ p, room: l.rooms.find((r) => r.id === p.roomId)?.name })))
  const bound = new Map<Id, Id>()
  // A search offers one fresh device of each kind, so repeat it until every placement has its own.
  const round = async () => {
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
        // The grid may pay for its electricity; nobody pays for water that is used.
        if (price > 0) await request('PATCH', `/devices/${d.id}`, { price: +price.toFixed(2) })
      })]
    })
    if (!jobs.length) throw new Error(t('incomplete'))
    // All of them, so that none is made after the others have been taken back.
    const failed = (await Promise.allSettled(jobs)).find((j) => j.status === 'rejected')
    if (failed) throw failed.reason
  }
  try {
    while (bound.size < empty.length) await round()
  } catch (e) {
    await Promise.allSettled([...bound.values()].filter(Boolean).map((id) => del(`/devices/${id}`)))
    throw e
  }
  return { ...home, levels: home.levels.map((l) => ({ ...l, placements: l.placements.map((p) => ({ ...p, deviceId: p.deviceId ?? (bound.get(p.id) || null) })) })) }
}

const LEAK_STOP = 'leak-stop'
const generated = (a: Automation) => [...SHOWS, LEAK_STOP].includes(a.id)
/** What somebody has made of such a rule stays as it is. */
const make = (a: Automation) => post('/automations', a).catch((e: unknown) => { if (!(e instanceof ApiError && e.status === 409)) throw e })
/** Three buttons: every alarm in the house for a while, every kind of weather, and every appliance at work. Each puts things right again.
 *  And one rule: a leak shuts the water. */
export async function addShows(home: Home, alarms: string, weather: string, work: string, leakStop: string) {
  const airs = home.levels.flatMap((l) => l.placements).filter((p) => p.kind === 'climate_sensor' && p.deviceId)
  // One by one and not by kind: a real valve added later must never join in.
  const tell = (kind: DeviceKind, cap: string, value: Value) => placed(home).filter((p) => p.kind === kind).map((p): Action => ({ type: 'command', target: { scope: 'device', id: p.id }, cap, value }))
  const set = (on: boolean): Action[] => [
    ...['leak', 'gas_leak', 'smoke'].flatMap((cap) => tell(cap as DeviceKind, cap, on)),
    // The leak has shut the water by itself; when all is dry it runs again.
    ...(on ? [] : tell('valve', 'on', true)),
    ...airs.slice(-1).map((p) => ({ type: 'command' as const, target: { scope: 'device' as const, id: p.deviceId! }, cap: 'co2', value: on ? 2200 : 650 })),
  ]
  const sky = (value: string): Action => ({ type: 'command', target: { scope: 'home', kind: 'weather' }, cap: 'condition', value })
  const show = (id: string, name: string, actions: Action[]) => make({ id, name, enabled: true, triggers: [], conditions: [], all: true, actions })
  await show(SHOWS[0]!, alarms, [...set(true), { type: 'delay', sec: 45 }, ...set(false)])
  await show(SHOWS[1]!, weather, [...CONDITIONS.flatMap((c): Action[] => [sky(c), { type: 'delay', sec: 9 }]), sky('auto')])
  await show(SHOWS[2]!, work, workShow(home))
  const leak = placed(home).find((p) => p.kind === 'leak')
  if (leak && tell('valve', 'on', false).length) await make({ id: LEAK_STOP, name: leakStop, enabled: true, conditions: [], all: true, triggers: [{ type: 'state', deviceId: leak.id, cap: 'leak', op: '==', value: true, forSec: 0 }], actions: tell('valve', 'on', false) })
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
export const leftovers = (home: Home | null, devices: Record<Id, Device>): Id[] => {
  const placed = new Set(home?.levels.flatMap((l) => l.placements.map((p) => p.deviceId)))
  return Object.values(devices).filter((d) => d.adapter === 'demo' && !placed.has(d.id)).map((d) => d.id)
}

/** A real device is to take the place of this virtual one: the shows leave it alone from now on. Gives back what puts it into them again. */
export async function withdraw(id: Id) {
  const about = (x: Action) => x.type === 'command' && x.target.scope === 'device' && x.target.id === id, { automations, devices } = useStore.getState()
  // The shows begin with a tap, and the other rule with a virtual sensor. With anything else it no longer belongs to the demo: it
  // guards the home, and now it shuts a real valve.
  const demos = (a: Automation) => (a.id === LEAK_STOP) === a.triggers.length > 0 && a.triggers.every((x) => x.type === 'state' && devices[x.deviceId]?.adapter === 'demo')
  const changed: { was: Automation; now: Automation | null }[] = []
  const back = async () => { for (const { was, now } of changed) await post('/automations', { ...was, ...(now && { base: now }) }) }
  try {
    for (const was of automations.filter((a) => generated(a) && demos(a) && a.actions.some(about))) changed.push({ was, now: await rewrite(was, was.actions.filter((x) => !about(x))) })
  } catch (e) {
    // Nothing is replaced, so nothing may be missing in the shows either.
    await back()
    throw e
  }
  return back
}
/** A rule in which only the waiting is left has nothing to do. */
async function rewrite(a: Automation, actions: Action[]): Promise<Automation | null> {
  const next = actions.some((x) => x.type !== 'delay') ? { ...a, actions } : null
  await (next ? post('/automations', { ...next, base: a }) : del(`/automations/${a.id}`))
  return next
}

const wide = (kind: string, value: boolean, cap = kind): Action => ({ type: 'command', target: { scope: 'home', kind }, cap, value })
const alarms = (on: boolean) => ['leak', 'gas_leak', 'smoke'].map((kind) => wide(kind, on))
/** What 0.1.0 wrote, but for the air sensor, which it called by its id. A person may have added anything else. */
const air = (x: Action) => x.type === 'command' && x.target.scope === 'device' && x.cap === 'co2'
const WIDE: Record<Id, Action[]> = { [SHOWS[0]!]: [...alarms(true), { type: 'delay', sec: 45 }, ...alarms(false), wide('valve', true, 'on')], [LEAK_STOP]: [wide('valve', false, 'on')] }
/** Homes made with 0.1.0 have rules that speak to every valve and leak sensor there is, so to real ones too. Unless somebody
 *  has changed them, they get the virtual ones by name, as `addShows` does it. */
export async function narrowShows() {
  const { automations, devices } = useStore.getState(), virtual = (id: Id) => devices[id]?.adapter === 'demo'
  for (const a of automations) {
    // Once the sensor is a real one, the rule no longer belongs to the demo: it guards the home.
    if (!WIDE[a.id] || !same(a.actions.filter((x) => !air(x)), WIDE[a.id]) || a.triggers.some((x) => x.type !== 'state' || !virtual(x.deviceId))) continue
    await rewrite(a, a.actions.flatMap((x) => {
      if (x.type !== 'command') return [x]
      const to = x.target
      return to.scope === 'device' ? (virtual(to.id) ? [x] : []) : Object.values(devices).filter((d) => virtual(d.id) && d.kind === to.kind).map((d): Action => ({ ...x, target: { scope: 'device', id: d.id } }))
    }))
  }
}

/** Speaks of nothing but virtual devices and their weather, so it goes with them. Whatever else is in it, a person has put there. */
const onlyDemo = (a: Automation, devices: Record<Id, Device>) => {
  const real = (id: Id) => !!devices[id] && devices[id].adapter !== 'demo'
  return [...a.triggers, ...a.conditions].every((x) => x.type === 'state' && !real(x.deviceId)) && a.actions.every((x) => x.type === 'delay' || (x.type === 'command' && (x.target.scope === 'device' ? !real(x.target.id) : x.cap === 'condition')))
}

/** Whose plan stays when somebody else has saved one too: a person decides, and the socket brings it. */
const decided = () => new Promise<void>((done) => {
  // The answer and the plan it brings come one after the other.
  const check = () => setTimeout(() => { const { conflict, link } = useStore.getState(); if (!conflict && link === 'live') stop(), done() })
  const stop = useStore.subscribe(check)
  check()
})
/** Makes the demo house the plan and gives it its shows. False when another plan stays: then its virtual devices go again, or a main
 *  meter with a made-up past would count as the one of this home. */
export async function moveIn(plan: Home, ...names: [alarms: string, weather: string, work: string, leakStop: string]): Promise<boolean> {
  changeHome(plan)
  const mine = placed(plan).map((p) => p.id)
  // Whoever keeps this one may be asked again: yet another one has been saved meanwhile. What the hub does not take now is sent again later.
  for (let saved = false, tries = 0; !saved && tries < 5; tries++) {
    saved = await homeSaved()
    if (!saved) await decided()
    const { home } = useStore.getState(), here = new Set(home?.levels.flatMap((l) => l.placements.map((p) => p.deviceId)))
    if (!mine.some((id) => here.has(id))) return takeBack(plan).then(() => false)
  }
  await settleHome()
  await addShows(plan, ...names)
  return true
}
/** The demo house has not become the plan after all: what was made for it goes, and nothing else. A real device may have taken a place meanwhile. */
export const takeBack = (plan: Home) => Promise.all(placed(plan).filter((p) => (useStore.getState().devices[p.id]?.adapter ?? 'demo') === 'demo').map((p) => del(`/devices/${p.id}`)))
/** Ends the wizard: once the new plan is saved, the old one's virtual devices go, or their made-up energy would mix with the real one. */
export async function settleHome() {
  if (!(await homeSaved())) return
  const { home, devices, automations } = useStore.getState(), gone = leftovers(home, devices)
  // The plan with the demo house may have stayed after all, and its rules with it.
  const stays = (id: Id) => devices[id]?.adapter === 'demo' && !gone.includes(id), some = Object.keys(devices).some(stays)
  const over = (a: Automation) => {
    const about = [...a.triggers, ...a.conditions].flatMap((x) => (x.type === 'state' ? [x.deviceId] : [])).concat(a.actions.flatMap((x) => (x.type === 'command' && x.target.scope === 'device' ? [x.target.id] : [])))
    return generated(a) && onlyDemo(a, devices) && !(about.length ? about.some(stays) : some)
  }
  await Promise.all([...gone.map((id) => `/devices/${id}`), ...automations.filter(over).map((a) => `/automations/${a.id}`)].map((path) => del(path)))
}
