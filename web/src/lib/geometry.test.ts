import { sampleHome } from './sample'
import { describe, expect, it } from 'vitest'
import { assignRooms, contourAt, contours, covers, fitOpening, footprints, heading, placementPose, polygonArea, roomOf, spotIn, visibility, wallOutline } from './geometry'
import type { Home, Level, Wall } from './types'

const wall = (id: string, x1: number, y1: number, x2: number, y2: number, thickness = 0.2): Wall => ({ id, a: { x: x1, y: y1 }, b: { x: x2, y: y2 }, thickness })
const level = (walls: Wall[], extra: Partial<Level> = {}): Level => ({
  id: 'l', name: '', kind: 'floor', elevation: 0, height: 2.7, walls, openings: [], rooms: [], items: [], placements: [], ...extra,
})
const box = [wall('n', 0, 0, 6, 0), wall('e', 6, 0, 6, 4), wall('s', 6, 4, 0, 4), wall('w', 0, 4, 0, 0)]

describe('contours', () => {
  it('finds one room in a box and none in an open shape', () => {
    expect(contours(level(box)).map((c) => c.area)).toEqual([24])
    expect(contours(level(box.slice(1)))).toEqual([])
  })
  it('splits at a T-junction even though the outer walls are single segments', () => {
    const areas = contours(level([...box, wall('mid', 2, 0, 2, 4)])).map((c) => c.area).sort((a, b) => a - b)
    expect(areas[0]).toBeCloseTo(8)
    expect(areas[1]).toBeCloseTo(16)
  })
  it('ignores a dangling partition and crossing overshoot', () => {
    expect(contours(level([...box, wall('stub', 3, 0, 3, 2)]))).toHaveLength(1)
    expect(contours(level([...box, wall('over', 3, -1, 3, 5)]))).toHaveLength(2)
  })
  it('attaches labels by anchor and keeps the label id', () => {
    const l = level([...box, wall('mid', 2, 0, 2, 4)], { rooms: [{ id: 'k', type: 'kitchen', name: 'Kitchen', anchor: { x: 1, y: 1 } }] })
    const list = contours(l)
    expect(contourAt(list, { x: 1.5, y: 3 })?.id).toBe('k')
    expect(contourAt(list, { x: 4, y: 2 })?.label).toBeUndefined()
  })
  it('tells rooms without a name apart, in a room and from floor to floor', () => {
    // Two triangles that share their first corner and their size.
    const halves = contours(level([wall('n', 0, 0, 4, 0), wall('e', 4, 0, 4, 4), wall('s', 4, 4, 0, 4), wall('w', 0, 4, 0, 0), wall('d', 0, 0, 4, 4)]))
    expect(new Set(halves.map((c) => c.id)).size).toBe(2)
    expect(contours(level(box))[0]!.id).not.toBe(contours(level(box, { id: 'up' }))[0]!.id)
  })
  it('returns one footprint per building', () => {
    const garage = [wall('a', 8, 0, 11, 0), wall('b', 11, 0, 11, 3), wall('c', 11, 3, 8, 3), wall('d', 8, 3, 8, 0)]
    expect(footprints(level([...box, wall('mid', 2, 0, 2, 4), ...garage])).map((p) => polygonArea(p)).sort((a, b) => a - b)).toEqual([9, 24])
  })
})

