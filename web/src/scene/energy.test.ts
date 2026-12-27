import { expect, test } from 'vitest'
import { footprints, heading, lerp, pointInPolygon, projectOnWall } from '../lib/geometry'
import { sampleHome } from '../lib/sample'
import type { Device, DeviceKind, Item, Placement } from '../lib/types'
import { postSpots, toPlan } from './shelter'
import { energyNodes, parkAt, parked, streams, wayOf, type EnergyNode } from './energy'
import { itemPose, itemRect, standingOn, wells } from './pose'
import { arrayOf, layOn, roofs, roofSurface } from './roof'
import { houseLoad } from './scales'
import { skyVector } from './sun'

const home = sampleHome(), [ground, upper] = home.levels as [typeof home.levels[0], typeof home.levels[0]]
const node = (kind: EnergyNode['kind'], power: number): EnergyNode => ({ id: kind, kind, power, levelId: 'l0', x: 0, z: 0, h: 1 })
const flows = (...nodes: EnergyNode[]) => Object.fromEntries(streams(nodes, { levelId: 'l0', x: 0, z: 0, h: 1 }, Math.max(0, houseLoad(nodes))).map((s) => [s.id, s.power]))

test('the sun serves the house, then the battery, the car and the grid', () => {
  // 3000 W from the roof, 800 W from the grid; the battery takes 1000 W, the car 2300 W, so the house uses 500 W.
  expect(flows(node('solar', 3000), node('meter', 800), node('battery', 1000), node('ev_charger', 2300)))
    .toEqual({ 'solar>house': 500, 'solar>battery': 1000, 'solar>ev_charger': 1500, 'meter>ev_charger': 800 })
  expect(flows(node('solar', 3000), node('meter', -2500))).toEqual({ 'solar>house': 500, 'solar>meter': 2500 })
  expect(flows(node('solar', 0), node('battery', -700), node('meter', 300))).toEqual({ 'battery>house': 700, 'meter>house': 300 })
  // An inverter needs a little at night.
  expect(streams([node('solar', -20), node('battery', -400), node('meter', 20)], null, 400).map((s) => [s.id, s.power])).toEqual([['battery>house', 400], ['meter>solar', 20]])
  expect(streams([node('solar', 105), { ...node('solar', -5), id: 'other' }], null, 100).map((s) => [s.id, s.power]), 'one inverter feeds another').toEqual([['solar>house', 100], ['solar>other', 5]])
})

test('the house takes as much as its marker says, on the plan or not', () => {
  const of = (kind: DeviceKind, power: number): Device => ({ id: kind, name: '', kind, adapter: 'demo', online: true, lastSeen: null, capabilities: [], state: { power } })
  const plan = { ...home, levels: home.levels.map((l) => ({ ...l, placements: l.placements.filter((p) => p.kind === 'solar').map((p) => ({ ...p, deviceId: 'solar' })) })) }
  const now = (...list: Device[]) => { const e = energyNodes(plan, Object.fromEntries(list.map((d) => [d.id, d])), roofs(plan)); return [e.load, streams(e.nodes, e.hub, e.demand).reduce((a, s) => a + s.power, 0)] }
  expect(now(of('solar', 1000), of('meter', -1000)), 'all of it leaves by a meter nobody has put on the plan').toEqual([0, 0])
  expect(now(of('solar', 1000), of('meter', -400), of('ev_charger', 200))).toEqual([400, 400])
  expect(now(of('solar', 1000))[0], 'nobody measures the house').toBeNull()
  expect(now({ ...of('solar', 1000), online: false }, of('meter', -1200)), 'more leaves than anybody makes').toEqual([null, 0])
  const silent: Device = { ...of('meter', 0), state: {}, capabilities: [{ id: 'power', type: 'number', unit: 'W' }] }
  expect(now(of('solar', 1000), of('plug', 200), silent), 'the meter will tell').toEqual([null, 0])
  // Without a meter nobody knows what leaves.
  expect(now(of('solar', 1000), of('plug', 200))).toEqual([200, 1000])
})

