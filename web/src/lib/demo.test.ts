import { expect, it, vi } from 'vitest'
import type { Automation } from './api'
import { addShows, bindDemo, leftovers, moveIn, narrowShows, settleHome, takeBack, withdraw } from './demo'
import { sampleHome } from './sample'
import { changeHome, useStore } from './store'
import type { Device } from './types'

it('a replaced plan leaves its virtual devices behind, and only those', () => {
  const device = (id: string, adapter: string) => [id, { id, adapter } as Device] as const
  const home = sampleHome()
  home.levels[0]!.placements[0]!.deviceId = 'placed'
  const devices = Object.fromEntries([device('placed', 'demo'), device('old', 'demo'), device('real', 'shelly')])
  expect(leftovers(home, devices)).toEqual(['old'])
})

it('the shows touch virtual devices only, and none that a real one has replaced', async () => {
  const sent: (Automation & { base?: Automation })[] = []
  vi.stubGlobal('fetch', async (_: string, o: { body?: string }) => (o.body && sent.push(JSON.parse(o.body) as Automation), new Response('{}', { headers: { 'content-type': 'application/json' } })))
  const home = sampleHome()
  home.levels.forEach((l) => l.placements.forEach((p) => { p.deviceId = p.id }))
  await addShows(home, 'a', 'b', 'c', 'd')
  const homewide = sent.flatMap((a) => a.actions).filter((x) => x.type === 'command' && x.target.scope !== 'device')
  expect(homewide.every((x) => x.type === 'command' && x.cap === 'condition')).toBe(true)
  const leak = home.levels.flatMap((l) => l.placements).find((p) => p.kind === 'leak')!.id
  const about = (all: Automation[]) => all.flatMap((a) => a.actions).filter((x) => x.type === 'command' && x.target.scope === 'device' && x.target.id === leak)
  expect(about(sent).length).toBeGreaterThan(0)
  const before = sent.splice(0)
  useStore.setState({ automations: before })
  const undo = await withdraw(leak)
  expect(sent.length).toBeGreaterThan(0)
  expect(about(sent)).toEqual([])
  expect(sent.map((a) => a.base), 'the hub is told which rule is meant').toEqual(before.filter((b) => sent.some((a) => a.id === b.id)))
  const without = sent.splice(0)
  await undo()
  expect(sent.map(({ base: _, ...a }) => a), 'the hub has refused the real one').toEqual(before.filter((b) => without.some((a) => a.id === b.id)))
  vi.unstubAllGlobals()
})

const command = (target: object, cap: string, value: unknown) => ({ type: 'command', target, cap, value })
const wide = (kind: string, value: boolean, cap = kind) => command({ scope: 'home', kind }, cap, value)
const one = (id: string, cap: string, value: unknown) => command({ scope: 'device', id }, cap, value)
const rule = (id: string, actions: object[], trigger?: string) => ({ id, name: id, enabled: true, conditions: [], all: true, actions, triggers: trigger ? [{ type: 'state', deviceId: trigger, cap: 'leak', op: '==', value: true, forSec: 0 }] : [] }) as unknown as Automation
const things = (...list: [id: string, kind: string, adapter?: string][]) => Object.fromEntries(list.map(([id, kind, adapter = 'demo']) => [id, { id, kind, adapter } as Device]))
/** What the hub is asked for while `job` runs: `id: actions`, or the path of what is removed. */
async function asked(job: () => Promise<unknown>) {
  const sent: [string, unknown][] = []
  vi.stubGlobal('fetch', async (path: string, o: { method: string; body?: string }) => {
    const a = o.body && (JSON.parse(o.body) as Automation)
    sent.push(a ? [a.id, a.actions] : [path, null])
    return new Response('{}', { headers: { 'content-type': 'application/json' } })
  })
  await job()
  vi.unstubAllGlobals()
  return Object.fromEntries(sent)
}