describe('rooms that stand free inside another', () => {
  const room = (id: string, x0: number, y0: number, x1: number, y1: number) => [wall(id + 'n', x0, y0, x1, y0), wall(id + 'e', x1, y0, x1, y1), wall(id + 's', x1, y1, x0, y1), wall(id + 'w', x0, y1, x0, y0)]
  const hall = room('hall', 0, 0, 10, 10), pod = room('pod', 3, 3, 7, 7), sizes = (l: Level) => contours(l).map((c) => c.area).sort((a, b) => a - b)
  it('take their floor from it, and are no buildings', () => {
    // The pod has two rooms, and in one of them stands a cabin.
    const all = level([...hall, ...pod, wall('mid', 5, 3, 5, 7), ...room('cabin', 3.5, 3.5, 4.5, 4.5)]), list = contours(all)
    expect(sizes(all)).toEqual([1, 7, 8, 84])
    expect([[1, 1], [3.2, 5], [4, 4], [6, 5]].map(([x, y]) => contourAt(list, { x: x!, y: y! })!.area)).toEqual([84, 7, 1, 8])
    expect(footprints(all).map(polygonArea)).toEqual([100])
  })
  it('do not count for a house that only touches another one at a corner', () => {
    const shed = level([...hall, ...room('shed', 10, 10, 13, 13)])
    expect(sizes(shed)).toEqual([9, 100])
    expect(footprints(shed)).toHaveLength(2)
  })
  it('leave room for the name of the outer one', () => {
    for (const walls of [[...hall, ...pod], [...hall, ...room('full', 0.3, 0.3, 9.7, 9.7)]])
      for (const c of contours(level(walls))) expect(covers(c, spotIn(c))).toBe(true)
  })
})

it('a corridor too narrow for the grid has a place for its name', () => {
  const corners = [[0, 0], [16, 0], [16, 1], [1, 1], [1, 16], [0, 16]] as const
  const [c] = contours(level(corners.map(([x, y], i) => wall('w' + i, x, y, corners[(i + 1) % 6]![0], corners[(i + 1) % 6]![1]))))
  expect(covers(c!, spotIn(c!))).toBe(true)
})

