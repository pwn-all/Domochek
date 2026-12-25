import { expect, test } from 'vitest'
import { houseWalls } from '../lib/geometry'
import { sampleHome } from '../lib/sample'
import type { Home, Placement } from '../lib/types'
import { hung } from './runtime'
import { DEVICE_KINDS, FITS } from '../lib/catalog'
import { isOutdoors, itemOutdoors, lotOf, nearHome, spotOf } from './yard'

const home = sampleHome(), ground = home.levels[0]!
const bare: Home = { ...home, levels: home.levels.map((l) => ({ ...l, items: [], placements: [], walls: houseWalls(l.walls) })) }
const at = (x: number, y: number): Placement => ({ id: 'x', deviceId: null, kind: 'weather', rot: 0, anchor: { type: 'point', x, y, height: 1 } })
const withThing = (p: Placement) => ({ ...bare, levels: bare.levels.map((l, i) => (i ? l : { ...l, placements: [p] })) })

test('the yard grows with what stands in it, up to a limit', () => {
  const lot = lotOf(bare)!
  expect(lotOf(withThing(at(5, 4)))).toEqual(lot)
  expect(lotOf(withThing(at(5, lot.y1 + 2)))).toEqual({ ...lot, y1: lot.y1 + 3 })
  expect(nearHome(bare, { x: 5, y: lot.y1 + 2 })).toEqual({ x: 5, y: lot.y1 + 2 })
  expect(nearHome(bare, { x: 5, y: -471 }), 'a tap near the horizon').toEqual({ x: 5, y: lot.y0 - 3 })
  expect(lotOf(withThing(at(-500, 4)))!.x0).toBe(lot.x0 - 12)
  const camera: Placement = { ...at(5, lot.y1), kind: 'camera', camera: { fov: 90, range: 6, tiltDeg: 15 } }
  expect(lotOf(withThing(camera))!.y1).toBeCloseTo(lot.y1 + 6)
  expect(lotOf({ ...bare, kind: 'apartment' })).toBeNull()
  // A fence says where the grounds end.
  expect(lotOf({ ...bare, levels: [{ ...ground, items: [], placements: [] }] })).toEqual({ x0: -7.1, y0: -5.1, x1: 19.1, y1: 14.6 })
})

test('a floor keeps its rooms and door sensors, the yard gets the rest', () => {
  const out = Object.fromEntries(ground.placements.map((p) => [p.id, isOutdoors(ground, p)]))
  expect(out).toMatchObject({ 'p-weather': true, 'p-cam': true, 'p-cam3': true, 'p-gate2': true, 'p-door': false, 'p-climate': false, 'p-lamp': false })
  expect(itemOutdoors(ground, ground.items.find((i) => i.kind === 'tree')!)).toBe(true)
  expect(itemOutdoors(ground, ground.items.find((i) => i.kind === 'car')!)).toBe(false)
  // Without closed walls there is no inside, so nothing may vanish.
  expect(isOutdoors({ ...ground, walls: [], rooms: [] }, at(-3, -3))).toBe(false)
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
