import { describe, expect, test } from 'vitest'
import { contourAt, contours, footprints, heading, lerp, pointInPolygon } from '../lib/geometry'
import { sampleHome } from '../lib/sample'
import type { Level, Placement, Pt } from '../lib/types'
import { barriers, bodyAt, coveredOpening, MOWER, standsOf, trackOf } from './things'
import { lawnAt } from './yard'

const [ground, upper] = sampleHome().levels as [Level, Level]
const place = (kind: Placement['kind'], x: number, y: number, over: Partial<Placement> = {}): Placement => ({ id: 'x', deviceId: null, kind, rot: 0, anchor: { type: 'point', x, y, height: 0.85 }, ...over })
const standing = (level: Level, p: Placement) => standsOf({ ...level, placements: [p] }).get('x')!

/** A room of 6 by 5 m with a wall at x = 3 from its side down to `end`. */
const split = (end: number, openings: Level['openings'] = []): Level => {
  const wall = (id: string, ax: number, ay: number, bx: number, by: number) => ({ id, a: { x: ax, y: ay }, b: { x: bx, y: by }, thickness: 0.15 })
  return { ...ground, items: [], placements: [], rooms: [], openings, walls: [wall('n', 0, 0, 6, 0), wall('e', 6, 0, 6, 5), wall('s', 6, 5, 0, 5), wall('w', 0, 5, 0, 0), wall('p', 3, 0, 3, end)] }
}

