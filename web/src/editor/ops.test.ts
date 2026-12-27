import { setLang } from '../i18n'
import { describe, expect, it } from 'vitest'
import { contours, distToSegment, fitOpening, pointOnWall, wallLength } from '../lib/geometry'
import { sampleHome } from '../lib/sample'
import type { Home, Level, Opening, Wall } from '../lib/types'
import { History } from './history'
import {
  SLAB, addBuilding, addFence, addLevel, addRoomRect, addWall, attachRect, deleteLevel, deleteWall, duplicate, gridPt, hitTest, inEarth, moveCorner, moveItem,
  moveOpening, movePlacement, moveWall, openingAt, itemAt, newItem, newPlacement, nextInHeap, nextRoomName, nudge, patchItem, patchLevel, patchOpening, patchWall, remove, setRoom, setWallLength, snapRot,
} from './ops'
import { snapPoint } from './snap'
import { watchedOpenings, withDevice } from '../scene/walls'
import { isOutdoors } from '../scene/yard'

const empty = (over: Partial<Level> = {}): Level =>
  ({ id: 'l', name: 'L', kind: 'floor', elevation: 0, height: 2.7, walls: [], openings: [], rooms: [], items: [], placements: [], ...over })
const wall = (id: string, x1: number, y1: number, x2: number, y2: number, thickness = 0.3): Wall => ({ id, a: { x: x1, y: y1 }, b: { x: x2, y: y2 }, thickness })
const byId = (l: Level, id: string) => l.walls.find((w) => w.id === id)!
const areas = (l: Level) => contours(l).map((c) => +c.area.toFixed(2)).sort((a, b) => a - b)

/** 10×8 house split at x=6 into a living room and a kitchen; the divider ends on the outer walls (T-joints). */
const twoRooms = (): Level => empty({
  walls: [wall('n', 0, 0, 10, 0), wall('e', 10, 0, 10, 8), wall('s', 10, 8, 0, 8), wall('w', 0, 8, 0, 0), wall('mid', 6, 0, 6, 8, 0.15)],
  openings: [
    { id: 'door', wallId: 'mid', kind: 'door', offset: 4, width: 0.9, height: 2.1, sill: 0 },
    { id: 'win', wallId: 'n', kind: 'window', offset: 8, width: 1.4, height: 1.4, sill: 0.9 },
  ],
  rooms: [{ id: 'living', type: 'living', name: 'Living room', anchor: { x: 3, y: 4 } }, { id: 'kitchen', type: 'kitchen', name: 'Kitchen', anchor: { x: 8, y: 4 } }],
  placements: [{ id: 'sw', deviceId: null, kind: 'switch', rot: 0, anchor: { type: 'wall', wallId: 'mid', offset: 5, height: 1, side: 1 } }],
})

describe('moveWall', () => {
  it('slides the divider of a two-room house along the outer walls', () => {
    const l = moveWall(twoRooms(), 'mid', { x: -2, y: 0.4 })!
    expect(byId(l, 'mid')).toMatchObject({ a: { x: 4, y: 0 }, b: { x: 4, y: 8 } })
    expect(byId(l, 'n')).toEqual(byId(twoRooms(), 'n'))
    expect(areas(l)).toEqual([32, 48])
    expect(l.openings.find((o) => o.id === 'door')!.offset).toBeCloseTo(4)
  })

  it('stretches the joined walls and what ends on it when an outer wall moves', () => {
    const base = twoRooms()
    base.walls.push(wall('part', 6, 5, 10, 5, 0.15))
    const l = moveWall(base, 'e', { x: 1.5, y: 0 })!
    expect(byId(l, 'e')).toMatchObject({ a: { x: 11.5, y: 0 }, b: { x: 11.5, y: 8 } })
    expect(byId(l, 'n').b.x).toBeCloseTo(11.5)
    expect(byId(l, 's').a.x).toBeCloseTo(11.5)
    expect(byId(l, 'part').b).toMatchObject({ x: 11.5, y: 5 })
    // The window stays where it was in the world although its wall grew at the far end.
    expect(l.openings.find((o) => o.id === 'win')!.offset).toBeCloseTo(8)
  })

  it('a wall that leads nowhere does not hold back the one it begins on', () => {
    const room = (id: string, x: number) => ({ id, type: 'other' as const, name: id, anchor: { x, y: 3 } })
    const base = empty({ walls: [wall('n', 0, 0, 8, 0), wall('e', 8, 0, 8, 5), wall('s', 8, 5, 0, 5), wall('w', 0, 5, 0, 0), wall('part', 4, 5, 4, 0.15, 0.1), wall('stub', 4, 0.15, 5, 1.15, 0.1)], rooms: [room('left', 2), room('right', 6)] })
    for (const by of [-1, 1]) {
      const l = moveWall(base, 'n', { x: 0, y: by })!
      expect([l.rooms.map((r) => r.id), areas(l)]).toEqual([['left', 'right'], [4 * (5 - by), 4 * (5 - by)]])
      expect(byId(l, 'stub').a).toEqual(byId(l, 'part').b)
    }
    const aside = moveWall(base, 'part', { x: -1, y: 0 })!
    expect([aside.rooms.length, byId(aside, 'stub').a]).toEqual([2, byId(aside, 'part').b])
  })

  it('keeps openings in place when the start of their wall moves', () => {
    const l = moveWall(twoRooms(), 'w', { x: -1, y: 0 })!
    expect(byId(l, 'n').a.x).toBeCloseTo(-1)
    expect(l.openings.find((o) => o.id === 'win')!.offset).toBeCloseTo(9)
  })

  it('keeps room names in their rooms over a long drag', () => {
    const l = moveWall(twoRooms(), 'mid', { x: -4.5, y: 0 })!
    const named = Object.fromEntries(contours(l).map((c) => [c.label?.name, +c.area.toFixed(1)]))
    expect(named).toEqual({ 'Living room': 12, Kitchen: 68 })
  })

  it('a room split through its label keeps both names when the new wall is dragged', () => {
    const room = setRoom(addRoomRect(empty(), { x: 0, y: 0 }, { x: 4, y: 4 })!, { x: 2, y: 2 }, 'bedroom', 'Bedroom')!.level
    const split = addWall({ ...room, rooms: [{ ...room.rooms[0]!, anchor: { x: 2, y: 2 } }] }, { x: 2, y: 0 }, { x: 2, y: 4 })!
    const both = setRoom(split.level, { x: split.level.rooms[0]!.anchor.x < 2 ? 3 : 1, y: 2 }, 'bedroom', 'Bedroom 2')!.level
    const l = moveWall(both, split.ids[0]!, { x: 1.2, y: 0 })!
    expect(contours(l).map((c) => c.label?.name).sort()).toEqual(['Bedroom', 'Bedroom 2'])
    expect(moveWall(both, split.ids[0]!, { x: -1.2, y: 0 })!.rooms).toHaveLength(2)
  })

  it('refuses to push a wall through the opposite one', () => {
    expect(moveWall(twoRooms(), 'e', { x: -10, y: 0 })).toBeNull()
    expect(moveWall(twoRooms(), 'e', { x: -12, y: 0 })).toBeNull()
    // Nor the wall between the rooms out of the house.
    for (const x of [-20, 20]) expect(moveWall(twoRooms(), 'mid', { x, y: 0 })).toBeNull()
  })

  it('stops where a window would lose its place, unless it had none before', () => {
    const base = twoRooms()
    expect(moveWall(base, 's', { x: 0, y: -7.5 }), 'the divider gets shorter than its door').toBeNull()
    const l = moveWall(base, 's', { x: 0, y: -6.5 })!
    expect(l.openings.map((o) => o.id)).toEqual(['door', 'win'])
    expect(l.placements[0]!.anchor).toMatchObject({ offset: 1.5 })
    const both = { ...base, openings: [...base.openings, { ...base.openings[1]!, id: 'twin' }] }
    expect(moveWall(both, 'w', { x: -1, y: 0 })!.openings).toHaveLength(3)
  })

  it('stops where two windows would come to lie over each other', () => {
    const win = (id: string, offset: number) => ({ id, wallId: 'w', kind: 'window' as const, offset, width: 1, height: 1.4, sill: 0.9 })
    const base = empty({ walls: [wall('w', 0, 0, 5, 0)], openings: [win('one', 1), win('two', 3)] })
    expect(moveCorner(base, { x: 0, y: 0 }, { x: 2, y: 0 })).toBeNull()
    expect(moveCorner(base, { x: 0, y: 0 }, { x: 0.3, y: 0 })!.openings.map((o) => +o.offset.toFixed(2))).toEqual([0.7, 2.7])
  })

  it('takes along a wall that is drawn up to its face only', () => {
    const base = empty({
      walls: [wall('n', 0, 0, 6, 0), wall('e', 6, 0, 6, 4), wall('s', 6, 4, 0, 4), wall('w', 0, 4, 0, 0), wall('mid', 3, 0, 3, 3.85, 0.15)],
      rooms: [{ id: 'one', type: 'living', name: 'One', anchor: { x: 1.5, y: 2 } }, { id: 'two', type: 'kitchen', name: 'Two', anchor: { x: 4.5, y: 2 } }],
    })
    const l = moveWall(base, 's', { x: 0, y: 1 })!
    expect(areas(l)).toEqual([15, 15])
    expect(contours(l).map((c) => c.label?.name).sort()).toEqual(['One', 'Two'])
    // Slid along, it does not leave the wall at the side either.
    expect(moveWall(base, 'mid', { x: 4, y: 0 })).toBeNull()
  })

  it('slides any of the four walls that meet where four rooms do', () => {
    let l = empty()
    for (const [x, y] of [[0, 0], [4, 0], [0, 4], [4, 4]] as const) l = addRoomRect(l, { x, y }, { x: x + 4, y: y + 4 })!
    const inner = l.walls.filter((w) => [w.a, w.b].some((p) => p.x === 4 && p.y === 4))
    expect(inner).toHaveLength(4)
    for (const w of inner) for (const by of [-0.5, 0.5]) {
      const lying = w.a.y === w.b.y, moved = moveWall(l, w.id, lying ? { x: 0, y: by } : { x: by, y: 0 })
      expect(moved, `${w.id} by ${by}`).not.toBeNull()
      expect(byId(moved!, w.id).a[lying ? 'y' : 'x']).toBeCloseTo(4 + by)
      expect(contours(moved!)).toHaveLength(4)
    }
  })

  it('slides one of two partitions along the wall between them, and back into line', () => {
    let l = addRoomRect(empty(), { x: 0, y: 0 }, { x: 10, y: 8 })!
    for (const [a, b] of [[{ x: 5, y: 0 }, { x: 5, y: 8 }], [{ x: 0, y: 4 }, { x: 5, y: 4 }], [{ x: 5, y: 4 }, { x: 10, y: 4 }]] as const) l = addWall(l, a, b)!.level
    const [left, right] = ['a', 'b'].map((_, i) => l.walls.find((w) => w.a.y === 4 && w.b.y === 4 && Math.min(w.a.x, w.b.x) === i * 5)!)
    const moved = moveWall(l, left!.id, { x: 0, y: 1 })!
    expect(byId(moved, left!.id)).toMatchObject({ a: { x: 0, y: 5 }, b: { x: 5, y: 5 } })
    expect(byId(moved, right!.id)).toEqual(right)
    expect(contours(moveWall(moved, left!.id, { x: 0, y: -1 })!)).toHaveLength(4)
    // The upper wall of one of two rooms goes in, and out again to where the other one's is.
    const two = addRoomRect(addRoomRect(empty(), { x: 0, y: 0 }, { x: 4, y: 4 })!, { x: 4, y: 0 }, { x: 8, y: 4 })!
    const top = two.walls.find((w) => w.a.y === 0 && w.b.y === 0 && Math.min(w.a.x, w.b.x) === 0)!, inside = moveWall(two, top.id, { x: 0, y: 0.5 })!
    expect([moveWall(inside, top.id, { x: 0, y: -0.45 }), byId(moveWall(inside, top.id, { x: 0, y: -0.5 })!, top.id)]).toEqual([null, byId(two, top.id)])
  })

  it('leaves a wall that continues straight on alone and grows the turning one', () => {
    // Two rooms side by side: the left room's north wall and the right room's north wall meet at (5,0) on the shared wall.
    const l = empty({ walls: [wall('n1', 0, 0, 5, 0), wall('shared', 5, 0, 5, 4), wall('n2', 5, 0, 9, 0), wall('e2', 9, 0, 9, 4), wall('s', 9, 4, 0, 4), wall('w', 0, 4, 0, 0)] })
    const up = moveWall(l, 'n2', { x: 0, y: -1 })!
    expect(byId(up, 'n1')).toEqual(byId(l, 'n1'))
    expect(byId(up, 'shared').a).toMatchObject({ x: 5, y: -1 })
    expect(byId(up, 'n2')).toMatchObject({ a: { x: 5, y: -1 }, b: { x: 9, y: -1 } })
    const down = moveWall(l, 'n2', { x: 0, y: 1 })!
    expect(byId(down, 'shared')).toEqual(byId(l, 'shared'))
    expect(byId(down, 'n2').a).toMatchObject({ x: 5, y: 1 })
    expect(areas(down)).toEqual([12, 20])
  })

  it('takes along all of a straight wall that is not finished yet', () => {
    const line = empty({ walls: [wall('one', 0, 0, 3, 0), wall('two', 3, 0, 6, 0), wall('three', 9, 0, 6, 0)] })
    for (const id of ['one', 'two', 'three']) expect(moveWall(line, id, { x: 0, y: 1 })!.walls.flatMap((w) => [w.a.y, w.b.y]), id).toEqual([1, 1, 1, 1, 1, 1])
    // At a corner it ends: the wall that turns there stays where it is.
    const turned = moveWall(empty({ walls: [...line.walls, wall('up', 9, 0, 9, -3)] }), 'one', { x: 0, y: 1 })!
    expect([byId(turned, 'two').b.y, byId(turned, 'three').a.y, byId(turned, 'up').a.y]).toEqual([1, 0, 0])
    // So it does in the middle of another wall.
    const held = moveWall(empty({ walls: [...line.walls, wall('up', 9, 2, 9, -3)] }), 'one', { x: 0, y: 1 })!
    expect([byId(held, 'two').b, byId(held, 'three').b, byId(held, 'three').a]).toEqual([{ x: 6, y: 1 }, { x: 6, y: 1 }, { x: 9, y: 0 }])
  })

  it('takes along a straight continuation that leads nowhere, and keeps the room closed', () => {
    const room = [wall('n', 0, 0, 5, 0), wall('e', 5, 0, 5, 4), wall('s', 5, 4, 0, 4), wall('w', 0, 4, 0, 0)]
    const moved = moveWall(empty({ walls: [...room, wall('on', 5, 0, 8, 0)] }), 'n', { x: 0, y: 1 })!
    expect([byId(moved, 'e').a, byId(moved, 'on').a, byId(moved, 'on').b]).toEqual([{ x: 5, y: 1 }, { x: 5, y: 1 }, { x: 8, y: 1 }])
    expect(areas(moved)).toEqual([15])
    // What it is joined to at its other end stays where it is.
    const bent = moveWall(empty({ walls: [...room, wall('on', 8, 0, 5, 0), wall('up', 8, 0, 8, -3)] }), 'n', { x: 0, y: 1 })!
    expect([byId(bent, 'on').b, byId(bent, 'on').a, byId(bent, 'up').a]).toEqual([{ x: 5, y: 1 }, { x: 8, y: 0 }, { x: 8, y: 0 }])
  })
})

