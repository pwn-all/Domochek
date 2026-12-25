import { setLang } from '../i18n'
import { describe, expect, it } from 'vitest'
import { contours, fitOpening, wallLength } from '../lib/geometry'
import { sampleHome } from '../lib/sample'
import type { Home, Level, Wall } from '../lib/types'
import { History } from './history'
import {
  SLAB, addBuilding, addFence, addLevel, addRoomRect, addWall, attachRect, deleteLevel, deleteWall, duplicate, hitTest, moveCorner, moveItem,
  moveOpening, moveWall, openingAt, newItem, nextRoomName, nudge, patchLevel, remove, setRoom, setWallLength, snapRot,
} from './ops'
import { snapPoint } from './snap'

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
    const split = addWall({ ...room, rooms: [{ ...room.rooms[0]!, anchor: { x: 2, y: 2 } }] }, { x: 2, y: 0 }, { x: 2, y: 4 })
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

  it('drops an opening that no longer fits and keeps the rest valid', () => {
    const l = moveWall(twoRooms(), 's', { x: 0, y: -7.5 })!
    expect(wallLength(byId(l, 'mid'))).toBeCloseTo(0.5)
    expect(l.openings.map((o) => o.id)).toEqual(['win'])
    expect(l.placements[0]!.anchor).toMatchObject({ offset: 0.5 })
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
})

describe('moveCorner and setWallLength', () => {
  it('moves every wall end on the corner', () => {
    const l = moveCorner(twoRooms(), { x: 10, y: 8 }, { x: 11, y: 9 })!
    expect(byId(l, 'e').b).toEqual({ x: 11, y: 9 })
    expect(byId(l, 's').a).toEqual({ x: 11, y: 9 })
  })
  it('never makes a zero-length wall', () => {
    expect(moveCorner(twoRooms(), { x: 10, y: 8 }, { x: 10, y: 0 })).toBeNull()
  })
  it('walls ending on a wall follow it', () => {
    const l = moveCorner(twoRooms(), { x: 10, y: 0 }, { x: 10, y: -2 })!
    const m = byId(l, 'mid')
    expect(m.a.x).toBeCloseTo(6)
    expect(m.a.y).toBeCloseTo(-1.2)
  })
  it('sets an exact length by moving the far end', () => {
    const l = setWallLength(twoRooms(), 'n', 12)!
    expect(wallLength(byId(l, 'n'))).toBeCloseTo(12)
    expect(byId(l, 'e').a.x).toBeCloseTo(12)
    expect(setWallLength(twoRooms(), 'n', 0)).toBeNull()
  })
})

describe('adding walls', () => {
  it('a rectangle on an empty level is four walls and one room', () => {
    const l = addRoomRect(empty(), { x: 0, y: 0 }, { x: 5, y: 4 })!
    expect(l.walls).toHaveLength(4)
    expect(areas(l)).toEqual([20])
    expect(addRoomRect(empty(), { x: 0, y: 0 }, { x: 5, y: 0.2 })).toBeNull()
  })

  it('a rectangle sharing a wall reuses it', () => {
    const first = addRoomRect(empty(), { x: 0, y: 0 }, { x: 5, y: 4 })!
    const l = addRoomRect(first, { x: 5, y: 0 }, { x: 9, y: 4 })!
    expect(l.walls).toHaveLength(7)
    expect(areas(l)).toEqual([16, 20])
    // The same rectangle again adds nothing.
    expect(addRoomRect(l, { x: 5, y: 0 }, { x: 9, y: 4 })).toBeNull()
  })

  it('only the uncovered part of a partly shared edge is added', () => {
    const first = addRoomRect(empty(), { x: 0, y: 0 }, { x: 5, y: 4 })!
    const l = addRoomRect(first, { x: 5, y: 2 }, { x: 9, y: 6 })!
    const onShared = l.walls.filter((w) => Math.abs(w.a.x - 5) < 1e-6 && Math.abs(w.b.x - 5) < 1e-6)
    expect(onShared.map(wallLength).sort()).toEqual([2, 4])
    expect(areas(l)).toEqual([16, 20])
  })

  it('walls inside a room are partitions, outside are outer walls', () => {
    const room = addRoomRect(empty(), { x: 0, y: 0 }, { x: 5, y: 4 })!
    expect(room.walls.every((w) => w.thickness === 0.3)).toBe(true)
    expect(addWall(room, { x: 2, y: 0 }, { x: 2, y: 4 }).level.walls.at(-1)!.thickness).toBe(0.15)
    expect(addWall(room, { x: 1, y: 1 }, { x: 1.02, y: 1 }).ids).toEqual([])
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
    expect(hitTest(l, { x: 8, y: 6 }, 0.1)).toEqual({ type: 'room', id: 'kitchen' })
    expect(hitTest(l, { x: 20, y: 20 }, 0.1)).toBeNull()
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
    const l = addBuilding(house, 'l0', 'garage', corners).levels[0]!
    expect(l.walls).toHaveLength(8)
    expect(l.openings.at(-1)).toMatchObject({ kind: 'garage', width: 2.5 })
    expect(l.rooms.at(-1)).toMatchObject({ type: 'garage', name: 'Garage' })
    expect(areas(l)).toEqual([21.6, 32, 48])
  })
  it('stands free on an empty level', () => {
    expect(attachRect(empty(), { x: 0, y: 0 }, 4, 3)[0]).toEqual({ x: -2, y: -1.5 })
  })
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
  it('accepts the parent normalising what we sent without adding a step', () => {
    const a = doc('a'), b = doc('b')
    const hist = new History(a, () => {})
    hist.commit(b)
    hist.sync({ ...b }, () => {})
    hist.undo()
    expect(hist.canUndo).toBe(false)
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
    // Windows look for a house wall, and a wall drawn along a fence is still built.
    expect(openingAt(l, 'window', { width: 1, height: 1.4, sill: 0.9 }, { x: 5, y: 11 })).toBeNull()
    expect(addWall(l, { x: -3, y: -3 }, { x: 13, y: -3 }).ids).toHaveLength(1)
  })
})