describe('where devices stand', () => {
  const stands = standsOf(ground)
  test('a device beside the same thing in the furniture is that thing', () => {
    expect(stands.get('p-tv')?.item?.id).toBe('i3')
    expect(stands.get('p-oven')?.item?.id).toBe('i15')
    // One piece of furniture is one device.
    const two = standsOf({ ...ground, placements: [place('tv', 2.6, 7.6, { id: 'a' }), place('tv', 2.7, 7.6, { id: 'b' })] })
    expect([two.get('a')?.item?.id, two.get('b')?.item]).toEqual(['i3', undefined])
    // Nor does it reach through the wall into the next room.
    const machine = { id: 'm', kind: 'washing_machine', x: 2.625, y: 2.5, w: 0.6, d: 0.6, h: 0.85, rot: 0 }, rooms = { ...split(5), items: [machine] }
    expect([standing(rooms, place('washer', 2.2, 2.5)).item?.id, standing(rooms, place('washer', 3.35, 2.5)).item]).toEqual(['m', undefined])
  })
  test('a heat pump on brackets hangs where it was put, any other stands on the ground', () => {
    const at = (height: number) => standing(split(5), place('heat_pump', 0, 0, { anchor: { type: 'wall', wallId: 'n', offset: 1.5, height, side: 1 } })), pump = (height: number) => at(height).y
    expect([at(2.2).lifted, at(0.5).lifted], 'it comes down with a wall that is cut').toEqual([true, false])
    expect([pump(1), pump(2.2)]).toEqual([0, expect.closeTo(1.7)])
  })
  test('small ones stand on the worktop under them, or on a cabinet of their own', () => {
    expect(stands.get('p-microwave')).toMatchObject({ y: 0.9, cabinet: false })
    expect(standing(ground, place('microwave', 3, 5.9))).toMatchObject({ y: 0.9, cabinet: true })
    const dresser = { id: 'd', kind: 'dresser', x: 3, y: 5.9, w: 1, d: 0.45, h: 0.85, rot: 0 }
    expect(standing({ ...ground, items: [dresser] }, place('media', 3, 5.9))).toMatchObject({ y: 0.85 })
    expect(standing(ground, place('washer', 3, 5.9))).toMatchObject({ x: 3, z: 5.9, y: 0, rot: 0 })
    const dryer = place('dryer', 3, 5.9, { anchor: { type: 'point', x: 3, y: 5.9, height: 1.7 } })
    expect(standsOf({ ...ground, placements: [dryer, place('washer', 3, 5.9, { id: 'w' })] }).get('x')!.y, 'on the washing machine').toBeCloseTo(0.85)
    expect(standing(ground, dryer).y, 'there is nothing under it').toBe(0)
    // The tap on the wall was higher than the dryer that was put on it later.
    const hung = place('washer', 0, 0, { id: 'w', anchor: { type: 'wall', wallId: 'p', offset: 2.5, height: 1.9, side: 1 } }), foot = standsOf({ ...split(5), placements: [hung] }).get('w')!
    const both = standsOf({ ...split(5), placements: [hung, place('dryer', foot.x, foot.z, { anchor: { type: 'point', x: foot.x, y: foot.z, height: 1.7 } })] })
    expect([both.get('w')!.y, both.get('x')!.y]).toEqual([0, expect.closeTo(0.85)])
    // Near a partition each of them alone would keep another distance from it.
    const wide = { ...split(2.82), placements: [place('washer', 2, 2, { id: 'w' }), place('dryer', 2, 2, { anchor: { type: 'point', x: 2, y: 2, height: 1.7 } })] }, pile = standsOf(wide)
    expect(pile.get('x')).toMatchObject({ x: pile.get('w')!.x, z: pile.get('w')!.z, rot: pile.get('w')!.rot, y: expect.closeTo(0.85) })
    const washer = { id: 'm', kind: 'washing_machine', x: 3, y: 3, w: 0.6, d: 0.58, h: 0.85, rot: 0 } as const, on = (x: number, height: number) => standing({ ...ground, items: [washer] }, place('dryer', x, 3, { anchor: { type: 'point', x, y: 3, height } })).y
    expect([on(3.1, 0.85), on(3.8, 0.85), on(3.1, 0.3)], 'put on its top, beside it, or before it').toEqual([0.85, 0, 0])
    const onWall = (id: string, kind: Placement['kind'], height: number, side: 1 | -1) => place(kind, 0, 0, { id, anchor: { type: 'wall', wallId: 'p', offset: 2.5, height, side } })
    // One that stands away from its wall keeps the dryer on itself.
    const away = { ...washer, x: 3, y: 1.1 }, up = standing({ ...split(0), walls: split(0).walls.slice(0, 4), items: [away] }, place('dryer', 3, 0.85))
    expect([up.x, up.z, up.y]).toEqual([3, 1.1, 0.85])
    const pair = (side: 1 | -1) => standsOf({ ...split(5), placements: [onWall('x', 'dryer', 1.7, 1), onWall('w', 'washer', 0.85, side)] }).get('x')!.y
    expect([pair(1), pair(-1)], 'the machine behind the wall carries nothing').toEqual([expect.closeTo(0.85), 0])
  })
  test('large ones back against the wall they were put next to and look into the room', () => {
    const s = standsOf(upper).get('p-washer')!
    expect(s.z).toBeCloseTo(4.4 + 0.075 + 0.29 + 0.01)
    expect(heading(s.rot).y).toBeCloseTo(1)
    expect(standing(upper, place('washer', 8.95, 4.8, { rot: 45 })).rot).toBe(45)
  })
  test('a heater hangs as high as somebody has put it', () => {
    const wall = ground.walls[0]!, hung = (height: number) => standing(ground, place('heater', 0, 0, { anchor: { type: 'wall', wallId: wall.id, offset: 1, height, side: 1 } })).y
    expect([hung(1.4), hung(0.35), hung(0.1)]).toEqual([1.4, 0.35, 0.275])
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
    // Their controller hangs inside on the next piece of the wall, which was drawn the other way.
    const wall = (id: string, from: number, to: number) => ({ id, a: { x: from, y: 0 }, b: { x: to, y: 0 }, thickness: 0.2 })
    const level: Level = { ...ground, items: [], walls: [wall('a', 0, 3), wall('b', 6, 3)], openings: [{ id: 'o', wallId: 'b', kind: 'window', offset: 2, width: 1, height: 1.2, sill: 0.9 }] }
    expect(coveredOpening(level, place('cover', 0, 0, { anchor: { type: 'wall', wallId: 'a', offset: 2.95, height: 2, side: -1 } }))).toMatchObject({ x: 4, z: expect.closeTo(0.14) })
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
  // A dock at the far end of a hall, behind a cupboard from everything near the corner.
  const hall = [{ x: 0, y: 0 }, { x: 24, y: 0 }, { x: 24, y: 4 }, { x: 0, y: 4 }]
  expect(trackOf(hall, { items: [{ id: 'c', kind: 'wardrobe', x: 21, y: 2, w: 0.6, d: 3.9, h: 2, rot: 0 }] }, [], { x: 23, y: 2 })).not.toBeNull()
  expect(trackOf([{ x: 0, y: 0 }, { x: 0.5, y: 0 }, { x: 0.5, y: 0.5 }], { items: [] }, [], { x: 0.2, y: 0.2 })).toBeNull()
})

test('the robot leaves its dock beside the cupboard before it, not through it', () => {
  const room = [{ x: 0, y: 0 }, { x: 5, y: 0 }, { x: 5, y: 5 }, { x: 0, y: 5 }], dock = { x: 2.5, y: 0.38 }
  const from = (w: number, y = 0.9) => trackOf(room, { items: [{ id: 'c', kind: 'dresser', x: 2.5, y, rot: 0, w, d: 0.6, h: 1 }] }, [], dock)
  /** Whether a way goes over the cupboard of 3 m by 0.6 m. */
  const through = (way: Pt[]) => way.some((p, i) => i > 0 && Array.from({ length: 21 }, (_, k) => lerp(way[i - 1]!, p, k / 20)).some((q) => Math.abs(q.x - 2.5) < 1.5 && Math.abs(q.y - 0.9) < 0.3))
  const track = from(3)!
  expect([track.loop[0], track.loop.at(-1)]).toEqual([dock, dock])
  expect([track.loop, track.home({ x: 2.5, y: 3 })].map(through)).toEqual([false, false])
  expect(from(5), 'there is no way out').toBeNull()
  expect(from(1, 0.4), 'under a table it is not shut in').not.toBeNull()
})

test('the robot goes round a wall that ends inside the room, and through a door in it', () => {
  /** Where it crosses the line of the wall. */
  const crossings = (level: Level) => trackOf(contours(level)[0]!.polygon, level, [], { x: 1, y: 1 }, barriers(level))!.loop.flatMap((p, i, all) => (i && (p.x - 3) * (all[i - 1]!.x - 3) < 0 ? [(p.y + all[i - 1]!.y) / 2] : []))
  const round = crossings(split(3))
  expect(round.length).toBeGreaterThan(0)
  expect(Math.min(...round)).toBeGreaterThan(3)
  const door = crossings(split(4.5, [{ id: 'o', wallId: 'p', kind: 'door', offset: 2, width: 0.8, height: 2.1, sill: 0 }]))
  expect([door.length > 0, Math.min(...door) > 1.6, Math.max(...door) < 2.4]).toEqual([true, true, true])
})

test('nor does it go through a wall in a hall where its rows are far apart', () => {
  const hall = [{ x: 0, y: 0 }, { x: 48, y: 0 }, { x: 48, y: 6 }, { x: 0, y: 6 }], wall = [{ x: 24, y: 0 }, { x: 24, y: 4 }]
  const { loop } = trackOf(hall, { items: [] }, [], { x: 2, y: 1 }, [wall])!
  const over = loop.flatMap((p, i) => (i && (p.x - 24) * (loop[i - 1]!.x - 24) < 0 ? [p.y] : []))
  expect(over.length).toBeGreaterThan(0)
  expect(Math.min(...over)).toBeGreaterThan(4)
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