test('what is not on the plan takes its share without a line', () => {
  const hub = { levelId: 'l0', x: 0, z: 0, h: 1 }, all = (placed: EnergyNode[], loose: EnergyNode[]) => Object.fromEntries(streams(placed, hub, 500, loose).map((s) => [s.id + (s.unseen ? '?' : ''), s.power]))
  // The sun of an inverter in the cellar covers the house, so the battery on the plan feeds the car.
  expect(all([node('battery', -1000), node('ev_charger', 1000)], [node('solar', 500)])).toEqual({ 'solar>house?': 500, 'battery>ev_charger': 1000 })
  expect(all([node('solar', 1500)], [node('battery', 600)])).toEqual({ 'solar>house': 500, 'solar>battery?': 600 })
})

const solar = (x: number, y: number, on?: 'roof', rot = 0): Placement => ({ id: 's', deviceId: 'd', kind: 'solar', rot, anchor: { type: 'point', x, y, height: 0, ...(on && { on }) } as Placement['anchor'] })

test.each(['gable', 'flat'] as const)('panels put anywhere on a %s roof lie whole on it', (kind) => {
  const list = roofs({ ...home, roof: kind })
  // On the ridge, at the eaves, at the chimney, in the corner.
  for (const [x, y] of [[5, 4], [5, 7.9], [7.3, 5.9], [2.7, 2.1], [0.2, 0.2]] as const) {
    const item = arrayOf(upper, 1, solar(x, y, 'roof'), list)!, roof = list.find((r) => r.level === 1)!
    expect(item.mount).toBe('roof')
    const tilts = [item, ...itemRect(item)].map((p) => roofSurface(roof, p)?.tilt)
    expect(tilts.every((t) => t !== undefined && t === tilts[0])).toBe(true)
    expect(layOn(roof, item)).toMatchObject({ x: item.x, y: item.y, fits: true })
  }
  expect(itemPose(arrayOf(upper, 1, solar(5, 7, 'roof'), list)!, list).rack > 0).toBe(kind === 'flat')
})

test('panels on the ground stand on a stand and look south, or where they are turned', () => {
  const list = roofs(home), item = arrayOf(ground, 0, solar(-4, 2), list, 20)!, pose = itemPose(item, list)
  expect(item).toMatchObject({ mount: 'ground', rot: -20 })
  // Where the sun stands at noon.
  const south = skyVector(180, 0, 20), front = heading(item.rot)
  expect([front.x, front.y]).toEqual([expect.closeTo(south[0]), expect.closeTo(south[2])])
  expect(pose.roof).toBeNull()
  expect(pose.position.y - (item.d / 2) * Math.sin(pose.rack)).toBeCloseTo(0.45)
  expect(arrayOf(ground, 0, solar(-4, 2, undefined, 45), list, 20)!.rot).toBe(25)
  // Indoors and on a wall it is the inverter.
  expect(arrayOf(ground, 0, solar(3, 4), list)).toBeNull()
})