it('rules that spoke to every valve of the home get the virtual ones by name, unless somebody has changed them', async () => {
  const made = [wide('leak', true), wide('gas_leak', true), wide('smoke', true), one('air', 'co2', 2200), { type: 'delay', sec: 45 }, wide('leak', false), wide('gas_leak', false), wide('smoke', false), wide('valve', true, 'on'), one('air', 'co2', 650)]
  const devices = things(['wet', 'leak'], ['fire', 'smoke'], ['tap', 'valve'], ['real', 'valve', 'mqtt'], ['air', 'climate_sensor', 'mqtt'])
  useStore.setState({ devices, automations: [rule('alarm-show', made), rule('leak-stop', [wide('valve', false, 'on')], 'wet'), rule('mine', [wide('valve', false, 'on')])] })
  expect(await asked(narrowShows)).toEqual({
    'alarm-show': [one('wet', 'leak', true), one('fire', 'smoke', true), { type: 'delay', sec: 45 }, one('wet', 'leak', false), one('fire', 'smoke', false), one('tap', 'on', true)],
    'leak-stop': [one('tap', 'on', false)],
  })
  useStore.setState({ automations: [rule('alarm-show', made.slice(1)), rule('leak-stop', [wide('valve', false, 'on'), one('real', 'on', true)], 'wet'), rule('leak-stop', [wide('valve', false, 'on')], 'real')] })
  expect(await asked(narrowShows), 'changed by hand, or guarding the home with a real sensor').toEqual({})
  useStore.setState({ devices: things(['wet', 'leak'], ['real', 'valve', 'mqtt']), automations: [rule('leak-stop', [wide('valve', false, 'on')], 'wet')] })
  expect(Object.keys(await asked(narrowShows)), 'nothing virtual is left to shut').toEqual(['/api/automations/leak-stop'])
})

it('a rule that guards the home with a real sensor keeps the valve that takes the place of the virtual one', async () => {
  const devices = things(['wet', 'leak'], ['sensor', 'leak', 'mqtt'], ['tap', 'valve', 'mqtt'])
  const after = (sensor: string) => (useStore.setState({ devices, automations: [rule('leak-stop', [one('tap', 'on', false)], sensor)] }), asked(() => withdraw('tap')))
  expect(await after('sensor')).toEqual({})
  expect(Object.keys(await after('wet')), 'a made-up leak must not shut real water').toEqual(['/api/automations/leak-stop'])
  const nightly = { ...rule('leak-stop', [one('tap', 'on', false)]), triggers: [{ type: 'time', at: '22:00', days: [] }] } as unknown as Automation
  useStore.setState({ automations: [nightly] })
  expect(await asked(() => withdraw('tap')), 'somebody has made another rule of it').toEqual({})
  useStore.setState({ automations: [rule('alarm-show', [one('tap', 'on', false), { type: 'delay', sec: 45 }, one('tap', 'on', true)])] })
  expect(Object.keys(await asked(() => withdraw('tap'))), 'only the waiting would be left').toEqual(['/api/automations/alarm-show'])

  // Somebody else changes the second show meanwhile, so nothing is replaced and nothing is missing.
  const steps = [one('tap', 'on', false), one('lamp', 'on', true)], sent: [string, number][] = []
  useStore.setState({ automations: [rule('alarm-show', steps), rule('device-show', steps)] })
  vi.stubGlobal('fetch', async (_: string, o: { body: string }) => {
    const a = JSON.parse(o.body) as Automation, late = a.id === 'device-show'
    sent.push([a.id, a.actions.length])
    return new Response(late ? '{"error":"changed"}' : '{}', { status: late ? 409 : 200, headers: { 'content-type': 'application/json' } })
  })
  await expect(withdraw('tap')).rejects.toThrow()
  expect(sent).toEqual([['alarm-show', 1], ['device-show', 1], ['alarm-show', 2]])
  vi.unstubAllGlobals()
})

