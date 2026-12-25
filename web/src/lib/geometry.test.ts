import { sampleHome } from './sample'
import { describe, expect, it } from 'vitest'
import { assignRooms, contourAt, contours, fitOpening, footprints, heading, placementPose, polygonArea, visibility, wallOutline } from './geometry'
import type { Home, Level, Wall } from './types'

const wall = (id: string, x1: number, y1: number, x2: number, y2: number): Wall => ({ id, a: { x: x1, y: y1 }, b: { x: x2, y: y2 }, thickness: 0.2 })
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
  it('returns one footprint per building', () => {
    const garage = [wall('a', 8, 0, 11, 0), wall('b', 11, 0, 11, 3), wall('c', 11, 3, 8, 3), wall('d', 8, 3, 8, 0)]
    expect(footprints(level([...box, wall('mid', 2, 0, 2, 4), ...garage])).map((p) => polygonArea(p)).sort((a, b) => a - b)).toEqual([9, 24])
  })
})

describe('walls drawn up to the face of another', () => {
  const areas = (...extra: Wall[]) => contours(level([...box, ...extra])).map((c) => Math.round(c.area * 10) / 10).sort((a, b) => a - b)
  it('divide the room, straight or slanted', () => {
    // The box's walls are 0.2 thick, so their faces are 0.1 inside the centre lines.
    expect(areas(wall('mid', 2, 0.15, 2, 3.9))).toEqual([8, 16])
    expect(areas(wall('slant', 2, 0.1, 0.1, 2))).toEqual([2.2, 21.8])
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
  it('stops a camera at a wall but not at a window', () => {
    const far = (l: Level) => Math.max(...visibility(l, { x: 3, y: 2 }, 0, 10, 10).map((p) => p.y))
    expect(far(level(box))).toBeCloseTo(4)
    expect(far(level(box, { openings: [{ id: 'o', wallId: 's', kind: 'window', offset: 3, width: 2, height: 1.2, sill: 0.9 }] }))).toBeGreaterThan(11)
  })
  it('keeps openings on the wall and apart', () => {
    const o = { id: 'o', wallId: 'n', kind: 'door' as const, offset: 0, width: 1, height: 2, sill: 0 }
    expect(fitOpening(level(box), o)!.offset).toBeCloseTo(0.65)
    expect(fitOpening(level(box, { openings: [{ ...o, id: 'x', offset: 0.6 }] }), o)).toBeNull()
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