describe('walls drawn up to the face of another', () => {
  const areas = (...extra: Wall[]) => contours(level([...box, ...extra])).map((c) => Math.round(c.area * 10) / 10).sort((a, b) => a - b)
  it('divide the room, straight or slanted', () => {
    // The box's walls are 0.2 thick, so their faces are 0.1 inside the centre lines.
    expect(areas(wall('mid', 2, 0.15, 2, 3.9))).toEqual([8, 16])
    expect(areas(wall('slant', 2, 0.1, 0.1, 2))).toEqual([2.2, 21.8])
  })
  it('go on dividing it when a wall that leads nowhere begins at their end', () => {
    const mid = wall('mid', 2, 0.15, 2, 3.9), stub = wall('stub', 2, 0.15, 3, 1.15), more = wall('more', 3, 1.15, 4, 1.15)
    expect([areas(mid, stub), areas(mid, stub, more)]).toEqual([[8, 16], [8, 16]])
    // One that does lead somewhere bounds a room as before.
    expect(areas(wall('mid', 2, 0, 2, 4), wall('slant', 2, 2, 6, 2))).toEqual([8, 8, 8])
  })
  it('stay apart when there is a real gap', () => {
    expect(areas(wall('mid', 2, 0.5, 2, 3.9))).toEqual([24])
  })
})
describe('walls and placements', () => {
  it('mitres a corner so both walls share it', () => {
    const top = wallOutline(box[0]!, box), right = wallOutline(box[1]!, box)
    const corners = (o: { x: number; y: number }[]) => o.map((p) => `${p.x.toFixed(2)},${p.y.toFixed(2)}`)
    for (const c of ['6.10,-0.10', '5.90,0.10']) {
      expect(corners(top)).toContain(c)
      expect(corners(right)).toContain(c)
    }
  })
  it('puts a socket on the face of the wall, looking into the room, and moves it with the wall', () => {
    const p = { id: 'p', deviceId: null, kind: 'plug' as const, rot: 0, anchor: { type: 'wall' as const, wallId: 'n', offset: 1, height: 0.3, side: -1 as const } }
    const pose = placementPose(level(box), p)!
    expect(pose.x).toBeCloseTo(1)
    expect(pose.y).toBeCloseTo(0.1)
    expect(heading(pose.rot).y).toBeCloseTo(1)
    const moved = level([wall('n', 0, 1, 6, 1), ...box.slice(1)])
    expect(placementPose(moved, p)!.y).toBeCloseTo(1.1)
    const home: Home = { name: '', kind: 'house', northDeg: 0, roof: 'flat', levels: [level(box, { placements: [p], rooms: [{ id: 'r', type: 'living', name: '', anchor: { x: 3, y: 2 } }] })] }
    expect(assignRooms(home).levels[0]!.placements[0]!.roomId).toBe('r')
  })
  it('a thing on the floor is in the room it stands in, and one on a wall in the one before it, however it is turned', () => {
    const l = level([wall('n', 0, 0, 8, 0), wall('e', 8, 0, 8, 8), wall('s', 8, 8, 0, 8), wall('w', 0, 8, 0, 0), wall('mid', 0, 2, 8, 6)], { rooms: [{ id: 'up', type: 'hall', name: '', anchor: { x: 6, y: 2 } }, { id: 'down', type: 'bathroom', name: '', anchor: { x: 2, y: 6 } }] })
    const point = (x: number, y: number) => ({ id: 'p', deviceId: null, kind: 'leak' as const, rot: 0, anchor: { type: 'point' as const, x, y, height: 0 } })
    const camera = (side: 1 | -1, rot: number) => ({ ...point(0, 0), kind: 'camera' as const, rot, anchor: { type: 'wall' as const, wallId: 'mid', offset: 4, height: 2, side } })
    const rooms = [point(3.95, 3.9), point(3.95, 4.05), point(4, 7.95), camera(1, 0), camera(1, 170), camera(-1, 170)]
    const home: Home = { name: '', kind: 'house', northDeg: 0, roof: 'flat', levels: [{ ...l, placements: rooms }] }
    expect(assignRooms(home).levels[0]!.placements.map((p) => p.roomId)).toEqual(['up', 'down', 'down', 'up', 'up', 'down'])
    expect(rooms.map((p) => roomOf(l, contours(l), p))).toEqual(['up', 'down', 'down', 'up', 'up', 'down'])
  })
  it('stops a camera at a wall but not at a window', () => {
    const far = (l: Level) => Math.max(...visibility(l, { x: 3, y: 2 }, 0, 10, 10).map((p) => p.y))
    expect(far(level(box))).toBeCloseTo(4)
    expect(far(level(box, { openings: [{ id: 'o', wallId: 's', kind: 'window', offset: 3, width: 2, height: 1.2, sill: 0.9 }] }))).toBeGreaterThan(11)
  })
  it('stops a camera in a corner where one wall is drawn up to the face of the other, and finds the window in it', () => {
    const thick = (id: string, ax: number, ay: number, bx: number, by: number) => wall(id, ax, ay, bx, by, 0.3)
    const walls = [thick('n', 0, 0, 4, 0), thick('e', 4, 4, 4, 0.15), thick('s', 0, 4, 4, 4), thick('w', 0, 0, 0, 4)]
    const far = (l: Level, y: number) => Math.max(...visibility(l, { x: 0.15, y: 2 }, (Math.atan2(-3.85, y - 2) * 180) / Math.PI, 0.2, 8, 4).map((p) => p.x))
    for (const y of [0.04, 1, 3]) expect(far(level(walls), y), `towards ${y}`).toBeLessThan(4.1)
    const window = { id: 'o', wallId: 'e', kind: 'window' as const, offset: 1, width: 0.6, height: 1.2, sill: 0.9 }
    expect([far(level(walls, { openings: [window] }), 3) > 5, far(level(walls, { openings: [window] }), 2) < 4.1]).toEqual([true, true])
  })
  it('keeps openings on the wall and apart', () => {
    const o = { id: 'o', wallId: 'n', kind: 'door' as const, offset: 0, width: 1, height: 2, sill: 0 }
    expect(fitOpening(level(box), o)!.offset).toBeCloseTo(0.65)
    expect(fitOpening(level(box, { openings: [{ ...o, id: 'x', offset: 0.6 }] }), o)).toBeNull()
  })
  it('keeps openings out of the whole thickness of another wall, wherever that stands', () => {
    const at = (offset: number, width: number, w: Wall, x: Wall) => { const to = fitOpening(level([w, x]), { id: 'o', wallId: 'w', kind: 'door', offset, width, height: 2, sill: 0 }); return to && +to.offset.toFixed(2) }
    const thick = wall('x', 0, -2, 0, 2, 0.4), short = (len: number) => at(0.5, 0.9, wall('w', 0, 0, len, 0, 0.1), thick)
    expect(at(0.55, 0.9, wall('w', 0, 0, 4, 0, 0.1), thick), 'a partition ends on a thick wall').toBe(0.7)
    expect([short(1.2), short(1)], 'without a gap where there is no room for one').toEqual([0.65, 0.5])
    const long = wall('w', 0, 0, 8, 0), slanted = (offset: number) => at(offset, 0.9, long, wall('x', 2, -1, 6, 1))
    expect([4.65, 5.2].map(slanted), 'one that runs through it at an angle').toEqual([null, 5.2])
    const flat = (offset: number) => at(offset, 0.9, long, wall('x', 1, 0.2, 2, 0.16))
    expect([flat(1.5), flat(6)], 'one that ends beside it, metres before the lines cross').toEqual([null, 6])
  })
})