describe('moveCorner and setWallLength', () => {
  it('moves every wall end on the corner', () => {
    const l = moveCorner(twoRooms(), { x: 10, y: 8 }, { x: 11, y: 9 })!
    expect(byId(l, 'e').b).toEqual({ x: 11, y: 9 })
    expect(byId(l, 's').a).toEqual({ x: 11, y: 9 })
  })
  it('a wall that turns keeps its doors apart', () => {
    const door = (id: string, offset: number) => ({ id, wallId: 'w', kind: 'door' as const, offset, width: 0.8, height: 2.1, sill: 0 })
    const base = empty({ walls: [wall('w', 0, 0, 4, 0)], openings: [door('d1', 1), door('d2', 3)] })
    expect(moveCorner(base, { x: 4, y: 0 }, { x: 0, y: 4 })!.openings.map((o) => o.offset)).toEqual([1, 3])
    expect(moveCorner(base, { x: 0, y: 0 }, { x: 4, y: 5 })!.openings.map((o) => o.offset)).toEqual([2, 4])
    expect(moveCorner(base, { x: 4, y: 0 }, { x: 0, y: 1.2 }), 'there is no room for both').toBeNull()
  })
  it('never makes a zero-length wall', () => {
    expect(moveCorner(twoRooms(), { x: 10, y: 8 }, { x: 10, y: 0 })).toBeNull()
  })
  it('a wall that ends on a shortened one still ends on it', () => {
    const l = moveCorner(empty({ walls: [wall('host', 0, 0, 10, 0), wall('w', 5, 0, 5, 4)] }), { x: 0, y: 0 }, { x: 7, y: 0 })!
    expect(byId(l, 'w').a).toEqual({ x: expect.closeTo(8.5), y: expect.closeTo(0) })
  })
  it('walls ending on a wall follow it', () => {
    const l = moveCorner(twoRooms(), { x: 10, y: 0 }, { x: 10, y: -2 })!
    const m = byId(l, 'mid')
    expect(m.a.x).toBeCloseTo(6)
    expect(m.a.y).toBeCloseTo(-1.2)
  })
  it('a wall that follows takes along what ends on it', () => {
    const slanted = moveCorner(empty({ walls: [wall('host', 0, 0, 10, 0), wall('first', 5, 0, 5, 6), wall('second', 5, 3, 9, 3)] }), { x: 0, y: 0 }, { x: 7, y: 0 })!
    const first = byId(slanted, 'first')
    expect(first.a.x).toBeCloseTo(8.5)
    expect(distToSegment(byId(slanted, 'second').a, first.a, first.b), 'the second still ends on the first').toBeLessThan(0.01)
  })
  it('a contact goes along with its window when the wall gets shorter', () => {
    const room = empty({
      walls: [wall('n', 0, 0, 6, 0), wall('e', 6, 0, 6, 4), wall('s', 6, 4, 0, 4), wall('w', 0, 4, 0, 0)], rooms: [{ id: 'r', type: 'living', name: 'Living room', anchor: { x: 2, y: 2 } }],
      openings: [{ id: 'win', wallId: 'n', kind: 'window', offset: 5.2, width: 1, height: 1.4, sill: 0.9 }],
      placements: [{ id: 'c', deviceId: null, kind: 'contact', rot: 0, anchor: { type: 'wall', wallId: 'n', offset: 5.2, height: 2, side: -1 } }],
    })
    const l = moveWall(room, 'e', { x: -2, y: 0 })!
    expect([l.placements[0]!.anchor.type === 'wall' && l.placements[0]!.anchor.offset, [...watchedOpenings(l).keys()]]).toEqual([l.openings[0]!.offset, ['win']])
  })
  it('a lock belongs to a door, never to the window beside it', () => {
    const l = { ...twoRooms(), openings: [{ id: 'win', wallId: 'n', kind: 'window' as const, offset: 3.05, width: 0.8, height: 1.4, sill: 0.9 }, { id: 'door', wallId: 'n', kind: 'door' as const, offset: 2, width: 0.9, height: 2.1, sill: 0 }] }
    const by = (kind: 'lock' | 'contact') => [...watchedOpenings({ ...l, placements: [{ id: 'x', deviceId: null, kind, rot: 0, anchor: { type: 'wall', wallId: 'n', offset: 2.6, height: 1, side: 1 } }] }).keys()]
    expect([by('lock'), by('contact')]).toEqual([['door'], ['win']])
  })
  it('sets an exact length by moving the far end', () => {
    const l = setWallLength(twoRooms(), 'n', 12)!
    expect(wallLength(byId(l, 'n'))).toBeCloseTo(12)
    expect(byId(l, 'e').a.x).toBeCloseTo(12)
    expect(setWallLength(twoRooms(), 'n', 0)).toBeNull()
    expect(setWallLength(empty({ walls: [wall('w', 4, 0, 5, 0)] }), 'w', 0.1), '4.1 − 4 is a hair less').not.toBeNull()
  })
  it('a wall that ends on another one keeps standing there when it gets a length', () => {
    expect(setWallLength(twoRooms(), 'mid', 9), 'from wall to wall there is only one length').toBeNull()
    const l = setWallLength(empty({ walls: [wall('host', 0, 0, 10, 0), wall('w', 5, 4, 5, 0)] }), 'w', 3)!
    expect(byId(l, 'w')).toMatchObject({ a: { x: 5, y: 3 }, b: { x: 5, y: 0 } })
  })
})