test('a charging car stands beside its charger, clear of walls and things', () => {
  const charger = ground.placements.find((p) => p.kind === 'ev_charger')!, at = parkAt(ground, charger)!
  expect(at.x).toBeGreaterThan(14.8)
  for (const c of itemRect({ ...at, w: 1.85, d: 4.5 })) expect(c.x > 14.1 && c.x < 18.5).toBe(true)
  const device = (kind: DeviceKind, power: number): Device => ({ id: kind, name: kind, kind, adapter: 'demo', online: true, lastSeen: null, capabilities: [], state: { power } })
  const bound = (p: Placement, power: number, items: Item[] = ground.items) => parked({ ...home, levels: [{ ...ground, items, placements: [{ ...p, deviceId: 'ev_charger' }] }] }, { ev_charger: device('ev_charger', power) }, [])[0]!
  expect(bound(charger, 3700)).toMatchObject({ on: true, item: false, levelId: 'yard:l0', from: { levelId: 'face:l0' } })
  expect(bound(charger, 0).on).toBe(false)
  // Panels in the way send it elsewhere, but not those on the roof over it.
  const free = bound(charger, 3700), panels: Item = { id: 's', kind: 'solar', x: free.x, y: free.z, w: 3.4, d: 1.75, h: 0.1, rot: 0, mount: 'roof' }, garden = home.levels[0]!.items.filter((i) => i.kind !== 'solar')
  expect(bound(charger, 3700, [...garden, panels])).not.toMatchObject({ x: free.x, z: free.z })
  // Nor does it stand in a machine that is no furniture on the plan.
  const machine: Placement = { id: 'm', deviceId: null, kind: 'washer', rot: 0, anchor: { type: 'point', x: free.x, y: free.z, height: 0 } }
  // Before the facade, with room for a car right behind it.
  const front = { ...ground, items: [], openings: [], walls: [[0, 0, 6, 0], [6, 0, 6, 5], [6, 5, 0, 5], [0, 5, 0, 0]].map(([ax, ay, bx, by], i) => ({ id: 'f' + i, a: { x: ax!, y: ay! }, b: { x: bx!, y: by! }, thickness: 0.2 })), rooms: [], placements: [] }
  expect(parkAt(front, { ...charger, roomId: undefined, rot: 0, anchor: { type: 'point', x: 3, y: -0.2, height: 1.1 } })!.y, 'it stays outside').toBeLessThan(0)
  const beside = parked({ ...home, levels: [{ ...ground, placements: [{ ...charger, deviceId: 'ev_charger' }, machine] }] }, { ev_charger: device('ev_charger', 3700) }, [])[0]!
  expect(beside).not.toMatchObject({ x: free.x, z: free.z })
  // The car drawn in the garage is the one a charger in there feeds.
  expect(bound({ ...charger, anchor: { type: 'wall', wallId: 'g-e', offset: 3.4, height: 1.2, side: 1 } }, 3700)).toMatchObject({ item: true, x: 12, levelId: 'l0' })
  // So is the one of a charger that stands on its floor, close to the wall.
  expect(bound({ ...charger, anchor: { type: 'point', x: 11, y: 7.85, height: 0 } }, 3700)).toMatchObject({ item: true, x: 12 })
})

test('a cable goes through no wall', () => {
  const wall = { id: 'f', a: { x: -6, y: 0 }, b: { x: 6, y: 0 }, thickness: 0.3 }, car = (id: string, y: number): Item => ({ id, kind: 'car', x: 0, y, w: 1.85, d: 4.5, h: 1.5, rot: 90 })
  const p: Placement = { id: 'c', deviceId: 'c', kind: 'ev_charger', rot: 0, anchor: { type: 'wall', wallId: 'f', offset: 6, height: 1.2, side: 1 } }
  const of = (items: Item[], side: 1 | -1) => parked({ ...home, levels: [{ ...ground, walls: [wall], openings: [], rooms: [], items, placements: [{ ...p, anchor: { ...p.anchor, side } as Placement['anchor'] }] }] }, {}, [])[0]!.z
  expect([of([car('a', -1.6), car('b', 2.5)], 1), of([car('a', -1.6), car('b', 2.5)], -1)].sort((a, b) => a - b), 'each side has its own').toEqual([-1.6, 2.5])
})

