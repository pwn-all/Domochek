import { expect, test } from 'vitest'
import { houseWalls } from '../lib/geometry'
import { sampleHome } from '../lib/sample'
import type { Home, Placement } from '../lib/types'
import { lookAt } from './look'
import { arrayOf } from './roof'
import { hung } from './runtime'
import { DEVICE_KINDS, FITS } from '../lib/catalog'
import { isOutdoors, itemOutdoors, lawnAt, lotOf, nearHome, spotOf, zoneOf } from './yard'

const home = sampleHome(), ground = home.levels[0]!
const bare: Home = { ...home, levels: home.levels.map((l) => ({ ...l, items: [], placements: [], walls: houseWalls(l.walls) })) }
const at = (x: number, y: number): Placement => ({ id: 'x', deviceId: null, kind: 'weather', rot: 0, anchor: { type: 'point', x, y, height: 1 } })
const withThing = (p: Placement) => ({ ...bare, levels: bare.levels.map((l, i) => (i ? l : { ...l, placements: [p] })) })

test('the yard grows with what stands in it, up to a limit', () => {
  const lot = lotOf(bare)!
  expect(lotOf(withThing(at(5, 4)))).toEqual(lot)
  expect(lotOf(withThing(at(5, lot.y1 + 2)))).toEqual({ ...lot, y1: lot.y1 + 3 })
  expect(nearHome(bare, { x: 5, y: lot.y1 + 2 })).toEqual({ x: 5, y: lot.y1 + 2 })
  for (const kind of ['house', 'apartment'] as const) expect(nearHome({ ...bare, kind }, { x: 5, y: -471 }), 'a tap near the horizon').toEqual({ x: 5, y: lot.y0 - 3 })
  expect(lotOf(withThing(at(-500, 4)))!.x0).toBe(lot.x0 - 12)
  const camera: Placement = { ...at(5, lot.y1), kind: 'camera', camera: { fov: 90, range: 6, tiltDeg: 15 } }
  expect(lotOf(withThing(camera))!.y1).toBeCloseTo(lot.y1 + 6)
  expect(lotOf(withThing({ ...camera, rot: 25 }))!.y1, 'also when it looks a little aside').toBeGreaterThan(lot.y1 + 5.9)
  expect(lotOf({ ...bare, kind: 'apartment' })).toBeNull()
  // A fence says where the grounds end.
  expect(lotOf({ ...bare, levels: [{ ...ground, items: [], placements: [] }] })).toEqual({ x0: -7.1, y0: -5.1, x1: 19.1, y1: 14.6 })
})

test('grounds without a house yet are a yard round their fence, or round what stands there', () => {
  const corners = [[20, 20], [40, 20], [40, 40], [20, 40]] as const
  const fence = corners.map(([x, y], i) => ({ id: 'f' + i, a: { x, y }, b: { x: corners[(i + 1) % 4]![0], y: corners[(i + 1) % 4]![1] }, thickness: 0.08, fence: 1.6 }))
  const grounds = (over: Partial<typeof ground>): Home => ({ ...bare, levels: [{ ...ground, walls: [], openings: [], rooms: [], items: [], placements: [], ...over }] })
  expect(lotOf(grounds({ walls: fence }))).toEqual({ x0: 19.4, y0: 19.4, x1: 40.6, y1: 40.6 })
  expect(lawnAt(grounds({ walls: fence }), { x: 24, y: 30 }), 'a mower has a lawn there').not.toBeNull()
  const gazebo = { id: 'g', kind: 'gazebo', x: 25, y: 30, rot: 0, w: 4, d: 4, h: 2.2 }
  expect(lotOf(grounds({ items: [gazebo], placements: [at(35, 30)] }))).toEqual({ x0: 22, y0: 27, x1: 36, y1: 33 })
  expect(lotOf(grounds({}))).toBeNull()
  // The first wall does not take the ground away from under what stands there.
  const tree = { id: 't', kind: 'tree', x: 12, y: 0, rot: 0, w: 2, d: 2, h: 4 }
  expect(lotOf(grounds({ items: [tree], walls: [{ id: 'w', a: { x: 0, y: 0 }, b: { x: 5, y: 0 }, thickness: 0.3 }] }))).toEqual({ x0: -3, y0: -3, x1: 14, y1: 3 })
})