it('in a cellar a device hangs inside, not in the earth', () => {
  const cellar = empty({ kind: 'basement', elevation: -2.7, walls: [wall('n', 0, 0, 6, 0), wall('e', 6, 0, 6, 4), wall('s', 6, 4, 0, 4), wall('w', 0, 4, 0, 0)] })
  const outside = (l: Level) => isOutdoors(l, newPlacement(l, 'climate_sensor', { x: 3, y: 0 })) || isOutdoors(l, newPlacement(l, 'climate_sensor', { x: 3, y: -0.1 }))
  expect([outside(cellar), outside({ ...cellar, elevation: 0 })]).toEqual([false, true])
})

it('what hangs on a fence comes down with it', () => {
  const yard = empty({ walls: [{ ...wall('f', 0, 0, 6, 0, 0.08), fence: 1.8 }], placements: [{ id: 'p', deviceId: null, kind: 'camera', rot: 0, anchor: { type: 'wall', wallId: 'f', offset: 3, height: 1.8, side: 1 } }] })
  expect([1, 2.5].map((fence) => patchWall(yard, 'f', { fence })!.placements[0]!.anchor.height)).toEqual([1, 1.8])
})

describe('what sits in walls', () => {
  // A door in the corner with a window right beside it: in a thicker wall the door has to keep further off the corner.
  const tight = (thickness: number) => empty({
    walls: [wall('a', 0, 0, 3, 0, thickness), wall('b', 3, 0, 3, 3)], placements: [{ id: 'sw', deviceId: null, kind: 'switch', rot: 0, anchor: { type: 'wall', wallId: 'b', offset: 1, height: 1, side: 1 } }],
    openings: [{ id: 'door', wallId: 'a', kind: 'door', offset: 0.6, width: 1, height: 2.1, sill: 0 }, { id: 'win', wallId: 'a', kind: 'window', offset: 1.7, width: 1, height: 1.4, sill: 0.9 }],
  })
  it('a wall does not get so thick that a door loses its place', () => {
    expect(patchWall(tight(0.1), 'a', { thickness: 0.5 })).toBeNull()
    expect(patchWall(tight(0.1), 'a', { thickness: 0.12 })!.openings).toHaveLength(2)
  })
  it('stays as it is when something else is moved', () => {
    const l = nudge(tight(0.5), { type: 'placement', id: 'sw' }, { x: 0, y: 0.05 })!
    expect(l.placements).not.toEqual(tight(0.5).placements)
    expect(l.openings).toEqual(tight(0.5).openings)
  })
})

describe('a wall and an opening in the same place', () => {
  // The upper side has a window from 2 m to 4 m, the partition ends 5 m along it.
  const window = (offset: number, width = 2): Opening => ({ id: 'o', wallId: 'n', kind: 'window', offset, width, height: 1.4, sill: 0.9 })
  const room = (o: Opening, ...more: Wall[]) => empty({ walls: [wall('n', 0, 0, 10, 0), wall('e', 10, 0, 10, 8), wall('s', 10, 8, 0, 8), wall('w', 0, 8, 0, 0), ...more], openings: [o] })
  const mid = wall('mid', 5, 0, 5, 8, 0.15), at = (l: Level | null | undefined) => l && l.openings.map((o) => +o.offset.toFixed(2))
  it('keeps new and moved ones off a wall that ends there, be it drawn to the middle or only to the face', () => {
    for (const p of [mid, wall('mid', 5, 0.15, 5, 8, 0.15), wall('mid', 5, -3, 5, 8, 0.15)]) {
      const l = room(window(3), p)
      expect([3.9, 4.5, 5.5, 6.1].map((offset) => fitOpening({ ...l, openings: [] }, window(offset))?.offset)).toEqual([3.9, undefined, undefined, 6.1])
      expect(patchOpening(l, 'o', { offset: 4.5 })).toBeNull()
      expect(patchOpening(l, 'o', { width: 4.2 })).toBeNull()
      expect(at(patchOpening(l, 'o', { offset: 3.9 }))).toEqual([3.9])
    }
    // A fence only leads up to the house.
    expect(at(patchOpening(room(window(3), { ...mid, fence: 1.5 }), 'o', { offset: 4.5 }))).toEqual([4.5])
  })
  it('has them give way to a new wall, as little as they can', () => {
    const cut = (o: Opening, x: number) => addWall(room(o), { x, y: 0 }, { x, y: 8 })?.level
    expect([at(cut(window(3), 3.5)), at(cut(window(3), 2.5)), at(cut(window(3), 5))]).toEqual([[2.4], [3.6], [3]])
    expect(cut(window(5, 9.4), 5), 'there is no place left for it').toBeUndefined()
    expect(addRoomRect(room(window(5, 9.4)), { x: 0, y: 0 }, { x: 4, y: 4 }), 'half a room is none').toBeNull()
  })
  it('takes along what hangs on one that gives way', () => {
    const two = [{ ...window(4), id: 'first' }, { ...window(5.8, 1.2), id: 'second' }]
    const on = (kind: 'contact' | 'cover' | 'switch', offset: number) => ({ id: kind, deviceId: null, kind, rot: 0, anchor: { type: 'wall' as const, wallId: 'n', offset, height: 1, side: 1 as const } })
    const l = { ...room(two[0]!), openings: two, placements: [on('contact', 5), on('cover', 4), on('switch', 1)] }
    const next = addWall(l, { x: 4.05, y: 0 }, { x: 4.05, y: 8 })!.level, hangs = (l: Level) => l.placements.map((p) => p.anchor.type === 'wall' && +p.anchor.offset.toFixed(2))
    expect([at(next), hangs(next), watchedOpenings(next).get('first')]).toEqual([[2.95, 5.8], [3.95, 2.95, 1], ['contact']])
    // The house gets shorter, and the first window has to go nearer to the corner.
    const shorter = moveWall({ ...l, openings: [window(8.7)], placements: [on('contact', 9.7), on('switch', 1)] }, 'e', { x: -0.5, y: 0 })!
    expect([at(shorter), hangs(shorter)]).toEqual([[8.3], [9.3, 1]])
  })
  it('takes along what hangs on one that is moved, to another wall too', () => {
    const on = (offset: number) => ({ id: 'c', deviceId: null, kind: 'contact' as const, rot: 0, anchor: { type: 'wall' as const, wallId: 'n', offset, height: 1, side: 1 as const } })
    const l = { ...room(window(3)), placements: [on(4)] }, hung = (l: Level | null) => { const a = l!.placements[0]!.anchor; return a.type === 'wall' && [a.wallId, +a.offset.toFixed(2)] }
    expect([hung(patchOpening(l, 'o', { offset: 5 })), hung(moveOpening(l, 'o', { x: 9.9, y: 4 }))]).toEqual([['n', 6], ['e', 5]])
    const next = moveOpening(l, 'o', { x: 9.9, y: 4 })!
    expect(watchedOpenings(next).get('o')).toEqual(['c'])
    // What hangs beyond the edge of a window near the end of its wall stays on the wall.
    expect((hung(patchOpening({ ...l, placements: [on(4.3)] }, 'o', { offset: 8.8 })) as [string, number])[1]).toBeLessThanOrEqual(10)
  })
  it('keeps the blinds in the room when their window goes to the wall across', () => {
    const l = empty({ walls: [wall('n', 0, 0, 6, 0), wall('e', 6, 0, 6, 4), wall('s', 0, 4, 6, 4), wall('w', 0, 0, 0, 4)], openings: [{ id: 'o', wallId: 'n', kind: 'window', offset: 2, width: 1.4, height: 1.4, sill: 0.9 }] })
    const sides = ([1, -1] as const).map((side) => {
      const hung: Level = { ...l, placements: [{ id: 'b', deviceId: null, kind: 'cover', rot: 0, anchor: { type: 'wall', wallId: 'n', offset: 2, height: 2, side } }] }
      const to = patchOpening(hung, 'o', { wallId: 's' })!
      const indoors = (level: Level) => { const at = pointOnWall(level.walls.find((w) => w.id === (level.placements[0]!.anchor as { wallId: string }).wallId)!, 2), a = level.placements[0]!.anchor as { side: number }; return a.side * (at.y > 2 ? -1 : 1) }
      expect((to.placements[0]!.anchor as { wallId: string }).wallId).toBe('s')
      return [indoors(hung), indoors(to)]
    })
    expect(sides.map(([was, is]) => was === is)).toEqual([true, true])
  })
  it('leaves the contact of a door to it when a drive brings its gate', () => {
    const l = empty({ walls: [{ ...wall('f', 0, 0, 10, 0, 0.08), fence: 1.5 }], openings: [{ id: 'door', wallId: 'f', kind: 'door', offset: 2, width: 0.9, height: 1.4, sill: 0 }],
      placements: [{ id: 'c', deviceId: 'c', kind: 'contact', rot: 0, anchor: { type: 'wall', wallId: 'f', offset: 2.55, height: 1, side: 1 } }] })
    const both = withDevice(l, { id: 'g', deviceId: 'g', kind: 'gate', rot: 0, anchor: { type: 'wall', wallId: 'f', offset: 4, height: 0.5, side: 1 } })
    expect([both.openings.length, watchedOpenings(both).get('door')]).toEqual([2, ['c']])
  })
  it('leaves the contact of a window to it when another one is put beside', () => {
    const one: Level = empty({ walls: [wall('w', 0, 0, 6, 0)], openings: [{ id: 'o', wallId: 'w', kind: 'window', offset: 2, width: 1.4, height: 1.4, sill: 0.9 }],
      placements: [{ id: 'c', deviceId: 'c', kind: 'contact', rot: 0, anchor: { type: 'wall', wallId: 'w', offset: 3, height: 1, side: 1 } }] })
    const two = duplicate(one, { type: 'opening', id: 'o' })!.level
    expect([two.openings.length, [...watchedOpenings(two)]]).toEqual([2, [['o', ['c']]]])
  })

  it('leaves what hangs beside a window to that window, also where the next one is close', () => {
    const on = (offset: number) => ({ id: 'c', deviceId: null, kind: 'contact' as const, rot: 0, anchor: { type: 'wall' as const, wallId: 'n', offset, height: 2, side: 1 as const } })
    const two = { ...room(window(2, 1.4)), openings: [{ ...window(2, 1.4), id: 'first' }, { ...window(5, 1.4), id: 'second' }], placements: [on(3)] }
    const moved = patchOpening(two, 'first', { offset: 3.5 })!
    expect([watchedOpenings(two).get('first'), watchedOpenings(moved).get('first'), watchedOpenings(moved).get('second')]).toEqual([['c'], ['c'], undefined])
    // On a fence nothing hangs higher than the fence.
    const yard = { ...room({ ...window(3), kind: 'garage', height: 1.5, sill: 0 }), placements: [{ ...on(3), kind: 'gate' as const, anchor: { ...on(3).anchor, height: 2.4 } }] }, fence = { ...wall('f', 12, 0, 12, 8, 0.08), fence: 1.8 }
    expect(moveOpening({ ...yard, walls: [...yard.walls, fence] }, 'o', { x: 12, y: 4 })!.placements[0]!.anchor).toMatchObject({ wallId: 'f', height: 1.8 })
  })
  it('does not put a wall into another one', () => {
    const l = room(window(1.5), mid, wall('two', 7, 0, 7, 8, 0.15))
    expect(moveWall(l, 'mid', { x: 2, y: 0 })).toBeNull()
    expect(moveWall(l, 'mid', { x: 1.8, y: 0 })).not.toBeNull()
  })
  it('has one near a corner make way for a wall that comes there or gets thicker', () => {
    const door = (id: string, offset: number): Opening => ({ id, wallId: 'n', kind: 'door', offset, width: 0.9, height: 2, sill: 0 })
    const tight = { ...room(window(5)), openings: [door('a', 0.55), door('b', 1.55)] }, thin = { ...tight, walls: tight.walls.map((w) => ({ ...w, thickness: 0.1 })) }
    expect(at(patchWall(thin, 'w', { thickness: 0.4 })), 'as far as the next door lets it').toEqual([0.65, 1.55])
    const near = room(window(1.3)), edge = (l: Level) => at(l)![0]! - 1
    expect(edge(patchWall(near, 'w', { thickness: 0.8 })!)).toBeGreaterThanOrEqual(0.4)
    const alone = { ...near, walls: near.walls.filter((w) => w.id === 'n') }
    expect(edge(addWall(alone, { x: 0, y: 0 }, { x: 0, y: 8 }, 0.8)!.level)).toBeGreaterThanOrEqual(0.4)
    expect(at(patchWall(near, 'e', { thickness: 0.8 })), 'the other corner is none of its business').toEqual([1.3])
  })
  it('stops a wall that is moved into one', () => {
    const l = room(window(3), mid)
    expect(moveWall(l, 'mid', { x: -1.5, y: 0 })).toBeNull()
    expect(at(moveWall(l, 'mid', { x: -0.9, y: 0 }))).toEqual([3])
    expect(at(moveWall(l, 'mid', { x: -3.5, y: 0 })), 'it may go past it').toEqual([3])
  })
  it('leaves one alone that has been in a wall all along', () => {
    const old = room(window(5), mid)
    expect([moveWall(old, 'n', { x: 0, y: -1 }), moveWall(old, 'mid', { x: 0.3, y: 0 }), moveWall(old, 'e', { x: 1, y: 0 }), patchWall(old, 'n', { thickness: 0.4 }), addWall(old, { x: 8, y: 0 }, { x: 8, y: 8 })?.level, patchOpening(old, 'o', { height: 1.2 }), patchOpening(old, 'o', { width: 1.5 })].map(at)).toEqual(Array(7).fill([5]))
    expect(at(patchOpening(old, 'o', { offset: 7 }))).toEqual([7])
  })
})