test('a car fits into a narrow garage, and its cable goes to a flap that it reaches', () => {
  const walls = [[0, 0, 3, 0], [3, 0, 3, 6], [3, 6, 0, 6], [0, 6, 0, 0]].map(([ax, ay, bx, by], i) => ({ id: 'g' + i, a: { x: ax!, y: ay! }, b: { x: bx!, y: by! }, thickness: 0.3 }))
  const garage = { ...ground, walls, openings: [], rooms: [], items: [], placements: [] }, box = (side: 1 | -1): Placement => ({ id: 'c', deviceId: 'c', kind: 'ev_charger', rot: 0, anchor: { type: 'wall', wallId: 'g0', offset: 0.9, height: 1.2, side } })
  const inside = ([1, -1] as const).map((side) => parkAt(garage, box(side))).find((at) => at && at.y > 0 && at.x > 0 && at.x < 3)!
  expect(Math.abs(inside.x - 1.5)).toBeLessThan(0.33)
  const thick = walls.map((w) => ({ ...w, a: { x: w.a.x * 1.2, y: w.a.y }, b: { x: w.b.x * 1.2, y: w.b.y }, thickness: 0.4 }))
  const clear = ([1, -1] as const).map((side) => parkAt({ ...garage, walls: thick }, { ...box(side), anchor: { ...box(side).anchor, offset: 1.05 } as Placement['anchor'] })).find((at) => at && at.y > 0 && at.x > 0 && at.x < 3.6)!
  expect(Math.min(...itemRect({ ...clear, w: 1.85, d: 4.5 }).map((c) => Math.min(c.x, 3.6 - c.x, c.y, 6 - c.y))), 'beside the walls and not in them').toBeGreaterThan(0.2)
  const car: Item = { id: 'car', kind: 'car', x: 0, y: 0, w: 2, d: 4, h: 1.5, rot: 0 }, short = { id: 's', a: { x: -2, y: -2 }, b: { x: -2, y: -0.3 }, thickness: 0.2 }
  const port = (list: typeof walls) => parked({ ...home, levels: [{ ...garage, walls: list, items: [car], placements: [{ ...solar(-3, 0), id: 'c', kind: 'ev_charger' }] }] }, {}, [])[0]!.port
  expect(port([])).toEqual({ x: expect.closeTo(-1), y: expect.closeTo(-1.2) })
  expect(port([short]).y, 'not through the wall').toBeGreaterThan(-0.3)
})

test('a car goes up close where the garage is short, and between the posts of a carport', () => {
  const walls = [[0, 0, 3.2, 0], [3.2, 0, 3.2, 5.3], [3.2, 5.3, 0, 5.3], [0, 5.3, 0, 0]].map(([ax, ay, bx, by], i) => ({ id: 'g' + i, a: { x: ax!, y: ay! }, b: { x: bx!, y: by! }, thickness: 0.3 }))
  const none = { ...ground, walls: [], openings: [], rooms: [], items: [], placements: [] }, box = (side: 1 | -1): Placement => ({ id: 'c', deviceId: 'c', kind: 'ev_charger', rot: 0, anchor: { type: 'wall', wallId: 'g0', offset: 1.6, height: 1.2, side } })
  expect(([1, -1] as const).map((side) => parkAt({ ...none, walls }, box(side))).some((at) => at && at.y > 0 && at.y < 5.3 && at.x > 0 && at.x < 3.2)).toBe(true)
  const port: Item = { id: 'p', kind: 'canopy', x: 0, y: 3, w: 3.2, d: 5.6, h: 2.4, rot: 0 }
  for (const x of [0, 1.2, 2.4]) {
    const at = parkAt({ ...none, items: [port] }, { ...solar(x, 0), kind: 'ev_charger' })!, car = itemRect({ ...at, w: 1.85, d: 4.5 })
    for (const q of postSpots(port.w, port.d)) expect(pointInPolygon(toPlan(port, q), car), `charger at ${x}`).toBe(false)
  }
})

test('two chargers side by side get a car each, not one inside the other', () => {
  const charger = (id: string, y: number): Placement => ({ ...solar(0, y), id, kind: 'ev_charger' }), yard = { ...ground, walls: [], openings: [], rooms: [], items: [], placements: [charger('a', 0), charger('b', 1)] }
  const works = (id: string, on: boolean) => ({ id, name: id, kind: 'ev_charger', adapter: 'demo', online: true, lastSeen: null, capabilities: [], state: { power: on ? 7000 : 0 } }) as Device
  const cars = (one: boolean) => parked({ ...home, levels: [{ ...yard, placements: yard.placements.map((p) => ({ ...p, deviceId: p.id })) }] }, { a: works('a', one), b: works('b', true) }, [])
  expect([cars(false)[1]!.x, cars(false)[1]!.z], 'one that rests takes no place').not.toEqual([cars(true)[1]!.x, cars(true)[1]!.z])
  const [a, b] = cars(true).map((c) => itemRect({ x: c.x, y: c.z, rot: c.rot, w: c.w, d: c.d }))
  for (let i = 0; i <= 20; i++) for (let k = 0; k <= 20; k++) expect(pointInPolygon(lerp(lerp(a![0]!, a![1]!, i / 20), lerp(a![3]!, a![2]!, i / 20), k / 20), b!)).toBe(false)
})