it('a demo house that has not become the plan takes its devices back', async () => {
  const plan = sampleHome(), [first, second, third] = plan.levels[0]!.placements
  first!.deviceId = 'made'
  third!.deviceId = 'real'
  useStore.setState({ home: null, devices: things(['made', 'meter'], ['older', 'light'], ['real', 'meter', 'mqtt']) })
  expect(Object.keys(await asked(() => takeBack(plan))), 'and no others that stand nowhere, nor a real one that has replaced one of them').toEqual(['/api/devices/made'])

  // Somebody else has saved a plan, and it is the one that stays.
  second!.deviceId = 'other'
  const theirs = { ...sampleHome(), name: 'Theirs' }
  const sent: string[] = []
  vi.stubGlobal('fetch', async (path: string, o: { method: string }) => {
    sent.push(`${o.method} ${path}`)
    const json = { headers: { 'content-type': 'application/json' } }
    if (path !== '/api/home') return new Response('{}', json)
    // The first time the person keeps this one, but then there is one more.
    const again = sent.filter((x) => x.startsWith('PUT')).length > 1
    setTimeout(() => (useStore.setState({ conflict: null, link: 'live', ...(again && { home: theirs }) }), again || changeHome(plan)), 20)
    return new Response('{"error":"changed"}', { ...json, status: 409 })
  })
  vi.stubGlobal('WebSocket', class { static OPEN = 1; readyState = 0; close() {} })
  vi.stubGlobal('location', { protocol: 'http:', host: 'hub' })
  useStore.setState({ home: theirs, automations: [rule('alarm-show', [one('made', 'on', true)])], user: { admin: true } as never })
  expect(await moveIn(plan, 'a', 'b', 'c', 'd')).toBe(false)
  expect(sent.sort()).toEqual(['DELETE /api/devices/made', 'DELETE /api/devices/other', 'PUT /api/home', 'PUT /api/home'])
  vi.unstubAllGlobals()
})

it('a demo house without some of its devices is none, and leaves nothing behind', async () => {
  const sent: string[] = []
  vi.stubGlobal('fetch', async (path: string, o: { method: string; body: string }) => {
    sent.push(`${o.method} ${path}`)
    const b = o.body && JSON.parse(o.body) as { session: string }
    // The first search finds a lamp; during the second one the connection is lost, and it ends with nothing.
    if (path === '/api/discovery') setTimeout(() => useStore.setState({ discovery: { session: (b as { session: string }).session, done: true, errors: [], found: sent.filter((x) => x.endsWith('discovery')).length > 1 ? [] : [{ key: 'k', kind: 'light', name: 'L', adapter: 'demo', capabilities: [] } as never] } }))
    return new Response(path === '/api/devices' ? '{"id":"lamp"}' : '{}', { headers: { 'content-type': 'application/json' } })
  })
  await expect(bindDemo(sampleHome())).rejects.toThrow('did not make all')
  expect(sent.at(-1)).toBe('DELETE /api/devices/lamp')
  vi.unstubAllGlobals()
})

it('a new plan takes the rules of the demo house with it, but not what a person has made of them', async () => {
  const devices = things(['wet', 'leak'], ['tap', 'valve'], ['sensor', 'leak', 'mqtt'], ['real', 'valve', 'mqtt'])
  const settle = (...automations: Automation[]) => (useStore.setState({ home: sampleHome(), devices, automations }), asked(settleHome))
  const shows = [rule('alarm-show', [one('wet', 'leak', true), { type: 'delay', sec: 45 }]), rule('weather-show', [wide('weather', true, 'condition')])]
  expect(Object.keys(await settle(...shows, rule('leak-stop', [one('tap', 'on', false)], 'wet'))).filter((x) => x.includes('automations'))).toHaveLength(3)
  for (const kept of [rule('leak-stop', [one('real', 'on', false)], 'wet'), rule('leak-stop', [one('tap', 'on', false)], 'sensor'), rule('alarm-show', [{ type: 'notify', text: 'Wet!', alarm: true }], 'wet'), rule('leak-stop', [wide('valve', false, 'on')], 'wet')])
    expect(Object.keys(await settle(kept)).filter((x) => x.includes('automations'))).toEqual([])
  // Another person's plan with the demo house has stayed: its rules work on.
  useStore.setState({ home: { levels: [{ rooms: [], walls: [], openings: [], items: [], placements: [{ id: 'p', deviceId: 'wet', kind: 'leak', anchor: { x: 0, y: 0 } }] }] } as never, devices: things(['wet', 'leak']), automations: shows })
  expect(await asked(settleHome)).toEqual({})
})