describe('a gate drive', () => {
  const fence = (id: string, y: number): Wall => ({ ...wall(id, 0, y, 8, y, 0.08), fence: 1.8 })
  const yard = withDevice(empty({ walls: [fence('front', 0), fence('back', 9)] }), { id: 'p', deviceId: null, kind: 'gate', rot: 0, anchor: { type: 'wall', wallId: 'front', offset: 3, height: 1.2, side: 1 } })
  const gates = (l: Level | null) => l!.openings.map((o) => [o.wallId, +o.offset.toFixed(2)])
  it('takes the gate drawn for it along, dragged, by the keys or thrown out', () => {
    expect(gates(movePlacement(yard, 'p', { x: 5, y: 8.8 }))).toEqual([['back', 5]])
    expect(gates(nudge(yard, { type: 'placement', id: 'p' }, { x: 0.05, y: 0 }))).toEqual([['front', 3.05]])
    expect(gates(remove(yard, { type: 'placement', id: 'p' }))).toEqual([])
  })
  it('has the gate drawn for it grow with the fence, but not one that was changed by hand', () => {
    const higher = patchWall(yard, 'front', { fence: 2.5 })!
    expect(higher.openings.map((o) => o.height)).toEqual([2.35])
    expect(gates(movePlacement(higher, 'p', { x: 5, y: 8.8 })), 'and taken along afterwards').toEqual([['back', 5]])
    expect(patchWall(patchOpening(yard, 'op', { height: 1.2 })!, 'front', { fence: 2.5 })!.openings.map((o) => o.height)).toEqual([1.2])
  })
  it('stays with a gate that is moved by hand, and leaves one alone that was made narrower', () => {
    const moved = moveOpening(yard, 'op', { x: 5, y: 0 })!
    expect(moved.placements[0]!.anchor).toMatchObject({ wallId: 'front', offset: 5 })
    expect(gates(movePlacement(moved, 'p', { x: 5, y: 8.8 }))).toEqual([['back', 5]])
    expect(gates(movePlacement(patchOpening(yard, 'op', { width: 2 })!, 'p', { x: 5, y: 8.8 }))).toEqual([['front', 3], ['back', 5]])
  })
})

describe('adding walls', () => {
  it('a rectangle on an empty level is four walls and one room', () => {
    const l = addRoomRect(empty(), { x: 0, y: 0 }, { x: 5, y: 4 })!
    expect(l.walls).toHaveLength(4)
    expect(areas(l)).toEqual([20])
    const bare = empty()
    expect(addRoomRect(bare, { x: 0, y: 0 }, { x: 5, y: 0.2 })).toBe(bare)
  })

  it('a rectangle sharing a wall reuses it', () => {
    const first = addRoomRect(empty(), { x: 0, y: 0 }, { x: 5, y: 4 })!
    const l = addRoomRect(first, { x: 5, y: 0 }, { x: 9, y: 4 })!
    expect(l.walls).toHaveLength(7)
    expect(areas(l)).toEqual([16, 20])
    // The same rectangle again adds nothing.
    expect(addRoomRect(l, { x: 5, y: 0 }, { x: 9, y: 4 })).toBe(l)
  })

  it('only the uncovered part of a partly shared edge is added', () => {
    const first = addRoomRect(empty(), { x: 0, y: 0 }, { x: 5, y: 4 })!
    const l = addRoomRect(first, { x: 5, y: 2 }, { x: 9, y: 6 })!
    const onShared = l.walls.filter((w) => Math.abs(w.a.x - 5) < 1e-6 && Math.abs(w.b.x - 5) < 1e-6)
    expect(onShared.map(wallLength).sort()).toEqual([2, 4])
    expect(areas(l)).toEqual([16, 20])
  })

  it('a room that is divided keeps its name where it was written', () => {
    const l = setRoom(addRoomRect(empty(), { x: 0, y: 0 }, { x: 10, y: 4 })!, { x: 5, y: 2 }, 'living', 'Living room')!.level
    const named = (x: number) => contours(addWall(l, { x, y: 0 }, { x, y: 4 })!.level).find((c) => c.label)
    expect([3, 7].map((x) => named(x)?.area.toFixed(0))).toEqual(['28', '28'])
    expect(named(5), 'even when it stood right there').toBeTruthy()
  })

  it('walls inside a room are partitions, outside are outer walls', () => {
    const room = addRoomRect(empty(), { x: 0, y: 0 }, { x: 5, y: 4 })!
    expect(room.walls.every((w) => w.thickness === 0.3)).toBe(true)
    expect(addWall(room, { x: 2, y: 0 }, { x: 2, y: 4 })!.level.walls.at(-1)!.thickness).toBe(0.15)
    expect(addWall(room, { x: 1, y: 1 }, { x: 1.02, y: 1 })!.ids).toEqual([])
  })
})