test('inside a fence without a house everything is outside, in an unfinished house nothing is', () => {
  const fence = { ...ground, walls: ground.walls.filter((w) => w.fence), openings: [], rooms: [] }, open = { ...ground, walls: houseWalls(ground.walls).slice(0, 3), openings: [], rooms: [] }
  const sun: Placement = { ...at(3, 3), kind: 'solar' }, seen = (l: typeof ground) => [isOutdoors(l, sun), itemOutdoors(l, { x: 3, y: 3 }), spotOf(l, sun), arrayOf(l, 0, sun, [])?.mount]
  expect(seen(fence)).toEqual([true, true, 'ground', 'ground'])
  expect(seen(open), 'only an inverter stands in a room').toEqual([false, false, 'floor', 'ground'])
  expect(arrayOf({ ...open, walls: [] }, 0, sun, [])?.mount, 'panels in a garden without a house yet').toBe('ground')
})

test('a floor keeps its rooms and door sensors, the yard gets the rest', () => {
  const out = Object.fromEntries(ground.placements.map((p) => [p.id, isOutdoors(ground, p)]))
  expect(out).toMatchObject({ 'p-weather': true, 'p-cam': true, 'p-cam3': true, 'p-gate2': true, 'p-door': false, 'p-climate': false, 'p-lamp': false })
  expect(itemOutdoors(ground, ground.items.find((i) => i.kind === 'tree')!)).toBe(true)
  expect(itemOutdoors(ground, ground.items.find((i) => i.kind === 'car')!)).toBe(false)
  // Without closed walls there is no inside, so nothing may vanish.
  expect(isOutdoors({ ...ground, walls: [], rooms: [] }, at(-3, -3))).toBe(false)
  const top: Placement = { ...at(3, 3), anchor: { type: 'point', x: 3, y: 3, height: 3, on: 'roof' } }
  expect(isOutdoors({ ...ground, walls: [], rooms: [] }, top), 'a roof over no rooms, such as a canopy').toBe(true)
})

test('what is offered first depends on what was tapped', () => {
  const yard = at(-3, -3), of = (id: string) => spotOf(ground, ground.placements.find((p) => p.id === id)!)
  expect([spotOf(ground, yard), spotOf(ground, { ...yard, anchor: { ...yard.anchor, on: 'roof' } as Placement['anchor'] }), of('p-cam'), of('p-climate'), of('p-lamp'), of('p-gate2')]).toEqual(['ground', 'roof', 'facade', 'wall', 'floor', 'fence'])
  // Every type has a place where it comes first, apart from the one for the rest.
  expect(Object.keys(DEVICE_KINDS).filter((k) => !Object.values(FITS).flat().some((x) => x === k))).toEqual(['other'])
})

test('a sensor above the cut slides down to it, one that hangs on nothing stays', () => {
  expect(hung(2.2, true, { limit: 1.58 })).toBe(1.58)
  expect(hung(1.5, true, { limit: 1.58 })).toBe(1.5)
  expect(hung(2.2, false, { limit: 1.58 })).toBe(2.2)
  expect(hung(2.2, true, {})).toBe(2.2)
})

test('a canopy and what is on it are looked at from outside, where its roof is', () => {
  const canopy = { id: 'c', kind: 'canopy', x: 5, y: 4, rot: 0, w: 4, d: 4, h: 2.5 }, camera = { ...at(5, 4), kind: 'camera', anchor: { type: 'point', x: 5, y: 4, height: 2.6, on: 'roof' } } as Placement
  // Three walls make no room.
  const open: Home = { ...bare, levels: [{ ...ground, walls: houseWalls(ground.walls).slice(0, 3), openings: [], rooms: [], items: [canopy], placements: [camera] }] }
  expect(lookAt(open, { type: 'placement', id: 'x' })!.levelId).toBeNull()
  expect(lookAt(open, { type: 'item', id: 'c' })!.levelId).toBeNull()
})

test('a camera on the roof of a single storey sees the yard', () => {
  const p = { ...at(5, 4), kind: 'camera', camera: { fov: 90, range: 9, tiltDeg: 15 }, anchor: { type: 'point', x: 5, y: 4, height: 5, on: 'roof' } } as Placement
  const [eye, ...edge] = zoneOf({ ...ground, placements: [p] }, p)!
  expect(Math.min(...edge.map((q) => Math.hypot(q.x - eye!.x, q.y - eye!.y))), 'no wall of the storey below stops it').toBeGreaterThan(8.9)
})