test('no car is parked across something longer than it, and nothing standing on the ground is forgotten', () => {
  const charger = { ...solar(0, 0), kind: 'ev_charger' as const }, long: Item = { id: 's', kind: 'solar', x: 0, y: 3, w: 3.4, d: 5.25, h: 0.1, rot: 0, mount: 'ground' }, yard = { ...ground, walls: [], openings: [], rooms: [], placements: [] }
  const at = parkAt({ ...yard, items: [long] }, charger)!, car = itemRect({ ...at, w: 1.85, d: 4.5 })
  for (let i = 0; i <= 20; i++) for (let k = 0; k <= 20; k++) expect(pointInPolygon(lerp(lerp(car[0]!, car[1]!, i / 20), lerp(car[3]!, car[2]!, i / 20), k / 20), itemRect(long))).toBe(false)
  const plan = { ...home, levels: [{ ...ground, placements: [solar(-4, 2)] }, { ...upper, placements: [solar(5, 6, 'roof')] }] }, list = roofs(plan), stand = (i: number) => standingOn(plan, i, list).filter((x) => x.kind === 'solar').map((x) => [x.id, x.mount])
  expect([stand(0), stand(1)]).toEqual([[['s', 'ground']], []])
})

test('stairs open the floor over them only where they lie in it as a whole', () => {
  const stairs = ground.items.find((i) => i.kind === 'stairs')!, room = (x1: number) => ({ polygon: [{ x: 0, y: 0 }, { x: x1, y: 0 }, { x: x1, y: 8 }, { x: 0, y: 8 }], holes: [] })
  expect([wells(ground, room(10)), wells(ground, room(stairs.x)), wells(undefined, room(10))].map((x) => x.length)).toEqual([1, 0, 0])
})

test('power starts at the panels, wherever they are', () => {
  // Without the panel on the gazebo.
  const ground = { ...home.levels[0]!, items: home.levels[0]!.items.filter((i) => i.kind !== 'solar') }
  const list = roofs(home), devices = { d: { id: 'd', name: '', kind: 'solar', adapter: 'demo', online: true, lastSeen: null, capabilities: [], state: { power: 1000 } } as Device }
  const at = (p: Placement, items = upper.items) => energyNodes({ ...home, levels: [ground, { ...upper, items, placements: [p] }] }, devices, list).nodes
  const wall: Placement = { ...solar(0, 0), anchor: { type: 'wall', wallId: 'u-n', offset: 1, height: 1, side: 1 } }
  expect(at(wall).map((n) => [n.panels, n.power])).toEqual([['u12', 500], ['u13', 500]])
  expect(at(solar(5, 6, 'roof'))).toMatchObject([{ panels: 's', power: 1000 }])
  expect(at(wall, [])).toMatchObject([{ power: 1000 }])
})

test.each(['gable', 'flat'] as const)('a stream runs down a wall under a %s roof and round the house, past its windows and never through a room', (kind) => {
  const on = { ...home, roof: kind }, list = roofs(on), roof = 'roof:' + list.findIndex((r) => r.level === 1 && r.main), print = footprints(ground)[0]!
  const from = { levelId: roof, x: 5, z: 6, h: 8 }
  for (const [x, z] of [[-1, 4], [5, -1], [16, 4], [5, 10]] as const) {
    const to = { levelId: 'yard:' + ground.id, x, z, h: 1 }, way = wayOf(on, list, { from, to, toKind: 'ev_charger' })
    expect([way[0], way.at(-1)]).toEqual([from, to])
    const foot = way.findIndex((p) => p.levelId === 'yard:' + ground.id), up = way[foot - 1]!, down = way[foot]!
    expect([up.x, up.z]).toEqual([down.x, down.z])
    for (const l of home.levels) for (const o of l.openings) { const w = l.walls.find((x) => x.id === o.wallId)!, at = projectOnWall(w, { x: down.x, y: down.z }); expect(at.distance > 0.5 || Math.abs(at.offset - o.offset) > o.width / 2).toBe(true) }
    expect(way.slice(foot, -1).every((p) => p.h < 0.1)).toBe(true)
    const steps = way.slice(foot, -1).flatMap((p, i, all) => (all[i + 1] ? Array.from({ length: 50 }, (_, k) => ({ x: p.x + ((all[i + 1]!.x - p.x) * k) / 50, y: p.z + ((all[i + 1]!.z - p.z) * k) / 50 })) : []))
    expect(steps.some((p) => pointInPolygon(p, print))).toBe(false)
  }
  // The house itself is fed right where the wall is: no walk round it.
  const hub = { levelId: ground.id, x: 5, z: 4, h: 1.3 }, home2 = wayOf(on, list, { from, to: hub, toKind: 'house' })
  expect(home2.filter((p) => p.levelId === 'yard:' + ground.id)).toHaveLength(1)
  // Right on the line of the wall there is no way down to follow: it ends all the same.
  for (const x of [5, home2.at(-3)!.x]) for (const z of [home2.at(-3)!.z, 0, 8]) expect(wayOf(on, list, { from: { ...from, x, z }, to: hub, toKind: 'house' }).every((p) => Number.isFinite(p.x + p.z + p.h))).toBe(true)
})