describe('the first room of a basement', () => {
  it('is not closed by a thicker wall beside what stands there', () => {
    const sofa = (x: number) => [{ id: 's', kind: 'sofa' as const, x, y: 2, w: 2, d: 0.9, h: 0.8, rot: 0 }]
    const cellar = (x: number, elevation = -2.5) => empty({ elevation, items: sofa(x), walls: [{ ...wall('n', 0, 0, 4, 0), thickness: 0.1 }, wall('e', 4, 0, 4, 4), wall('s', 4, 4, 0, 4), wall('w', 0, 4, 0, 0.3)] })
    const thicker = (l: Level) => patchWall(l, 'n', { thickness: 0.6 })
    expect([contours(cellar(8)).length, contours(thicker(cellar(2))!).length]).toEqual([0, 1])
    expect([thicker(cellar(8)), thicker(cellar(8, 0))?.items]).toEqual([null, sofa(8)])
  })
  it('is closed only round what stands there', () => {
    const cellar = (x: number) => ({ ...addRoomRect(empty(), { x: 0, y: 0 }, { x: 4, y: 4 })!, elevation: -2.5, items: [{ id: 's', kind: 'sofa' as const, x, y: 2, w: 2, d: 0.9, h: 0.8, rot: 0 }] })
    const open = (x: number) => { const l = cellar(x); return { ...l, walls: l.walls.slice(1) } }, [last] = cellar(2).walls
    expect(addWall(open(2), last!.a, last!.b)?.level.walls).toHaveLength(4)
    expect(addWall(open(9), last!.a, last!.b)).toBeNull()
    // An outline that takes in what stands there may meet a wall that is there already, from whichever corner it is drawn.
    const parted = { ...cellar(1), walls: addWall(empty(), { x: 3, y: 0 }, { x: 3, y: 4 })!.level.walls }
    for (const [p, q] of [[{ x: 0, y: 0 }, { x: 6, y: 4 }], [{ x: 6, y: 4 }, { x: 0, y: 0 }], [{ x: 6, y: 0 }, { x: 0, y: 4 }]] as const) expect(addRoomRect(parted, p, q)?.walls.length).toBeGreaterThan(4)
    expect(addRoomRect(parted, { x: 3, y: 0 }, { x: 6, y: 4 }), 'the chair stays outside').toBeNull()
    expect(addWall({ ...open(9), elevation: 0 }, last!.a, last!.b)?.level.walls, 'beside a house there is a garden').toHaveLength(4)
  })
  it('a later wall pushes no contact out of it', () => {
    const win = (id: string, offset: number) => ({ id, wallId: 'n', kind: 'window' as const, offset, width: 1, height: 1, sill: 1 })
    const cellar = (second: boolean) => empty({
      elevation: -2.5, walls: [wall('n', -3, 0, 6, 0), wall('e', 6, 0, 6, 4), wall('s', 6, 4, 0, 4), wall('w', 0, 4, 0, 0)], openings: [win('a', 3.7), ...(second ? [win('b', 4.8)] : [])],
      placements: [{ id: 'c', deviceId: null, kind: 'contact', rot: 0, anchor: { type: 'wall', wallId: 'n', offset: 3.7, height: 1.5, side: -1 } }],
    })
    expect(addWall(cellar(true), { x: 0.7, y: 0 }, { x: 0.7, y: 4 })).toBeNull()
    expect(addWall(cellar(false), { x: 0.7, y: 0 }, { x: 0.7, y: 4 })?.level.walls).toHaveLength(5)
  })
})

describe('deleting', () => {
  it('a wall takes its openings, wall devices and the room it closed with it', () => {
    const l = deleteWall(twoRooms(), 'mid')
    expect(l.walls.map((w) => w.id)).not.toContain('mid')
    expect(l.openings.map((o) => o.id)).toEqual(['win'])
    expect(l.placements).toEqual([])
    expect(l.rooms.map((r) => r.id)).toEqual(['living'])
    expect(areas(l)).toEqual([80])
  })
  it('removes and duplicates whatever is selected', () => {
    const l = twoRooms()
    expect(remove(l, { type: 'opening', id: 'door' }).openings).toHaveLength(1)
    const d = duplicate(l, { type: 'opening', id: 'door' })!
    expect(d.level.openings).toHaveLength(3)
    expect(fitOpening(d.level, d.level.openings[2]!)).not.toBeNull()
    expect(duplicate(l, { type: 'room', id: 'living' })).toBeNull()
  })
})

