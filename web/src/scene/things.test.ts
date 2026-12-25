import { describe, expect, test } from 'vitest'
import { contourAt, contours, footprints, heading, pointInPolygon } from '../lib/geometry'
import { sampleHome } from '../lib/sample'
import type { Level, Placement } from '../lib/types'
import { bodyAt, coveredOpening, MOWER, standsOf, trackOf } from './things'
import { lawnAt } from './yard'

const [ground, upper] = sampleHome().levels as [Level, Level]
const place = (kind: Placement['kind'], x: number, y: number, over: Partial<Placement> = {}): Placement => ({ id: 'x', deviceId: null, kind, rot: 0, anchor: { type: 'point', x, y, height: 0.85 }, ...over })
const standing = (level: Level, p: Placement) => standsOf({ ...level, placements: [p] }).get('x')!

describe('where devices stand', () => {
  const stands = standsOf(ground)
  test('a device beside the same thing in the furniture is that thing', () => {
    expect(stands.get('p-tv')?.item?.id).toBe('i3')
    expect(stands.get('p-oven')?.item?.id).toBe('i15')
    // One piece of furniture is one device.
    const two = standsOf({ ...ground, placements: [place('tv', 2.6, 7.6, { id: 'a' }), place('tv', 2.7, 7.6, { id: 'b' })] })
    expect([two.get('a')?.item?.id, two.get('b')?.item]).toEqual(['i3', undefined])
  })
  test('small ones stand on the worktop under them, or on a cabinet of their own', () => {
    expect(stands.get('p-microwave')).toMatchObject({ y: 0.9, cabinet: false })
    expect(standing(ground, place('microwave', 3, 5.9))).toMatchObject({ y: 0.9, cabinet: true })
    expect(standing(ground, place('washer', 3, 5.9))).toMatchObject({ x: 3, z: 5.9, y: 0, rot: 0 })
  })
  test('large ones back against the wall they were put next to and look into the room', () => {
    const s = standsOf(upper).get('p-washer')!
    expect(s.z).toBeCloseTo(4.4 + 0.075 + 0.29 + 0.01)
    expect(heading(s.rot).y).toBeCloseTo(1)
    expect(standing(upper, place('washer', 8.95, 4.8, { rot: 45 })).rot).toBe(45)
  })
  test('nothing hovers: seen from any anchor, a body reaches down to the floor', () => {
    for (const kind of ['washer', 'dishwasher', 'stove', 'heater', 'planter', 'vacuum', 'dehumidifier', 'freshener', 'feeder', 'litter_box', 'mower', 'sprinkler', 'microwave', 'coffee_machine', 'media', 'appliance'] as const) {
      const g = bodyAt(kind, 1.1)!
      g.computeBoundingBox()
      expect(g.boundingBox!.min.y, kind).toBeCloseTo(-1.1, 1)
    }
  })
  test('blinds hang in front of the window they were put at', () => {
    expect(coveredOpening(ground, ground.placements.find((p) => p.id === 'p-blinds')!)).toMatchObject({ opening: { id: 'o1' }, x: 2 })
    expect(coveredOpening(ground, place('cover', 3, 4))).toBeNull()
  })
})

test('the robot sweeps its room, goes round the furniture and comes home', () => {
  const stands = standsOf(ground), dock = stands.get('p-vacuum')!, at = { x: dock.x, y: dock.z }
  const room = contourAt(contours(ground), at)!.polygon
  const track = trackOf(room, ground, [...stands].filter(([id]) => id !== 'p-vacuum').map(([, s]) => s), at)!
  expect(track.loop.length).toBeGreaterThan(80)
  expect([track.loop[0], track.loop.at(-1)]).toEqual([at, at])
  const sofa = ground.items.find((i) => i.kind === 'coffee_table')!
  for (const p of track.loop) {
    expect(pointInPolygon(p, room)).toBe(true)
    expect(Math.abs(p.x - sofa.x) < sofa.w / 2 && Math.abs(p.y - sofa.y) < sofa.d / 2).toBe(false)
  }
  const steps = track.loop.slice(2, -1).map((p, i) => Math.hypot(p.x - track.loop[i + 1]!.x, p.y - track.loop[i + 1]!.y))
  expect(Math.max(...steps)).toBeLessThan(0.4)
  expect(track.home({ x: 1, y: 5.5 }).at(-1)).toEqual(at)
  expect(trackOf([{ x: 0, y: 0 }, { x: 0.5, y: 0 }, { x: 0.5, y: 0.5 }], { items: [] }, [], { x: 0.2, y: 0.2 })).toBeNull()
})