it('demo devices stand in the rooms they are named after', () => {
  const room = (id: string) => { for (const l of assignRooms(sampleHome()).levels) for (const p of l.placements) if (p.id === id) return l.rooms.find((r) => r.id === p.roomId)?.name }
  expect(room('p-plug-tv')).toBe('Living room')
  expect(room('p-climate-bed')).toBe('Bedroom')
})

it('a camera looks over a fence that is no higher than it hangs', () => {
  const l = level([{ id: 'f', a: { x: -5, y: 3 }, b: { x: 5, y: 3 }, thickness: 0.08, fence: 1.6 }])
  const far = (height: number) => Math.max(...visibility(l, { x: 0, y: 0, height }, 0, 60, 8).map((p) => p.y))
  expect(far(2.4)).toBeGreaterThan(7)
  expect(far(1)).toBeLessThan(3.1)
})

it('a sensor right in the corner still hangs in its room', () => {
  const l = level(box, { rooms: [{ id: 'r', type: 'living', name: 'Living room', anchor: { x: 3, y: 2 } }] })
  const at = (offset: number) => roomOf(l, contours(l), { id: 'p', deviceId: null, kind: 'climate_sensor', rot: 0, anchor: { type: 'wall', wallId: 'n', offset, height: 1.5, side: -1 } })
  expect([at(0), at(3), at(6)]).toEqual(['r', 'r', 'r'])
})

it('a smoke detector hangs from the ceiling there is', () => {
  const at = (height: number) => placementPose({ ...level([]), height }, { id: 'p', deviceId: null, kind: 'smoke', rot: 0, anchor: { type: 'point', x: 1, y: 1, height: 2.6 } })!.height
  expect([at(2.4), at(2.8)]).toEqual([2.38, 2.6])
})

it('a camera sees nothing through a window that begins above it', () => {
  const l = level([{ id: 'w', a: { x: -5, y: 3 }, b: { x: 5, y: 3 }, thickness: 0.3 }]), high = { ...l, openings: [{ id: 'o', wallId: 'w', kind: 'window' as const, offset: 5, width: 0.6, height: 0.6, sill: 1.5 }] }
  const far = (height: number) => Math.max(...visibility(high, { x: 0, y: 0, height }, 0, 5, 8).map((p) => p.y))
  expect([far(1) < 3.1, far(2.4) > 7]).toEqual([true, true])
})