describe('openings, items, hit test', () => {
  it('an opening jumps to the wall under the pointer and stays inside it', () => {
    const l = moveOpening(twoRooms(), 'door', { x: 0.1, y: 7.8 })!
    expect(l.openings.find((o) => o.id === 'door')).toMatchObject({ wallId: 'w', offset: expect.closeTo(0.65) })
    expect(moveOpening(twoRooms(), 'door', { x: 8, y: 0 })).toBeNull()
  })
  it('taken hold of away from the corner, a door stops there and does not hop round it', () => {
    const l = empty({ walls: [wall('a', 0, 0, 4, 0), wall('b', 0, 0, 0, 3)], openings: [{ id: 'o', wallId: 'a', kind: 'door', offset: 2, width: 0.9, height: 2.1, sill: 0 }] })
    expect(moveOpening(l, 'o', { x: 0.25, y: 0.1 }, 0.3)!.openings[0]!.wallId).toBe('a')
    expect(moveOpening(l, 'o', { x: 0.05, y: 1.5 }, 0.3)!.openings[0]!.wallId, 'the pointer is on the other wall now').toBe('b')
  })
  it('a door swings to the side of the wall the pointer is on and keeps its hinges', () => {
    const at = (x: number, side?: 1 | -1) => openingAt(twoRooms(), 'door', { width: 0.9, height: 2.1, sill: 0, hinge: -1, ...(side && { side }) }, { x, y: 2 })!.opening
    expect([at(6.4), at(5.6)]).toMatchObject([{ wallId: 'mid', side: 1, hinge: -1 }, { wallId: 'mid', side: -1, hinge: -1 }])
    expect([at(6.02, -1).side, at(5.98, 1).side]).toEqual([-1, 1])
    expect(moveOpening(twoRooms(), 'door', { x: 5.5, y: 4 })!.openings[0]).toMatchObject({ side: -1, offset: 4 })
    expect(openingAt(twoRooms(), 'window', { width: 0.9, height: 1.4, sill: 0.9 }, { x: 6.4, y: 2 })!.opening).not.toHaveProperty('side')
  })
  it('furniture backs against a wall and faces the room, a rug does not', () => {
    const sofa = { ...newItem('sofa')!, id: 's' }, rug = { ...newItem('rug')!, id: 'r' }
    const l = { ...twoRooms(), items: [sofa, rug] }
    const s = moveItem(l, 's', { x: 3, y: 0.5 })!.items[0]!
    expect(s).toMatchObject({ x: 3, rot: 0 })
    expect(s.y).toBeCloseTo(0.15 + 0.95 / 2)
    expect(moveItem(l, 's', { x: 9.6, y: 4 })!.items[0]!.rot).toBe(90)
    expect(moveItem(l, 'r', { x: 3.02, y: 0.5 })!.items[1]).toMatchObject({ x: 3, y: 0.5, rot: 0 })
    // In a corner it also clears the side wall.
    expect(moveItem(l, 's', { x: 0.8, y: 0.5 })!.items[0]!.x).toBeCloseTo(0.15 + 2.1 / 2)
  })
  it('snaps rotation to 15° and prefers right angles', () => {
    expect([7, 20, 83, 100, 101, 359].map(snapRot)).toEqual([0, 15, 90, 90, 105, 0])
  })
  it('finds what is under the pointer', () => {
    const l = { ...twoRooms(), items: [{ ...newItem('sofa')!, id: 's', x: 3, y: 4 }] }
    expect(hitTest(l, { x: 6, y: 4 }, 0.1)).toEqual({ type: 'opening', id: 'door' })
    expect(hitTest(l, { x: 6, y: 2 }, 0.1)).toEqual({ type: 'wall', id: 'mid' })
    expect(hitTest(l, { x: 10.05, y: 0.05 }, 0.1)).toMatchObject({ type: 'corner', at: { x: 10, y: 0 } })
    expect(hitTest(l, { x: 3, y: 4 }, 0.1)).toEqual({ type: 'item', id: 's' })
    const copied = duplicate(l, { type: 'item', id: 's' })!
    expect(hitTest(copied.level, { x: 3.2, y: 4.2 }, 0.1), 'the copy lies on top').toEqual(copied.sel)
    expect(hitTest(l, { x: 8, y: 6 }, 0.1)).toEqual({ type: 'room', id: 'kitchen' })
    expect(hitTest(l, { x: 20, y: 20 }, 0.1)).toBeNull()
  })
  it('of a switch over a socket each can be taken hold of', () => {
    const on = (id: string, height: number, offset = 5) => ({ ...twoRooms().placements[0]!, id, anchor: { type: 'wall' as const, wallId: 'mid', offset, height, side: 1 as const } })
    const l = { ...twoRooms(), placements: [on('switch', 1), on('socket', 0.3), on('other', 1, 6)] }, p = { x: 6.05, y: 5 }
    expect([undefined, 'switch', 'socket', 'other'].map((held) => hitTest(l, p, 0.1, held)!.id)).toEqual(['switch', 'switch', 'socket', 'switch'])
    expect(['switch', 'socket'].map((id) => nextInHeap(l, id, p))).toEqual(['socket', 'switch'])
    expect(nextInHeap(l, 'other', { x: 6, y: 6 })).toBe('other')
    // In a row each has other neighbours, and the one under the first must have its turn.
    const row = { ...l, placements: [on('a', 1), on('b', 1, 5.1), on('c', 1, 5.2), on('d', 0.3)] }, turns = ['a']
    while (turns.length < 4) turns.push(nextInHeap(row, hitTest(row, { x: 6, y: 5 }, 0.1, turns.at(-1))!.id, { x: 6, y: 5 }))
    expect(turns).toEqual(['a', 'b', 'd', 'a'])
  })
  it('takes the bed and not the rug under it, and never puts a copy onto another one', () => {
    const l = empty({ items: [{ id: 'rug', kind: 'rug', x: 0, y: 0, w: 1, d: 1.5, rot: 0 }, { id: 'bed', kind: 'bed_double', x: 0, y: 0, w: 1.6, d: 2.05, rot: 0 }] as Level['items'] })
    expect(hitTest(l, { x: 0.1, y: 0.1 }, 0.1)).toEqual({ type: 'item', id: 'bed' })
    let on = empty({ walls: [wall('w', 0, 0, 1, 0)], placements: [{ id: 'p', deviceId: null, kind: 'camera', rot: 0, anchor: { type: 'wall', wallId: 'w', offset: 0.9, height: 2, side: 1 } }] })
    let id = 'p'
    const all = () => on.placements.map((p) => (p.anchor.type === 'wall' ? +p.anchor.offset.toFixed(2) : NaN))
    for (let i = 0; i < 3; i++) { const made = duplicate(on, { type: 'placement', id })!; on = made.level; id = made.sel.id }
    expect(all()).toEqual([0.9, 0.6, 0.3, 0])
    expect(duplicate(on, { type: 'placement', id }), 'the wall is full').toBeNull()
  })

  it('puts copies of what stands free beside each other', () => {
    let l = empty({ placements: [{ id: 'p', deviceId: null, kind: 'light', rot: 0, anchor: { type: 'point', x: 2, y: 2, height: 2.4 } }] })
    for (let i = 0; i < 6; i++) l = duplicate(l, { type: 'placement', id: 'p' })!.level
    const at = l.placements.map((p) => (p.anchor.type === 'point' ? `${p.anchor.x.toFixed(1)} ${p.anchor.y.toFixed(1)}` : ''))
    expect(new Set(at).size).toBe(7)
  })

  it('lets panels stand on the lawn, and come down from a roof that is not there any more', () => {
    const l = addFence(twoRooms(), 1.2), anchor = (level: Level, id: string) => level.placements.find((p) => p.id === id)!.anchor
    expect([newPlacement(l, 'solar', { x: 5, y: 10.2 }), newPlacement(l, 'solar', { x: 5, y: 8.2 }), newPlacement(l, 'camera', { x: 5, y: 10.2 })].map((p) => p.anchor.type)).toEqual(['point', 'wall', 'wall'])
    const roof = (id: string, x: number, y: number): Level['placements'][number] => ({ id, deviceId: null, kind: 'solar', rot: 0, anchor: { type: 'point', x, y, height: 3, on: 'roof' } })
    const up = { ...l, items: [{ id: 'g', kind: 'gazebo', x: 14, y: 4, w: 3, d: 3, rot: 0 }] as Level['items'], placements: [roof('house', 5, 4), roof('shed', 14, 4)] }
    // At the very edge of its roof, and a chair that goes takes nothing along.
    const edge = { ...up, items: [...up.items, { id: 'chair', kind: 'chair', x: 2, y: 2, w: 0.5, d: 0.5, rot: 0 }] as Level['items'], placements: [roof('shed', 15.6, 4)] }
    expect('on' in anchor(remove(edge, { type: 'item', id: 'chair' }), 'shed')).toBe(true)
    expect(anchor(patchItem(edge, 'g', { w: 2 }), 'shed'), 'the roof has become smaller').not.toHaveProperty('on')
    // The annex goes, the house stays; as long as something is left of its walls there is only one missing for now.
    const annex = { ...l, walls: [...l.walls, wall('a1', 20, 0, 24, 0), wall('a2', 24, 0, 24, 4), wall('a3', 24, 4, 20, 4), wall('a4', 20, 4, 20, 0)], placements: [roof('annex', 22, 2), roof('house', 5, 4)] }, less = deleteWall(annex, 'a1')
    expect(['annex', 'house'].map((id) => 'on' in anchor(less, id))).toEqual([true, true])
    expect(['annex', 'house'].map((id) => 'on' in anchor(['a2', 'a3', 'a4'].reduce(deleteWall, less), id))).toEqual([false, true])
    // One of several rooms is opened for a moment, to draw its wall anew.
    const east = { ...twoRooms(), placements: [roof('house', 8, 4)] }
    expect('on' in anchor(deleteWall(east, 'e'), 'house')).toBe(true)
    const alone = { ...twoRooms(), placements: [roof('house', 5, 4)] }
    const open = deleteWall({ ...alone, items: edge.items }, 'n')
    expect(['chair', 'g'].map((id) => 'on' in anchor(remove(open, { type: 'item', id }), 'house'))).toEqual([true, true])
    expect('on' in anchor(patchItem(open, 'g', { w: 2 }), 'house')).toBe(true)
    const bare = remove(up, { type: 'item', id: 'g' })
    expect([anchor(bare, 'house'), anchor(bare, 'shed')]).toEqual([anchor(up, 'house'), { type: 'point', x: 14, y: 4, height: 0 }])
    expect([{ x: 6, y: 4 }, { x: 10.4, y: 4 }, { x: 12, y: 0 }].map((p) => 'on' in anchor(movePlacement(up, 'house', p), 'house'))).toEqual([true, true, false])
  })

  it('nudges with the arrow keys', () => {
    expect(byId(nudge(twoRooms(), { type: 'wall', id: 'mid' }, { x: 0.05, y: 0 })!, 'mid').a.x).toBeCloseTo(6.05)
    expect(nudge(twoRooms(), { type: 'opening', id: 'door' }, { x: 0, y: 0.05 })!.openings[0]!.offset).toBeCloseTo(4.05)
  })
})

describe('rooms', () => {
  const home = (): Home => ({ name: 'H', kind: 'house', northDeg: 0, roof: 'gable', levels: [twoRooms()] })
  it('numbers a second room of the same type', () => {
    const h = home()
    setLang('ru')
    expect(nextRoomName(h, 'bedroom')).toBe('Спальня')
    h.levels[0]!.rooms.push({ id: 'b', type: 'bedroom', name: 'Спальня', anchor: { x: 0, y: 0 } })
    expect(nextRoomName(h, 'bedroom')).toBe('Спальня 2')
    setLang('en')
    expect(nextRoomName(h, 'bedroom')).toBe('Bedroom')
    expect(nextRoomName(h, 'living')).toBe('Living room 2')
    expect(nextRoomName(h, 'living', 'living')).toBe('Living room')
  })
  it('a room and a smaller one inside it have names of their own, whichever is first', () => {
    const outer = addRoomRect(empty(), { x: 0, y: 0 }, { x: 10, y: 10 })!, wc = [{ x: 4, y: 4 }, { x: 6, y: 6 }] as const
    const names = (l: Level) => contours(l).sort((a, b) => b.area - a.area).map((c) => c.label?.name)
    const first = setRoom(outer, { x: 2, y: 2 }, 'living', 'Living')!.level
    expect(names(setRoom(addRoomRect(first, ...wc)!, { x: 5, y: 5 }, 'bathroom', 'WC')!.level)).toEqual(['Living', 'WC'])
    const small = setRoom(addRoomRect(outer, ...wc)!, { x: 5, y: 5 }, 'bathroom', 'WC')!.level, both = setRoom(small, { x: 2, y: 2 }, 'living', 'Living')!.level
    expect(names(both)).toEqual(['Living', 'WC'])
    // The label of the big one is not in the way of the small one either.
    expect(names(moveWall(both, both.walls[4]!.id, { x: 0, y: -1 })!)).toEqual(['Living', 'WC'])
  })
  it('names a contour and renames it later', () => {
    const l = { ...twoRooms(), rooms: [] }
    const named = setRoom(l, { x: 8, y: 4 }, 'kitchen', 'Kitchen')!
    expect(contours(named.level).find((c) => c.label)?.area).toBeCloseTo(32)
    const again = setRoom(named.level, { x: 9, y: 1 }, 'dining', 'Dining')!
    expect(again.id).toBe(named.id)
    expect(again.level.rooms).toHaveLength(1)
    expect(setRoom(l, { x: 30, y: 30 }, 'other', 'x')).toBeNull()
  })
})

describe('buildings', () => {
  it('a garage attaches to the outside, shares the house wall, and has its door and name', () => {
    const base = sampleHome()
    const house: Home = { ...base, levels: [{ ...twoRooms(), id: 'l0' }] }
    const corners = attachRect(house.levels[0]!, { x: 11, y: 3 }, 3.6, 6)
    expect(corners[0]).toMatchObject({ x: 10 })
    expect(corners[2]!.x).toBeCloseTo(16)
    const l = addBuilding(house, 'l0', 'garage', corners)!.levels[0]!
    expect(l.walls).toHaveLength(8)
    expect(l.openings.at(-1)).toMatchObject({ kind: 'garage', width: 2.5 })
    expect(l.rooms.at(-1)).toMatchObject({ type: 'garage', name: 'Garage' })
    expect(areas(l)).toEqual([21.6, 32, 48])
  })
  it('is closed at a facade that is a few centimetres shorter', () => {
    const home: Home = { ...sampleHome(), levels: [empty({ walls: [wall('n', 0, 0, 3.55, 0), wall('e', 3.55, 0, 3.55, 6), wall('s', 3.55, 6, 0, 6), wall('w', 0, 6, 0, 0)] })] }
    const l = addBuilding(home, 'l', 'garage', attachRect(home.levels[0]!, { x: 1.8, y: -0.5 }, 3.6, 6))!.levels[0]!
    expect(l.rooms.map((r) => r.name)).toContain('Garage')
  })
  it('stands free on an empty level', () => {
    expect(attachRect(empty(), { x: 0, y: 0 }, 4, 3)[0]).toEqual({ x: -2, y: -1.5 })
  })
})