test('goes round every house in between, and stays in the basement', () => {
  const box = (id: string, x: number, y: number) => [[x, y], [x + 4, y], [x + 4, y + 4], [x, y + 4]].map(([a, b], i, all) => ({ id: id + i, a: { x: a!, y: b! }, b: { x: all[(i + 1) % 4]![0]!, y: all[(i + 1) % 4]![1]! }, thickness: 0.3 }))
  const level = { ...ground, walls: [...box('a', 0, 0), ...box('b', 8, 0), ...box('c', 16, 0)], openings: [], items: [], placements: [], rooms: [] }
  const cellar = { ...level, id: 'cellar', kind: 'basement' as const, elevation: -2.7 }, on = { ...home, levels: [cellar, level] }
  const prints = footprints(level), hits = (way: { x: number; z: number }[], print: { x: number; y: number }[]) => way.slice(1).some((p, i) => Array.from({ length: 200 }, (_, k) => k / 200).some((t) => pointInPolygon({ x: way[i]!.x + (p.x - way[i]!.x) * t, y: way[i]!.z + (p.z - way[i]!.z) * t }, print)))
  const yard = (x: number, z: number) => ({ levelId: 'yard:' + level.id, x, z, h: 1 }), room = (l: string, x: number, z: number) => ({ levelId: l, x, z, h: 1 })
  expect(prints.every((p) => !hits(wayOf(on, [], { from: yard(-2, 2), to: yard(22, 2), toKind: 'ev_charger' }), p))).toBe(true)
  // From one house into another: not through the one between them.
  expect(prints.map((p) => hits(wayOf(on, [], { from: room(level.id, 2, 2), to: room(level.id, 18, 2), toKind: 'battery' }), p))).toEqual([true, false, true])
  expect(wayOf(on, [], { from: room('cellar', 1, 1), to: room('cellar', 3, 3), toKind: 'battery' }).every((p) => p.levelId === 'cellar')).toBe(true)
})

test('without a place for the house its share is still taken, and the rest is drawn', () => {
  const s = streams([node('solar', 3000), node('ev_charger', 2300)], null, 700)
  expect(s.filter((x) => !x.unseen).map((x) => [x.id, x.power])).toEqual([['solar>ev_charger', 2300]])
})

test('two chargers at work do not share one car', () => {
  const at = (id: string, x: number): Placement => ({ ...solar(x, 12), id, deviceId: id, kind: 'ev_charger' })
  const yard = { ...ground, items: [{ id: 'car', kind: 'car', x: 14, y: 12, w: 1.85, d: 4.5, h: 1.5, rot: 0 }], placements: [at('a', 12), at('b', 16)] }
  const works = (id: string): Device => ({ id, name: '', kind: 'ev_charger', adapter: 'demo', online: true, lastSeen: null, capabilities: [], state: { power: 7000 } })
  const cars = parked({ ...home, levels: [yard] }, { a: works('a'), b: works('b') }, [])
  expect(cars.filter((c) => c.item)).toHaveLength(1)
})