test('a mower keeps to the lawn: not into the house, over the fence or through the pond', () => {
  const home = sampleHome(), stands = standsOf(ground), dock = stands.get('p-mower')!, at = { x: dock.x, y: dock.z }, lawn = lawnAt(home, at)!
  const fences = ground.walls.filter((w) => w.fence), pond = ground.items.find((i) => i.kind === 'pond')!
  const track = trackOf(lawn, ground, [...stands].filter(([id]) => id !== 'p-mower').map(([, s]) => s), at, [...footprints(ground), ...fences.map((w) => [w.a, w.b])], MOWER)!
  expect(track.loop.length).toBeGreaterThan(150)
  for (const p of track.loop.slice(1, -1)) {
    expect(contourAt(contours(ground), p)).toBeFalsy()
    expect(p.x).toBeGreaterThan(-6.5 + MOWER)
    expect(Math.abs(p.x - pond.x) < pond.w / 2 && Math.abs(p.y - pond.y) < pond.d / 2).toBe(false)
  }
  expect(lawnAt({ ...home, kind: 'apartment' }, at)).toBeNull()
})

test('nothing with a front looks into a wall, wherever it is put', () => {
  const wall = (id: string, ax: number, ay: number, bx: number, by: number) => ({ id, a: { x: ax, y: ay }, b: { x: bx, y: by }, thickness: 0.1 })
  // A passage only a metre wide, 3 m long.
  const level: Level = { ...ground, items: [], openings: [], placements: [], walls: [wall('n', 0, 0, 1.05, 0), wall('e', 1.05, 0, 1.05, 3.1), wall('s', 1.05, 3.1, 0, 3.1), wall('w', 0, 3.1, 0, 0)] }
  // In its corner a wall is nearer, but there would be half a metre left to stand in.
  const corner = standing(level, place('coffee_machine', 0.8, 2.75))
  expect([corner.rot, corner.cabinet].join()).toBe('180,true')
  expect([corner.x, corner.z]).toEqual([expect.closeTo(0.69), expect.closeTo(2.79)])
  for (const kind of ['coffee_machine', 'washer', 'microwave'] as const)
    for (let x = 0.3; x < 0.9; x += 0.2) for (let y = 0.3; y < 3; y += 0.2) {
      const s = standing(level, place(kind, x, y)), way = heading(s.rot)
      // Along the passage there is always more room than across it.
      expect(Math.abs(way.y), `${kind} at ${x}, ${y}`).toBeGreaterThan(0.9)
    }
  // Where there is room across, a door in the end wall is kept free.
  const door = { id: 'o', wallId: 's', kind: 'door' as const, offset: 0.5, width: 0.8, height: 2, sill: 0 }
  expect(Math.abs(heading(standing({ ...level, openings: [door], walls: level.walls.map((w) => (w.id === 'w' ? { ...w, a: { x: -0.2, y: 3.1 }, b: { x: -0.2, y: 0 } } : w)) }, place('coffee_machine', 0.8, 2.75)).rot).x)).toBeCloseTo(1)
  // On a desk that has its front at the wall itself, and on a table that has none.
  const desk = { id: 'd', kind: 'desk', x: 0.5, y: 2.7, rot: 0, w: 0.95, d: 0.7, h: 0.75 }
  expect(standing({ ...level, items: [desk] }, place('coffee_machine', 0.5, 2.7)).rot).toBe(180)
  expect(heading(standing({ ...level, items: [{ ...desk, kind: 'dining_table' }] }, place('coffee_machine', 0.5, 2.9)).rot).y).toBeCloseTo(-1)
})