describe('a garage whose far wall is there already', () => {
  // A facade 12 m long, and 6 m in front of it a wall of the garden or a fence.
  const plan = (far: Wall): Home => ({ name: 'H', kind: 'house', northDeg: 0, roof: 'flat', levels: [empty({ walls: [wall('n', 0, 0, 12, 0), wall('e', 12, 0, 12, -5), wall('back', 12, -5, 0, -5), wall('w', 0, -5, 0, 0), far] })] })
  const door = (far: Wall) => {
    const home = plan(far), l = addBuilding(home, 'l', 'garage', attachRect(home.levels[0]!, { x: 2, y: 0.5 }, 3.6, 6))!.levels[0]!
    return l.openings.map((o) => ({ wall: o.wallId, at: gridPt(pointOnWall(byId(l, o.wallId), o.offset)) }))
  }
  it('has its door in its own part of it', () => {
    expect(door(wall('far', 0, 6, 12, 6))).toEqual([{ wall: 'far', at: { x: 2, y: 6 } }])
    expect(door(wall('far', -2, 6, 2.2, 6)), 'there is room for one on this wall, but half of it beside the garage').toEqual([])
  })
  it('does not put it into a wall that only crosses it', () => {
    for (const [crossing, doors] of [[wall('crossing', 1.6, 1, 1.6, 5), [{ y: [3, 3], at: { x: 0, y: 3 } }]], [wall('nearly along it, through the place for the door', -2, 2.75, 2, 3.25), []]] as const) {
      const open = empty({ walls: [crossing] }), l = addBuilding({ ...plan(wall('', 0, 0, 0, 0)), levels: [open] }, 'l', 'garage', attachRect(open, { x: 0, y: 0 }, 3.6, 6))!.levels[0]!
      expect(l.openings.map((o) => ({ y: [byId(l, o.wallId).a.y, byId(l, o.wallId).b.y], at: gridPt(pointOnWall(byId(l, o.wallId), o.offset)) })), crossing.id).toEqual(doors)
    }
  })
  it('does not put it into a fence that runs there', () => {
    const [d] = door({ ...wall('far', 0, 6, 12, 6, 0.08), fence: 1.8 })
    expect(d!.at).toEqual({ x: 2, y: 6 })
    expect(d!.wall).not.toBe('far')
  })
})

describe('what follows the plan', () => {
  it('walls that meet on a wall go on meeting when it is moved', () => {
    const v = empty({ walls: [wall('n', 0, 0, 8, 0), wall('e', 8, 0, 8, 4), wall('s', 8, 4, 0, 4), wall('w', 0, 4, 0, 0), wall('p', 4, 0, 2, 4, 0.1), wall('q', 4, 0, 6, 4, 0.1)] })
    const next = moveWall(v, 'n', { x: 0, y: -1 })!
    expect([byId(next, 'p').a, byId(next, 'q').a]).toEqual([{ x: 4, y: -1 }, { x: 4, y: -1 }])
    expect(contours(next)).toHaveLength(3)
    // Also if they run nearly the same way.
    const bent = empty({ walls: [wall('n', 0, 0, 10, 0), wall('e', 10, 0, 10, 8), wall('s', 10, 8, 0, 8), wall('w', 0, 8, 0, 0), wall('h', 0, 4, 10, 4), wall('p', 5, 0, 5, 4, 0.1), wall('q', 5, 4, 5.75, 8, 0.1)] })
    const down = moveWall(bent, 'h', { x: 0, y: 2 })!
    expect(byId(down, 'q').a).toEqual(byId(down, 'p').b)
  })
  it('panels are shown as they will lie', () => {
    const tall = empty({ walls: [wall('n', 0, 0, 6, 0), wall('e', 6, 0, 6, 10), wall('s', 6, 10, 0, 10), wall('w', 0, 10, 0, 0)] })
    expect([itemAt(tall, 'solar', { x: 3, y: 5 })!.rot % 180, itemAt(tall, 'solar', { x: 20, y: 5 })!.rot]).toEqual([90, 0])
    // The longest wall of a house with an annex may run across the ridge.
    const corners = [[0, 0], [8, 0], [8, 6], [3, 6], [3, 10], [0, 10]] as const
    const annex = empty({ walls: corners.map(([x, y], i) => { const [u, v] = corners[(i + 1) % 6]!; return wall(`w${i}`, x, y, u, v) }) })
    expect(itemAt(annex, 'solar', { x: 4, y: 3 })!.rot % 180).toBe(0)
  })
  it('the wall of a basement is not pulled over what stands in it', () => {
    const p = { id: 'p', deviceId: null, kind: 'climate_sensor' as const, roomId: null, rot: 0, anchor: { type: 'point' as const, x: 4.8, y: 2, height: 0 } }
    const room = (elevation: number) => empty({ elevation, walls: [wall('n', 0, 0, 6, 0), wall('e', 6, 0, 6, 4), wall('s', 6, 4, 0, 4), wall('w', 0, 4, 0, 0)], placements: [p] })
    const pulled = (elevation: number, by: number) => moveWall(room(elevation), 'e', { x: by, y: 0 })?.walls.find((w) => w.id === 'e')?.a.x
    expect([pulled(-2.7, -2), pulled(-2.7, -1), pulled(0, -2)]).toEqual([undefined, 5, 4])
    // Nor what hangs on a partition whose other end stays where it is.
    const hung = empty({ elevation: -2.7, walls: [wall('n', 0, 0, 6, 0), wall('e', 6, 0, 6, 4), wall('s', 6, 4, 0, 4), wall('w', 0, 4, 0, 0), wall('p', 3, 0, 3, 3)],
      placements: [{ ...p, kind: 'thermostat', anchor: { type: 'wall', wallId: 'p', offset: 2.8, height: 1.4, side: 1 } }] })
    // Its wall may go on into the earth, where nobody would find it.
    const on = { ...hung, walls: hung.walls.map((w) => (w.id === 'n' ? { ...w, b: { x: 9, y: 0 } } : w)) }
    expect([movePlacement(on, 'p', { x: 8, y: 0.2 }), movePlacement(on, 'p', { x: 5, y: 0.2 }).placements[0]!.anchor]).toMatchObject([on, { wallId: 'n', offset: 5 }])
    const near = movePlacement(on, 'p', { x: 5.8, y: 0.2 }), sel = { type: 'placement', id: 'p' } as const
    expect([nudge(near, sel, { x: 0.5, y: 0 }), duplicate(near, sel)?.level.placements[1]?.anchor]).toMatchObject([null, { offset: 5.5 }])
    expect([moveWall(hung, 's', { x: 0, y: -2 }), moveWall(hung, 's', { x: 0, y: -0.5 })?.placements.length]).toEqual([null, 1])
  })
  it('a wall of a basement stays while things would be left in the earth without it', () => {
    const stove = { id: 'i', kind: 'stove', x: 4.5, y: 2, rot: 0, w: 0.6, d: 0.6, h: 0.9 }
    const cellar = (elevation: number, x: number) => empty({ elevation, items: [{ ...stove, x }], walls: [wall('n', 0, 0, 6, 0), wall('e', 6, 0, 6, 4), wall('s', 6, 4, 0, 4), wall('w', 0, 4, 0, 0), wall('p', 3, 0, 3, 4)] })
    const left = (l: Level, ...ids: string[]) => ids.reduce(deleteWall, l).walls.length
    expect([left(cellar(-2.7, 4.5), 'e'), left(cellar(-2.7, 1.5), 'e'), left(cellar(-2.7, 4.5), 'p'), left(cellar(0, 4.5), 'e')]).toEqual([5, 4, 4, 4])
    expect(left(cellar(-2.7, 4.5), 'p', 'e'), 'drawn anew').toBe(3)
  })
  it('the copy of a sensor in a basement stays inside', () => {
    const cellar = (x: number, size: number) => empty({ elevation: -2.5, walls: [wall('n', 0, 0, size, 0), wall('e', size, 0, size, 4), wall('s', size, 4, 0, 4), wall('w', 0, 4, 0, 0)],
      placements: [{ id: 'leak', deviceId: null, kind: 'leak', rot: 0, anchor: { type: 'point', x, y: 2, height: 0 } }] })
    const copy = duplicate(cellar(3.8, 4), { type: 'placement', id: 'leak' })!
    expect(copy.level.placements[1]!.anchor).toMatchObject({ x: 3.5 })
    // Nor is it pushed into the earth, where nobody would find it.
    const at = { type: 'placement', id: 'leak' } as const, put = { x: 5, y: 2 }
    expect([nudge(cellar(3.8, 4), at, { x: 0.5, y: 0 }), nudge(cellar(3.8, 8), at, { x: 0.5, y: 0 })?.placements[0]!.anchor]).toMatchObject([null, { x: 4.3 }])
    expect([movePlacement(cellar(1, 4), 'leak', put), movePlacement(cellar(1, 8), 'leak', put)].map((l) => l.placements[0]!.anchor)).toMatchObject([{ x: 1 }, { x: 5 }])
    expect([inEarth(cellar(1, 4), put), inEarth({ ...cellar(1, 4), elevation: 0 }, put), inEarth({ ...cellar(1, 4), walls: [] }, put)]).toEqual([true, false, false])
  })
})

it('a room drawn beside another one is closed also where it stands out by ten centimetres', () => {
  const first = addRoomRect(empty(), { x: 0, y: 0 }, { x: 4, y: 3 })!
  expect(contours(addRoomRect(first, { x: 0, y: 0 }, { x: 4.1, y: -3 })!)).toHaveLength(2)
  const beside = addRoomRect(first, { x: 0, y: 0 }, { x: 4.05, y: -3 })!
  expect([contours(beside).length, Math.max(...beside.walls.flatMap((w) => [w.a.x, w.b.x]))], 'five are too few for a wall').toEqual([2, 4])
})

describe('levels', () => {
  const home = sampleHome()
  it('adds a floor above with the outer walls of the one below', () => {
    const { home: h, id } = addLevel(home, 'floor', 'Second floor', true)
    const top = h.levels.at(-1)!
    expect(top.id).toBe(id)
    expect(top.elevation).toBeCloseTo(3.1 + 2.6 + SLAB)
    expect(top.walls).toHaveLength(4)
    expect(areas(top)).toEqual([80])
    expect(addLevel(home, 'floor', 'x', false).home.levels.at(-1)!.walls).toEqual([])
  })
  it('takes the outer walls as thick as they are, whatever ends on them', () => {
    const below = empty({ walls: [wall('part', 4, 0, 4, 4, 0.1), wall('n', 0, 0, 8, 0), wall('e', 8, 0, 8, 4), wall('s', 8, 4, 0, 4), wall('w', 0, 4, 0, 0)] })
    const made = addLevel({ ...sampleHome(), levels: [below] }, 'floor', 'Up', true)
    expect(made.home.levels[1]!.walls.map((w) => w.thickness)).toEqual([0.3, 0.3, 0.3, 0.3])
  })
  it('puts a basement below ground and an attic on top, floors go under the attic', () => {
    let h = addLevel(home, 'basement', 'Basement', true).home
    expect(h.levels[0]).toMatchObject({ kind: 'basement', elevation: -2.7 })
    // Under the ground floor, so it follows the house and the garage.
    expect(h.levels[0]!.walls.length).toBeGreaterThan(4)
    h = addLevel(h, 'attic', 'Attic', false).home
    h = addLevel(h, 'floor', 'Floor', false).home
    expect(h.levels.map((l) => l.kind)).toEqual(['basement', 'floor', 'floor', 'floor', 'attic'])
    for (let i = 1; i < h.levels.length; i++) expect(h.levels[i]!.elevation).toBeCloseTo(h.levels[i - 1]!.elevation + h.levels[i - 1]!.height + SLAB)
    expect(h.levels[1]!.elevation).toBe(0)
  })
  it('keeps the slab when a height changes or a level goes', () => {
    const taller = patchLevel(home, 'l0', { height: 3.2 })
    expect(taller.levels[1]!.elevation).toBeCloseTo(3.5)
    const one = deleteLevel(home, 'l0')
    expect(one.levels).toHaveLength(1)
    expect(one.levels[0]!.elevation).toBe(0)
    expect(deleteLevel(one, 'l1')).toBe(one)
    const cellar = addLevel(one, 'basement', 'Cellar', false)
    expect(deleteLevel(cellar.home, 'l1'), 'the cellar would come up').toBe(cellar.home)
    expect(deleteLevel(cellar.home, cellar.id).levels.map((l) => l.id)).toEqual(['l1'])
  })
})

describe('snapPoint', () => {
  const walls = twoRooms().walls
  it('prefers corners, then walls, then directions, then the grid', () => {
    expect(snapPoint(walls, { x: 9.9, y: 0.1 }, 0.2)).toMatchObject({ kind: 'corner', p: { x: 10, y: 0 } })
    expect(snapPoint(walls, { x: 3.02, y: 0.1 }, 0.2)).toMatchObject({ kind: 'wall', p: { x: 3, y: 0 } })
    const axis = snapPoint(walls, { x: 3.12, y: 3.02 }, 0.2, { x: 1, y: 3 })
    expect(axis.kind).toBe('axis')
    expect(axis.p.x).toBeCloseTo(3.1)
    expect(axis.p.y).toBeCloseTo(3)
    expect(snapPoint(walls, { x: 13.03, y: 4.31 }, 0.2).p).toEqual({ x: 13.05, y: 4.3 })
  })
  it('lands a held direction exactly on a wall it crosses', () => {
    const s = snapPoint(walls, { x: 5.9, y: 3.1 }, 0.2, { x: 1, y: 3 })
    expect(s.kind).toBe('wall')
    expect(s.p.x).toBeCloseTo(6)
    expect(s.p.y).toBeCloseTo(3)
  })
  it('joins a wall when the pointer is on its face, even zoomed far in', () => {
    // The outer wall runs along x = 0 and is 0.3 thick.
    const s = snapPoint(walls, { x: 0.15, y: 3 }, 0.02, { x: 4, y: 3 })
    expect(s.kind).toBe('wall')
    expect(s.p.x).toBeCloseTo(0)
    expect(s.p.y).toBeCloseTo(3)
  })
  it('lines up with other corners', () => {
    const s = snapPoint(walls, { x: 13, y: 7.9 }, 0.2)
    expect(s.p).toEqual({ x: 13, y: 8 })
    expect(s.guides).toHaveLength(1)
  })
})

describe('History', () => {
  const doc = (name: string) => ({ ...sampleHome(), name })
  it('undoes and redoes whole documents and treats outside changes as steps', () => {
    const a = doc('a'), b = doc('b'), c = doc('c')
    let held = a
    const emit = (h: Home) => { held = h }
    const hist = new History(a, emit)
    hist.commit(b)
    hist.sync(held, emit)
    expect(held).toBe(b)
    hist.sync(c, emit) // the app replaced the document
    hist.undo()
    expect(held).toBe(b)
    hist.sync(held, emit)
    hist.undo()
    expect(held).toBe(a)
    hist.sync(held, emit)
    expect(hist.canUndo).toBe(false)
    hist.redo()
    hist.sync(held, emit)
    hist.redo()
    expect(held).toBe(c)
  })
  it('the same plan sent again after a reconnect is no step', () => {
    const a = sampleHome(), hist = new History(a, () => {})
    hist.sync(structuredClone(a), () => {})
    expect(hist.canUndo).toBe(false)
  })
  it('accepts the parent normalising what we sent without adding a step', () => {
    const a = doc('a'), b = doc('b')
    const hist = new History(a, () => {})
    hist.commit(b)
    hist.sync({ ...b }, () => {})
    hist.undo()
    expect(hist.canUndo).toBe(false)
  })
  it('a key that moves nothing leaves what can be done again', () => {
    const hist = new History(doc('a'), () => {})
    hist.commit(doc('b'))
    hist.undo()
    hist.commit(doc('a'))
    expect(hist.canRedo).toBe(true)
  })
  it('caps at 100 steps', () => {
    const hist = new History(doc('0'), () => {})
    for (let i = 1; i <= 130; i++) hist.commit(doc(String(i)))
    let n = 0
    while (hist.canUndo) (hist.undo(), n++)
    expect(n).toBe(100)
  })
})

describe('fence', () => {
  it('goes round everything, closes no room and takes a gate', () => {
    const house = twoRooms(), l = addFence(house, 1.8), added = l.walls.slice(house.walls.length)
    expect(added.map((w) => w.fence)).toEqual([1.8, 1.8, 1.8, 1.8])
    expect(added.flatMap((w) => [w.a.x, w.a.y])).toEqual([-3, -3, 13, -3, 13, 11, -3, 11])
    expect(areas(l)).toEqual(areas(house))
    expect(openingAt(l, 'door', { width: 1, height: 2.1, sill: 0 }, { x: 5, y: 11 })?.opening.wallId).toBe(added[2]!.id)
    // A device that stands further out than everything drawn is inside as well.
    const mower = { id: 'm', deviceId: null, kind: 'mower' as const, rot: 0, anchor: { type: 'point' as const, x: 15, y: 4, height: 0 } }
    expect(Math.max(...addFence({ ...house, placements: [...house.placements, mower] }, 1.8).walls.map((w) => w.a.x))).toBe(18)
    // Windows look for a house wall, and a wall drawn along a fence is still built.
    expect(openingAt(l, 'window', { width: 1, height: 1.4, sill: 0.9 }, { x: 5, y: 11 })).toBeNull()
    expect(addWall(l, { x: -3, y: -3 }, { x: 13, y: -3 })!.ids).toHaveLength(1)
  })
})

it('a wall is not stretched over another one', () => {
  const l = empty({ walls: [wall('a', 0, 0, 4, 0), wall('b', 6, 0, 9, 0)] })
  expect(setWallLength(l, 'a', 5)).not.toBeNull()
  expect(setWallLength(l, 'a', 8)).toBeNull()
  expect(moveCorner(l, { x: 4, y: 0 }, { x: 8, y: 0 })).toBeNull()
})

it('a copy at the end of a wall lies beside the first one', () => {
  const end = { id: 'sw', deviceId: null, kind: 'switch' as const, rot: 0, anchor: { type: 'wall' as const, wallId: 'mid', offset: 7.9, height: 1, side: 1 as const } }
  const l = duplicate({ ...twoRooms(), placements: [end] }, { type: 'placement', id: 'sw' })!.level
  const [a, b] = l.placements.map((p) => (p.anchor.type === 'wall' ? p.anchor.offset : NaN))
  expect(Math.abs(a! - b!)).toBeGreaterThan(0.2)
})

it('a door fits into a wall that is just long enough', () => {
  const l = empty({ walls: [wall('w', 0.7, 0, 1.6, 0, 0.1)] })
  expect(fitOpening(l, { id: 'd', wallId: 'w', kind: 'door', offset: 0.45, width: 0.8, height: 2.1, sill: 0 })).not.toBeNull()
})
