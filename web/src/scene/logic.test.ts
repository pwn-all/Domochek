import { describe, expect, test } from 'vitest'
import { dangerOf } from '../lib/device-ui'
import { assignRooms, contours, distToSegment, footprints, heading, pointInPolygon, polygonArea } from '../lib/geometry'
import { sampleHome } from '../lib/sample'
import type { Device, Level, Pt, Wall } from '../lib/types'
import { swings } from './Activity'
import { adaptAnchor, deviceAnchor, faceAnchor, placeName, snapItem, wallAnchor } from './anchor'
import { offsetPolygon } from './geo'
import { bareWalls, coverOf, rectangles, roofGeometry, roofs, roofShape, roofSurface, PITCH, settleOnRoofs, spotOf } from './roof'
import { flowDirection, houseLoad, lampState, leafAt, markerValue, powerColor, roomPower, roomTemps, tempColor } from './scales'
import { onward, risesAt } from './runtime'
import { deviceModel } from './devices'
import { shortWay, skyAt, skyVector } from './sun'
import { coveredOpening, footOf } from './things'
import { along, leafUnder, ontoLeaf, swung, wallPieces, watchedOpenings, wallsGeometry, withDevice, withoutDevice, type Leaf } from './walls'

const home = sampleHome()
const ground = home.levels[0]!, upper = home.levels[1]!
const device = (id: string, kind: Device['kind'], state: Device['state'], online = true): Device =>
  ({ id, name: id, kind, adapter: 'demo', online, lastSeen: null, capabilities: 'co2' in state ? [{ id: 'co2', type: 'number', unit: 'ppm' }] : [], state })

test('two swings of one air conditioner go two ways', () => {
  const ac = (state: Device['state'], ...names: (string | undefined)[]) => swings({ ...device('ac', 'ac', state), capabilities: names.map((name, i) => ({ id: i ? 'swing_mode_2' : 'swing_mode', type: 'enum' as const, ...(name && { name }) })) })
  expect([ac({ swing_mode: 'on', swing_mode_2: 'off' }, undefined, 'Vertical swing'), ac({ swing_mode: 'off', swing_mode_2: 'on' }, undefined, 'Vertical swing'), ac({ swing_mode: 'on', swing_mode_2: 'on' }, undefined, 'Vertical swing')]).toEqual([[true, false], [false, true], [true, true]])
  expect([ac({ swing_mode: 'on' }, undefined), ac({ swing_mode: 'both' }, undefined), ac({ swing_mode: 'horizontal' }, undefined), ac({ swing_mode: 'off' }, undefined)]).toEqual([[false, true], [true, true], [true, false], [false, false]])
})

describe('walls', () => {
  const w: Wall = { id: 'w', a: { x: 0, y: 0 }, b: { x: 6, y: 0 }, thickness: 0.3 }
  const open = (id: string, kind: 'door' | 'window', offset: number, width: number, height: number, sill: number) => ({ id, wallId: 'w', kind, offset, width, height, sill })

  test('a plain wall is one full-height piece', () => {
    const [p, ...rest] = wallPieces(w, [w], [], 2.7)
    expect(rest).toHaveLength(0)
    expect(p).toMatchObject({ y0: 0, y1: 2.7 })
    expect(Math.abs(polygonArea(p!.poly))).toBeCloseTo(6 * 0.3)
  })

  test('a window leaves a piece below the sill and a lintel; a door only a lintel', () => {
    const pieces = wallPieces(w, [w], [open('a', 'window', 1.5, 1, 1.4, 0.9), open('b', 'door', 4, 0.9, 2.1, 0)], 2.7)
    expect(pieces.map((p) => [p.y0, p.y1])).toEqual([[0, 2.7], [0, 0.9], [2.3, 2.7], [0, 2.7], [2.1, 2.7], [0, 2.7]])
    const volume = pieces.reduce((s, p) => s + Math.abs(polygonArea(p.poly)) * (p.y1 - p.y0), 0)
    expect(volume).toBeCloseTo(0.3 * (6 * 2.7 - 1 * 1.4 - 0.9 * 2.1), 1)
  })

  test('openings reaching the ends or the ceiling do not leave slivers', () => {
    const pieces = wallPieces(w, [w], [open('a', 'window', 0.2, 1, 3, 0), open('b', 'window', 3, 1, 1, 1), open('c', 'window', 3.5, 1, 1, 1)], 2.7)
    expect(pieces.every((p) => p.y1 - p.y0 > 0.01 && Math.abs(polygonArea(p.poly)) > 1e-4)).toBe(true)
    expect(pieces[0]!.poly.every((p) => p.x >= 0.7 - 1e-9)).toBe(true)
  })

  test('the sample level builds, with a facade colour outside', () => {
    const list = contours(ground)
    const g = wallsGeometry(ground, (p) => list.some((c) => pointInPolygon(p, c.polygon)))
    expect(g.getAttribute('position').count).toBeGreaterThan(500)
    expect(g.getAttribute('aBase').count).toBe(g.getAttribute('position').count)
  })

  test('contact sensors, locks and gate drives belong to the nearest opening; blinds move nothing in it', () => {
    expect([...watchedOpenings(ground)]).toEqual([['o6', ['p-door', 'p-lock']], ['o10', ['p-gate']], ['o12', ['p-gate2']]])
    expect([...watchedOpenings(upper)]).toEqual([['uo1', ['p-window']]])
  })

  test('a lock on the pier beside its own door does not take the one in the next wall', () => {
    const l: Level = { ...ground, items: [], rooms: [], walls: [{ ...w, id: 'a', a: { x: 0, y: 0 }, b: { x: 4, y: 0 } }, { ...w, id: 'b', a: { x: 4, y: 0 }, b: { x: 4, y: 4 } }],
      openings: [{ ...open('mine', 'door', 2.4, 1.6, 2.1, 0), wallId: 'a' }, { ...open('next', 'door', 0.5, 0.9, 2.1, 0), wallId: 'b' }],
      placements: [{ id: 'p', deviceId: null, kind: 'lock', rot: 0, anchor: { type: 'wall', wallId: 'a', offset: 3.15, height: 1, side: 1 } }] }
    expect([...watchedOpenings(l).keys()]).toEqual(['mine'])
    expect(coveredOpening(l, { ...l.placements[0]!, kind: 'cover' })?.opening.id, 'nor do blinds').toBe('mine')
  })

  test('a gate drive put on a plain fence brings the gate with it, one put beside a gate does not', () => {
    const drive = ground.placements.find((p) => p.id === 'p-gate2')!, bare = { ...ground, openings: ground.openings.filter((o) => o.id !== 'o12') }
    expect(withDevice(ground, drive)).toEqual(ground)
    const made = withDevice(bare, drive).openings.at(-1)!
    expect(made).toMatchObject({ kind: 'garage', width: 3 })
    expect(watchedOpenings(withDevice(bare, drive)).get(made.id)).toEqual(['p-gate2'])
  })

  test('the gate drawn for a drive goes where the drive goes, a gate that somebody drew or changed stays', () => {
    const fence = (id: string, y: number) => ({ ...w, id, a: { x: 0, y }, b: { x: 14, y }, fence: 1.8 })
    const yard: Level = { ...ground, walls: [fence('w', 0), fence('far', 9)], openings: [], placements: [], items: [], rooms: [] }
    const drive = (offset: number, wallId = 'w', id = 'p') => ({ id, deviceId: null, kind: 'gate' as const, rot: 0, anchor: { type: 'wall' as const, wallId, offset, height: 1, side: 1 as const } })
    const gates = (l: Level) => l.openings.map((o) => [o.wallId, o.offset])
    const first = withDevice(yard, drive(3))
    expect([first, withDevice(first, drive(3.5)), withDevice(first, drive(11)), withDevice(first, drive(5, 'far'))].map(gates)).toEqual([[['w', 3]], [['w', 3.5]], [['w', 11]], [['far', 5]]])
    expect(gates(withoutDevice(first, 'p')), 'it went to another floor').toEqual([])
    // Brought to a gate that is there, it needs none of its own.
    const other = { ...open('mine', 'door', 5, 4, 1.6, 0), kind: 'garage' as const, wallId: 'far' }
    expect(gates(withDevice({ ...first, openings: [...first.openings, other] }, drive(5.5, 'far')))).toEqual([['far', 5]])
    for (const patch of [{ width: 4 }, { offset: 4 }]) {
      const changed = { ...first, openings: [{ ...first.openings[0]!, ...patch }] }, next = withDevice(changed, drive(5, 'far'))
      expect(next.openings[0]).toBe(changed.openings[0])
      expect(watchedOpenings(next).get(next.openings[1]!.id)).toEqual(['p'])
      expect(gates(withDevice(next, drive(9, 'far')))).toEqual([['w', changed.openings[0]!.offset], ['far', 9]])
    }
    const shared = { ...first, placements: [...first.placements, drive(3.5, 'w', 'second')] }
    expect(gates(withDevice(shared, drive(5, 'far'))), 'another drive needs it').toEqual([['w', 3], ['far', 5]])
  })

  test('a sensor belongs to the door that it sits on, not to a wide one across the room', () => {
    const level: Level = { ...ground, walls: [{ ...w, b: { x: 6, y: 0 }, thickness: 0.3 }, { ...w, id: 'far', a: { x: 0, y: 1.2 }, b: { x: 6, y: 1.2 }, thickness: 0.3 }], openings: [{ ...open('garage', 'door', 3, 4, 2.1, 0), kind: 'garage', wallId: 'far' }, open('door', 'door', 3, 0.9, 2, 0)], placements: [] }
    const on = (kind: 'contact' | 'cover', openings = level.openings) => [...watchedOpenings({ ...level, openings, placements: [{ id: 's', deviceId: null, kind, rot: 0, anchor: { type: 'wall', wallId: 'w', offset: 3, height: 2, side: -1 } }] }).keys()]
    expect(on('contact')).toEqual(['door'])
    expect(on('contact', level.openings.slice(0, 1)), 'one that is not drawn').toEqual([])
    expect(on('cover'), 'nor do its blinds lift the garage door').toEqual([])
  })

  test('blinds that hang on the next piece of a straight wall go with their window', () => {
    const walls = [{ ...w, b: { x: 3, y: 0 }, thickness: 0.2 }, { ...w, id: 'next', a: { x: 3, y: 0 }, b: { x: 8, y: 0 }, thickness: 0.2 }], win = { ...open('win', 'window', 0.65, 1, 1.4, 0.9), wallId: 'next' }
    const level: Level = { ...ground, walls, openings: [win], rooms: [], placements: [{ id: 'c', deviceId: null, kind: 'cover', rot: 0, anchor: { type: 'wall', wallId: 'w', offset: 2.95, height: 1.5, side: 1 } }] }
    expect(along(level, [{ ...win, offset: 2 }])[0]!.anchor).toMatchObject({ wallId: 'next', offset: expect.closeTo(1.3), side: 1 })
    expect(along(level, [{ ...win }])[0], 'the window has not moved').toBe(level.placements[0])
    expect(along({ ...level, walls: [walls[0]!, { ...walls[1]!, b: { x: 3, y: 5 } }] }, [{ ...win, offset: 2 }])[0]!.anchor, 'not round a corner').toMatchObject({ wallId: 'w', offset: 2.95 })
  })

  test('a lock on the leaf swings with it, one on the frame stays', () => {
    const lock = (offset: number) => ({ id: 'k', deviceId: null, kind: 'lock' as const, rot: 0, anchor: { type: 'wall' as const, wallId: 'w', offset, height: 1.05, side: 1 as const } })
    const level: Level = { ...ground, walls: [w], openings: [open('door', 'door', 2, 0.9, 2.1, 0)], placements: [] }
    const leaf = { openingId: 'door', x: 1.58, z: 0, ry: 0, rest: 0, open: -1.3 } as Leaf
    expect([leafUnder(level, [leaf], lock(2.3)), leafUnder(level, [leaf], lock(2.5)), leafUnder(level, [{ ...leaf, lift: 2 }], lock(2.3))]).toEqual([leaf, undefined, undefined])
    const at = swung(leaf, { x: 2.3, y: 0.1 }, -Math.PI / 2)
    expect([at.x, at.y]).toEqual([expect.closeTo(1.48), expect.closeTo(0.72)])
    // The wall is thicker than its door: the lock lies on the leaf, on the side where it was put.
    const on = (ry: number, p: { x: number; y: number }) => { const q = ontoLeaf({ ...leaf, ry }, p); return [+q.x.toFixed(3), +q.y.toFixed(3)] }
    expect([on(0, { x: 2.3, y: 0.15 }), on(0, { x: 2.3, y: -0.15 }), on(-Math.PI / 2, { x: 1.43, y: 0.7 })]).toEqual([[2.3, 0.02], [2.3, -0.02], [1.56, 0.7]])
  })

  test('blinds on a window beside a garage door leave the door alone, a cover on the door moves it', () => {
    const cover = (offset: number) => ({ id: 'c', deviceId: null, kind: 'cover' as const, rot: 0, anchor: { type: 'wall' as const, wallId: 'w', offset, height: 1.5, side: 1 as const } })
    const level = (offset: number): Level => ({ ...ground, walls: [{ ...w, thickness: 0.2 }], openings: [{ ...open('garage', 'door', 2, 2.5, 2.1, 0), kind: 'garage' }, open('win', 'window', 3.7, 0.6, 1, 0.9)], placements: [cover(offset)] })
    expect([...watchedOpenings(level(3.7))]).toEqual([])
    expect([...watchedOpenings(level(2))]).toEqual([['garage', ['c']]])
  })
})

describe('roof', () => {
  const rect = [{ x: 0, y: 0 }, { x: 10, y: 0 }, { x: 10, y: 8 }, { x: 0, y: 8 }]
  test('a rectangle gets a gable with the ridge along its longer side', () => {
    const s = roofShape(rect, 'gable')
    expect(s).toMatchObject({ type: 'gable', c: { x: 5, y: 4 }, len: 10.3, span: 8.3 })
    expect(s.type === 'gable' && Math.abs(s.dir.x)).toBeCloseTo(1)
  })
  test('anything else, or a flat roof, is flat and reaches the outside of the walls', () => {
    const l = [...rect.slice(0, 3), { x: 5, y: 8 }, { x: 5, y: 4 }, { x: 0, y: 4 }]
    expect(roofShape(l, 'gable').type).toBe('flat')
    const flat = roofShape(rect, 'flat')
    expect(flat.type === 'flat' && Math.abs(polygonArea(flat.polygon))).toBeCloseTo(10.3 * 8.3)
  })
  test('a house with an annex is split into rectangles, the largest first, however it is turned', () => {
    const l: Pt[] = [{ x: 0, y: 0 }, { x: 10, y: 0 }, { x: 10, y: 5 }, { x: 13, y: 5 }, { x: 13, y: 8 }, { x: 0, y: 8 }]
    const turn = (p: Pt) => ({ x: p.x * Math.cos(0.5) - p.y * Math.sin(0.5), y: p.x * Math.sin(0.5) + p.y * Math.cos(0.5) })
    for (const shape of [l, l.map(turn)]) expect(rectangles(shape)!.map((r) => Math.round(Math.abs(polygonArea(r))))).toEqual([80, 9])
    expect(rectangles([...l.slice(0, 4), { x: 11, y: 8 }, { x: 0, y: 8 }])).toBeNull()
  })
  test('the sample has a gable over the house and a flat roof over the garage', () => {
    const all = roofs(home), list = all.filter((r) => !r.item)
    expect(all.filter((r) => r.item).map((r) => r.item!.kind)).toEqual(['gazebo'])
    expect(list.map((r) => [r.shape.type, r.level, r.main, r.base])).toEqual([['flat', 0, false, 2.8], ['gable', 1, true, 5.7]])
    expect(roofs({ ...home, roof: 'none' }).filter((r) => !r.item)).toEqual([])
  })
  test('one roof covers a room and what stands free in it, on a terrace each room has its own', () => {
    const box = (id: string, from: number, to: number) => [[from, from, to, from], [to, from, to, to], [to, to, from, to], [from, to, from, from]].map(([x1, y1, x2, y2], i) => ({ id: id + i, a: { x: x1!, y: y1! }, b: { x: x2!, y: y2! }, thickness: 0.3 }))
    const bare = { openings: [], rooms: [], placements: [], items: [] }, low = { ...ground, ...bare, walls: [...box('hall', 0, 10), ...box('pod', 6, 9)] }
    const sizes = (levels: Level[]) => roofs({ ...home, roof: 'flat', levels }).map((r) => r.level + ':' + Math.round(r.shape.type === 'flat' ? Math.abs(polygonArea(r.shape.polygon)) : 0))
    expect(sizes([low])).toEqual(['0:106'])
    const up = { ...upper, ...bare, walls: box('up', 0, 0.8) }, terrace = { ...low, rooms: [{ id: 't', type: 'terrace' as const, name: '', anchor: { x: 2, y: 2 } }] }
    expect(sizes([low, up]).filter((s) => s.startsWith('0'))).toHaveLength(1)
    expect(sizes([terrace, up]).filter((s) => s.startsWith('0'))).toEqual(['0:11'])
  })
  test('what the floor above leaves open of a room gets a roof, and nothing of it reaches into that floor', () => {
    const walls = (id: string, shape: [number, number][]) => shape.map(([x, y], i) => ({ id: id + i, a: { x, y }, b: { x: shape[(i + 1) % shape.length]![0], y: shape[(i + 1) % shape.length]![1] }, thickness: 0.3 }))
    const box = (x0: number, y0: number, x1: number, y1: number): [number, number][] => [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
    const bare = { openings: [], rooms: [], placements: [], items: [] }
    const cases: [string, [number, number][], number][] = [
      ['over most of it', box(0, 0, 6, 8), 1], ['over less than half', box(0, 0, 4, 8), 1], ['across the middle', box(3, 0, 7, 8), 2], ['in a corner', box(0, 0, 6, 5), 1],
      ['with room all round', box(3, 2, 7, 6), 2], ['slanted', [[0, 0], [7, 0], [3, 8], [0, 8]], 1], ['turned, with room all round', [[5, 1], [8, 4], [5, 7], [2, 4]], 2],
      ['reaching out over it', box(-1, -1, 6, 9), 1], ['all over it', box(0, 0, 10, 8), 0], ['a hand narrower', box(0.1, 0.1, 9.9, 7.9), 0],
    ]
    for (const [name, shape, count] of cases) {
      const levels = [{ ...ground, ...bare, walls: walls('g', box(0, 0, 10, 8)) }, { ...upper, ...bare, walls: walls('u', shape) }]
      const own = roofs({ ...home, levels }).filter((r) => r.level === 0), floor = footprints(levels[1]!)[0]!
      expect(own, name).toHaveLength(count)
      for (let x = 0.35; x < 10; x += 0.5)
        for (let y = 0.35; y < 8; y += 0.5) {
          const p = { x, y }, edge = Math.min(...floor.map((a, i) => distToSegment(p, a, floor[(i + 1) % floor.length]!)))
          // The walls of the upper floor stand on the line between them.
          if (edge > 0.25 && count) expect(own.some((r) => roofSurface(r, p)), `${name}: ${x}, ${y}`).toBe(!pointInPolygon(p, floor))
        }
    }
  })
  test('two rooms side by side have no parapet between them, and a narrow strip none inside', () => {
    const walls = (id: string, x0: number, y0: number, x1: number, y1: number) => [[x0, y0, x1, y0], [x1, y0, x1, y1], [x1, y1, x0, y1], [x0, y1, x0, y0]].map(([ax, ay, bx, by], i) => ({ id: id + i, a: { x: ax!, y: ay! }, b: { x: bx!, y: by! }, thickness: 0.3 }))
    const bare = { openings: [], rooms: [], placements: [], items: [] }, up = { ...upper, ...bare, walls: walls('u', 0, 0, 10, 6) }
    const low = (...more: Level['walls']) => roofs({ ...home, levels: [{ ...ground, ...bare, walls: [...walls('g', 0, 0, 10, 6), ...more] }, up] }).filter((r) => r.level === 0).map((r) => r.shape.type === 'flat' && r.shape.low)
    const garage = walls('a', 10, 0, 14, 4).slice(0, 3)
    expect([low(...garage), low(...garage, ...walls('b', 10, 4, 14, 6).slice(1, 3)), low(...garage, ...walls('c', 0, 6, 4, 9).slice(1))]).toEqual([[false], [true, true], [false, false]])
    const wide = (w: number) => { const g = roofGeometry({ shape: { type: 'flat', polygon: [{ x: 0, y: 0 }, { x: w, y: 0 }, { x: w, y: 5 }, { x: 0, y: 5 }] }, base: 3, level: 0, main: false }); g.computeBoundingBox(); return g.boundingBox! }
    expect([wide(0.31).min.x, wide(0.31).max.x]).toEqual([expect.closeTo(0), expect.closeTo(0.31)])
  })
  test('a cellar reaching out under the yard gets no roof: the ground is over it', () => {
    const cellar = { ...ground, id: 'c', elevation: -2.7, height: 2.4, walls: ground.walls.map((w) => ({ ...w, a: { x: w.a.x * 1.5, y: w.a.y }, b: { x: w.b.x * 1.5, y: w.b.y } })), items: [] }
    const of = (elevation: number) => { const h = { ...home, levels: [{ ...cellar, elevation }, ...home.levels] }, list = roofs(h); return [list.filter((r) => r.level === 0).length > 0, coverOf(h, 0, list)({ x: 14.5, y: 4 })] }
    expect(of(-2.7)).toEqual([false, true])
    expect(of(-1.4), 'one that stands half out of it has a roof').toEqual([true, true])
  })
  test('two buildings that touch at a corner get a roof each and none over the yard between them, both in one style', () => {
    const box = (id: string, x0: number, y0: number, x1: number, y1: number) => [[x0, y0, x1, y0], [x1, y0, x1, y1], [x1, y1, x0, y1], [x0, y1, x0, y0]].map(([ax, ay, bx, by], i) => ({ id: id + i, a: { x: ax!, y: ay! }, b: { x: bx!, y: by! }, thickness: 0.3 }))
    const shed = box('s', -8, 14, 0, 18), of = (walls: Level['walls']) => roofs({ ...home, roof: 'gable', levels: [{ ...ground, walls, openings: [], rooms: [], placements: [], items: [] }] })
    const yard = { x: -3, y: 12 }
    const both = of([...box('h', 0, 0, 5, 14), ...shed])
    expect(both.map((r) => r.shape.type)).toEqual(['gable', 'gable'])
    expect(both.some((r) => roofSurface(r, yard))).toBe(false)
    // The house is not square, so neither it nor its shed has a gable.
    const crooked = box('h', 0, 0, 5, 14)
    crooked[0]!.a = crooked[3]!.b = { x: 0, y: 1 }
    expect(of([...crooked, ...shed]).map((r) => r.shape.type)).toEqual(['flat', 'flat'])
  })
  test('a panel on the roof follows the pitch of its side', () => {
    const gable = roofs(home)[1]!
    const south = roofSurface(gable, { x: 3, y: 6 })!, north = roofSurface(gable, { x: 3, y: 2 })!
    // Turning "up" around the ridge by the tilt must lean the panel downhill: towards plan-down on the south side.
    const leanY = (s: typeof south) => Math.sin(s.tilt) * s.dir.x
    expect(Math.abs(south.tilt)).toBeCloseTo(PITCH)
    expect(leanY(south)).toBeGreaterThan(0)
    expect(leanY(north)).toBeLessThan(0)
    expect(south.y).toBeCloseTo(north.y)
    expect(roofSurface(gable, { x: 3, y: 4.1 })!.y).toBeGreaterThan(south.y + 1)
    expect(roofSurface(gable, { x: 20, y: 4 })).toBeNull()
  })
  test('offsetPolygon grows a polygon whatever its winding', () => {
    expect(Math.abs(polygonArea(offsetPolygon(rect, 0.5)))).toBeCloseTo(11 * 9)
    expect(Math.abs(polygonArea(offsetPolygon([...rect].reverse(), -0.5)))).toBeCloseTo(9 * 7)
  })
  test('footprints of the sample are what the roofs assume', () => {
    expect(footprints(upper)).toHaveLength(1)
  })
})

describe('sun', () => {
  test('it goes on the short way round, also after days', () => {
    expect([[350, 10], [10, 350], [719, 1], [-725, 2]].map(([from, to]) => shortWay(from!, to!))).toEqual([20, -20, 2, 7])
  })
  test('bearings map to plan axes through northDeg', () => {
    const close = (v: number[], e: number[]) => v.forEach((x, i) => expect(x).toBeCloseTo(e[i]!))
    close(skyVector(0, 0, 0), [0, 0, -1])
    close(skyVector(90, 0, 0), [1, 0, 0])
    close(skyVector(90, 0, 90), [0, 0, -1])
    close(skyVector(180, 90, 0), [0, 1, 0])
  })
  test('day is bright, night is dim moonlight from above, and on a light page the evening stays soft', () => {
    const day = skyAt({ azimuth: 180, altitude: 50 }, 0, true), dusk = skyAt({ azimuth: 270, altitude: 2 }, 0, true), night = skyAt({ azimuth: 0, altitude: -30 }, 0, true)
    expect(day.night).toBe(0)
    expect(dusk.color.r).toBeGreaterThan(dusk.color.b * 1.5)
    expect(dusk.dir[1]).toBeGreaterThan(0.1)
    expect(skyAt({ azimuth: 0, altitude: -30 }, 0, false).hemi).toBeGreaterThan(night.hemi * 1.5)
    expect(night.night).toBe(1)
    expect(night.intensity).toBeLessThan(day.intensity / 2)
    expect(night.dir[1]).toBeGreaterThan(0.5)
    expect(skyAt({ azimuth: 0, altitude: -4 }, 0, true).intensity).toBe(0)
  })
})

describe('scales', () => {
  test('temperature runs blue, green, red and clamps', () => {
    expect(tempColor(10).b).toBeGreaterThan(tempColor(10).r)
    expect(tempColor(30).r).toBeGreaterThan(tempColor(30).b * 2)
    const n = tempColor(21.5)
    expect(n.g).toBeGreaterThan(Math.max(n.r, n.b))
    expect(tempColor(-40).getHex()).toBe(tempColor(15).getHex())
  })
  test('power gets darker with load', () => {
    const lum = (w: number) => powerColor(w, 2000).getHSL({ h: 0, s: 0, l: 0 }).l
    expect(lum(0)).toBeGreaterThan(lum(200))
    expect(lum(200)).toBeGreaterThan(lum(2000))
    expect(lum(9999)).toBe(lum(2000))
  })
  test('a drive says how far a door is open, a contact only where no drive tells', () => {
    const contact = { kind: 'contact' as const, d: device('c', 'contact', { contact: true }) }, drive = (state: Device['state'], online = true) => ({ kind: 'gate' as const, d: device('g', 'gate', state, online) })
    expect([[contact], [contact, drive({ position: 25 })], [drive({ status: 'closed' }), contact], [contact, drive({})], [contact, drive({ position: 25 }, false)], [drive({ position: 25 }, false)], [{ ...contact, d: undefined }], []].map(leafAt)).toEqual([1, 0.25, 0, 1, 1, 0.25, 0, 0])
    expect(leafAt([contact, { kind: 'cover', d: device('r', 'cover', { status: 'closed' }) }]), 'the drive of a roller door').toBe(0)
    const shut = { ...contact, d: device('c', 'contact', { contact: false }) }, away = { ...contact, d: device('c', 'contact', { contact: false }, false) }, second = { ...contact, d: device('c', 'contact', { contact_2: false }) }
    expect([[shut, drive({ position: 100 }, false)], [shut, drive({})], [away, drive({ position: 100 }, false)], [{ ...contact, d: device('c', 'contact', {}) }, drive({ position: 100 }, false)], [second, drive({ position: 100 }, false)]].map(leafAt), 'it was shut by hand after the drive went away').toEqual([0, 0, 1, 1, 0])
    const two = { kind: 'gate' as const, d: { ...device('g', 'gate', { position_2: 40 }), capabilities: ['position', 'position_2'].map((id) => ({ id, type: 'number' as const, writable: true })) } }
    expect(leafAt([contact, two]), 'one of two drives has told').toBe(0.4)
    expect([drive({ contact: true }), drive({ contact: true, position: 0 })].map((x) => leafAt([x])), 'a drive with a contact of its own').toEqual([1, 0])
  })
  test('rooms collect their sensors and loads', () => {
    const bind = (id: string) => ground.placements.find((p) => p.id === id)!
    const level = { ...ground, placements: [{ ...bind('p-climate'), deviceId: 'c' }, { ...bind('p-thermo'), deviceId: 't' }, { ...bind('p-plug-kitchen'), deviceId: 'p' }, { ...bind('p-meter'), deviceId: 'm' }, { ...bind('p-lamp'), deviceId: 'l' }] }
    const devices = { c: device('c', 'climate_sensor', { temperature: 20 }), t: device('t', 'thermostat', { temperature: 23 }), p: device('p', 'plug', { power: 90 }), m: device('m', 'meter', { power: 900 }), l: device('l', 'light', { power: 7 }) }
    const list = contours(level)
    // Anything that measures the air counts, whatever else it is; the water of a boiler does not.
    const shown = { ...level, placements: [{ ...bind('p-plug-kitchen'), deviceId: 'v' }, { ...bind('p-lamp'), deviceId: 'b' }] }
    expect([...roomTemps(shown, list, { v: device('v', 'dehumidifier', { temperature: 24 }), b: device('b', 'boiler', { temperature: 60 }) })]).toEqual([['r-kitchen', 24]])
    expect([...roomTemps(level, list, devices)]).toEqual([['r-kitchen', 20], ['r-hall', 23]])
    expect(Object.fromEntries(roomPower(level, list, devices))).toEqual({ 'r-kitchen': 90, 'r-living': 7 })
  })
  test('a plug strip counts with all its sockets, and what is away with none', () => {
    const level = { ...ground, placements: [{ ...ground.placements.find((p) => p.id === 'p-plug-kitchen')!, deviceId: 'p' }] }
    const strip = (online: boolean) => device('p', 'plug', { power: 40, power_2: 25 }, online)
    expect([...roomPower(level, contours(level), { p: strip(true) }).values()]).toEqual([65])
    expect([...roomPower(level, contours(level), { p: strip(false) }).values()]).toEqual([])
    expect(markerValue('plug', strip(true))).toBe('65 W')
    expect(markerValue('plug', strip(false))).toBeNull()
    const sash = (state: Device['state']) => markerValue('contact', { ...strip(false), kind: 'contact', capabilities: [], state })
    expect([sash({ contact: true, lock: false }), sash({ contact: false, lock: false }), sash({ contact: false, lock: true })], 'shut and not locked is not open').toEqual(['open', 'not locked', null])
    const wish = (writable: boolean) => ({ ...strip(true), kind: 'climate_sensor' as const, state: { temperature: 28 }, capabilities: [{ id: 'temperature', type: 'number' as const, unit: '°C', writable }] })
    expect([true, false].map((w) => markerValue('climate_sensor', wish(w))), 'what is wished is no reading').toEqual([null, '28.0°'])
    const soil = (unit: string) => ({ ...device('s', 'planter', { soil_moisture: 350 }), capabilities: [{ id: 'soil_moisture', type: 'number' as const, unit }] })
    expect(['%', 'ppm'].map((unit) => markerValue('planter', soil(unit)))).toEqual(['350 %', '350 ppm'])
  })
  test('flow direction follows the sign conventions', () => {
    expect(flowDirection('solar', 1200)).toBe(1)
    expect(flowDirection('meter', 300)).toBe(1)
    expect(flowDirection('meter', -300)).toBe(-1)
    expect(flowDirection('battery', 500)).toBe(-1)
    expect(flowDirection('battery', -500)).toBe(1)
    expect(flowDirection('ev_charger', 7400)).toBe(-1)
    expect(flowDirection('ev_charger', 0)).toBe(0)
    expect(houseLoad([{ kind: 'solar', power: 2000 }, { kind: 'meter', power: -300 }, { kind: 'battery', power: 500 }, { kind: 'ev_charger', power: 0 }])).toBe(1200)
  })
  test('lamps respect on, brightness and colour', () => {
    expect(lampState(device('l', 'light', { on: false, brightness: 80 })).level).toBe(0)
    expect(lampState(device('l', 'light', { on: true, brightness: 50 })).level).toBe(0.5)
    expect(lampState(device('l', 'light', { on: true }, false)).level).toBe(0)
    // A dimmer that only tells how bright it is.
    expect([100, 40, 0].map((brightness) => lampState({ ...device('l', 'light', { brightness }), capabilities: [{ id: 'brightness', type: 'number', writable: true }] }).level)).toEqual([1, 0.4, 0])
    // Two circuits in one device, and only the second one is on.
    const two = device('l', 'light', { on: false, on_2: true, brightness: 10, brightness_2: 100, color: '#ff0000' })
    two.capabilities = ['on', 'on_2'].map((id) => ({ id, type: 'bool' as const, writable: true })).concat(['brightness', 'brightness_2'].map((id) => ({ id, type: 'number', writable: true, max: 100 })) as never)
    expect([lampState(two).level, lampState({ ...two, state: { ...two.state, on: true, on_2: false } }).level, lampState(two).color.r]).toEqual([1, 0.1, 1])
    const warm = lampState(device('l', 'light', { on: true, color_temp: 2200 })).color, cold = lampState(device('l', 'light', { on: true, color_temp: 6500 })).color
    expect(warm.b).toBeLessThan(cold.b)
    expect(lampState(device('l', 'light', { on: true, color: '#00ff00' })).color.g).toBe(1)
  })
})

describe('anchors', () => {
  test('wall kinds snap to the nearest wall face on the pointer side', () => {
    expect(wallAnchor(ground, { x: 3.02, y: 0.4 }, 1.5)).toEqual({ type: 'wall', wallId: 'g-n', offset: 3, height: 1.5, side: -1 })
    expect(wallAnchor(ground, { x: 3, y: -0.4 }, 1.5)).toMatchObject({ wallId: 'g-n', side: 1 })
    expect(deviceAnchor(ground, 'camera', { x: 5.8, y: 3 })).toMatchObject({ type: 'wall', wallId: 'g-1', height: 2.5 })
  })
  test('a tapped wall face keeps its side and height, also in a corner', () => {
    expect(faceAnchor(ground, { x: 3.02, y: -0.15 }, 2.11, { x: 0, y: -1 })).toEqual({ type: 'wall', wallId: 'g-n', offset: 3, height: 2.1, side: 1 })
    expect(faceAnchor(ground, { x: 3, y: 0.15 }, 1, { x: 0, y: 1 })).toMatchObject({ wallId: 'g-n', side: -1 })
    // The outer face of the west wall right at the corner with the north wall.
    expect(faceAnchor(ground, { x: -0.15, y: 0.02 }, 1, { x: -1, y: 0 })).toMatchObject({ wallId: 'g-w', side: 1 })
    expect(faceAnchor(ground, { x: 3, y: 3 }, 1, { x: 0, y: 1 })).toBeNull()
  })
  test('a dot stays where it was put once its type is known, unless the walls were cut', () => {
    const wall = faceAnchor(ground, { x: 3, y: -0.15 }, 1.8, { x: 0, y: -1 })!
    expect(adaptAnchor(ground, wall, 'camera', false)).toEqual(wall)
    expect(adaptAnchor(ground, wall, 'camera', true)).toMatchObject({ height: 2.5 })
    expect(adaptAnchor(ground, { ...wall, wallId: 'f-n' }, 'camera', true), 'a fence is lower than that').toMatchObject({ height: 1.6 })
    expect(adaptAnchor(ground, { type: 'point', x: 3, y: -2.5, height: 0 }, 'camera', false)).toEqual({ type: 'point', x: 3, y: -2.5, height: 2.5 })
    // Next to a fence it goes on the fence, no higher than that is.
    expect(adaptAnchor(ground, { type: 'point', x: 3, y: -4, height: 0 }, 'camera', false)).toMatchObject({ type: 'wall', wallId: 'f-n', height: 1.6 })
    expect(adaptAnchor(ground, { type: 'point', x: 3, y: -0.6, height: 0 }, 'camera', false)).toMatchObject({ wallId: 'g-n', side: 1 })
    expect(adaptAnchor(ground, { type: 'point', x: 2.6, y: 4.6, height: 0.45 }, 'plug', true)).toMatchObject({ height: 0.45 })
    // A lamp put on a table stands on it.
    expect(adaptAnchor(ground, { type: 'point', x: 2.6, y: 4.6, height: 0.45 }, 'light', true)).toMatchObject({ height: 0.79 })
    expect(footOf(ground, 'light', { x: 2.6, y: 4.6, height: 0.79 }), 'no post through the table').toBeCloseTo(0.39)
    expect(footOf({ items: [] }, 'light', { x: 2.6, y: 4.6, height: 0.79 }), 'the table was taken away').toBe(0.79)
    // On a deck, or beside the table, it stands on the ground as everywhere.
    expect(adaptAnchor(ground, { type: 'point', x: -2.1, y: 4.7, height: 0.12 }, 'light', false)).toMatchObject({ height: 1.5 })
    expect([footOf(ground, 'light', { x: 2.6, y: 4.6, height: 2.4 }), footOf(ground, 'light', { x: -2.1, y: 4.7, height: 1.5 })]).toEqual([2.4, 1.5])
  })
  test('a device on the roof follows its shape, belongs to no room and moves with the roof', () => {
    const p = { id: 'r', deviceId: null, kind: 'weather' as const, rot: 0, anchor: { type: 'point' as const, x: 3, y: 2, height: 9, on: 'roof' as const } }
    const on = (roof: 'none' | 'flat' | 'gable') => { const h = { ...home, roof, levels: [ground, { ...upper, placements: [p] }] }; return { h: settleOnRoofs(h, roofs(h)), list: roofs(h) } }
    const height = (roof: 'none' | 'flat' | 'gable') => on(roof).h.levels[1]!.placements[0]!.anchor.height
    expect(height('flat')).toBeCloseTo(upper.height + 0.14)
    expect(height('gable')).toBeGreaterThan(height('flat') + 0.5)
    expect(height('none')).toBe(upper.height)
    const { h, list } = on('gable'), spot = spotOf(h.levels[1]!, 1, h.levels[1]!.placements[0]!, list)!
    expect(list[Number(spot.levelId.slice(5))]!.level).toBe(1)
    expect(assignRooms(h).levels[1]!.placements[0]!.roomId).toBeNull()
    expect(placeName(upper, p.anchor)).toBe('Roof')
  })
  test('free kinds rest on the floor at their usual height', () => {
    expect(deviceAnchor(ground, 'light', { x: 3.02, y: 3.99 })).toEqual({ type: 'point', x: 3, y: 4, height: 1.5 })
    // A lantern on the fence stays on it, also while a floor is open.
    const fenced = { walls: [...ground.walls, { id: 'f', a: { x: -4, y: -4 }, b: { x: 12, y: -4 }, thickness: 0.05, fence: 1.8 }] }
    expect(deviceAnchor(fenced, 'light', { x: 3, y: -3.8 }, 1.2, { type: 'wall', wallId: 'f', offset: 1, height: 1.2, side: 1 })).toMatchObject({ type: 'wall', wallId: 'f' })
    expect(deviceAnchor(fenced, 'camera', { x: 3, y: -3.8 })).not.toMatchObject({ wallId: 'f' })
  })
  test('what stands free is not pulled to a wall far away, and panels to none at all', () => {
    const before = { type: 'point' as const, x: 3, y: -4, height: 0 }, go = (kind: 'solar' | 'camera', y: number) => deviceAnchor(ground, kind, { x: 3, y }, 0, before)
    for (const kind of ['solar', 'camera'] as const) expect(go(kind, -2.5)).toEqual({ type: 'point', x: 3, y: -2.5, height: 0 })
    expect(go('camera', -0.4)).toMatchObject({ wallId: 'g-n' })
    expect(go('solar', -0.4).type).toBe('point')
    // An inverter stays on the walls.
    expect(deviceAnchor(ground, 'solar', { x: 3, y: -2.5 }, 1.5, { type: 'wall', wallId: 'g-n', offset: 1, height: 1.5, side: 1 }).type).toBe('wall')
  })
  test('furniture snaps to the grid and backs against a near wall', () => {
    const shelf = { kind: 'bookshelf', w: 1, d: 0.6, rot: 30 }
    expect(snapItem(ground, shelf, { x: 3.03, y: 4.01 })).toEqual({ x: 3.05, y: 4, rot: 30 })
    const at = snapItem(ground, shelf, { x: 3, y: 0.6 })
    expect(at.y).toBeCloseTo(0.45)
    // Back to the north wall: the front faces plan-down.
    expect(heading(at.rot).y).toBeCloseTo(1)
    // In the corner its side does not stick into the other wall.
    expect(snapItem(ground, shelf, { x: 0.6, y: 0.4 }).x).toBeGreaterThan(0.5)
    // What has no back stays as it was turned: a rug, and a car that would go through the other wall of its garage.
    // In a corner of 37° it moves along the wall behind it, and not through it.
    const slant = (id: string, ax: number, ay: number, bx: number, by: number) => ({ id, a: { x: ax, y: ay }, b: { x: bx, y: by }, thickness: 0.3 })
    const sharp = { ...ground, openings: [], items: [], walls: [slant('n', 0, 0, 8, 0), slant('e', 8, 0, 8, 4), slant('s', 8, 4, 3, 4), slant('w', 3, 4, 0, 0)] }
    expect(snapItem(sharp, { kind: 'wardrobe', w: 1.6, d: 0.6, rot: 0 }, { x: 0.4, y: 0.05 })).toMatchObject({ y: expect.closeTo(0.45, 2), x: expect.closeTo(0.5625 + 0.1875 + 0.8, 2) })
    // Brought to the wide side of a narrow corner it stays in the room.
    const wedge = { ...ground, openings: [], items: [], walls: [slant('n', 0, 0, 5, 0), slant('e', 5, 0, 5, 5), slant('d', 5, 5, 0, 0)] }
    expect(snapItem(wedge, { kind: 'sofa', w: 2.1, d: 0.95, rot: 0 }, { x: 0.55, y: 0.2 })).toMatchObject({ y: expect.closeTo(0.625, 2), x: expect.closeTo(1.1 + 0.15 * Math.SQRT2 + 1.05, 2) })
    // And keeps off one that is shorter than the thing is deep.
    const short = { ...ground, openings: [], items: [], walls: [{ ...slant('n', 0, 0, 5, 0), thickness: 0.2 }, { ...slant('r', 0, 0, 0, 0.7), thickness: 0.2 }] }
    expect(snapItem(short, { kind: 'bed', w: 1.6, d: 2.05, rot: 0 }, { x: 0.5, y: 0.25 })).toMatchObject({ x: expect.closeTo(0.9, 2), y: expect.closeTo(1.125, 2) })
    for (const kind of ['rug', 'car']) expect(snapItem(ground, { kind, w: 1.85, d: 4.5, rot: 90 }, { x: 3, y: 1.5 })).toEqual({ x: 3, y: 1.5, rot: 90 })
  })
})

test('what a sensor warns about, the gravest first', () => {
  expect(dangerOf(device('a', 'climate_sensor', { co2: 1199 }))).toBeNull()
  expect(dangerOf(device('a', 'climate_sensor', { co2: 1200 }))).toBe('co2')
  expect(dangerOf(device('a', 'smoke', { smoke: true, gas_leak: true, co2: 3000 }))).toBe('smoke')
  // What an unreachable sensor said last is no news.
  expect(dangerOf(device('a', 'leak', { leak: true }, false))).toBeNull()
})

test('the storeys rise one after the other, and all are there when the house is', () => {
  expect([0, 1, 2].map((i) => risesAt(i, 3))).toEqual([0, 0.16, 0.32])
  for (const n of [4, 6, 9]) expect(risesAt(n - 1, n) + 0.55, `${n} levels`).toBeLessThanOrEqual(1 + 1e-9)
})

test('a weather station on a roof stands on a mast of its own and does not reach down into the house', () => {
  const foot = (h: number) => { const g = deviceModel('light', h); g.computeBoundingBox(); return +g.boundingBox!.min.y.toFixed(2) }
  expect([0.3, 0.6, 0.75].map(foot), 'a lamp ends at what it stands on').toEqual([-0.3, -0.6, -0.75])
  const camera = (h: number) => { const g = deviceModel('camera', h); g.computeBoundingBox(); return g.boundingBox! }
  expect(camera(0).min.y, 'a camera looks over the roof').toBeGreaterThanOrEqual(0)
  expect(camera(2.5).max.y, 'and hangs on a wall without a post').toBeLessThan(0.05)
  const box = (h: number) => { const g = deviceModel('weather', h); g.computeBoundingBox(); return g.boundingBox! }
  expect(box(0).min.y).toBeGreaterThanOrEqual(-0.01)
  expect(box(0).max.y).toBeGreaterThan(0.5)
  expect(box(3).min.y, 'in the garden the pole reaches the ground').toBeCloseTo(-3)
})

test('only walls under a roof or another floor go without a top', () => {
  const garden: Wall = { id: 'g', a: { x: -4, y: -4 }, b: { x: -4, y: -1 }, thickness: 0.2 }
  const plan = { ...home, levels: [{ ...ground, walls: [...ground.walls, garden] }, upper] }, of = (h: typeof home, i: number) => bareWalls(h, i, roofs(h))
  expect(of(plan, 0)).toEqual(['g'])
  expect(of(plan, 1)).toEqual([])
  const open = { ...plan, roof: 'none' as const }
  expect(of(open, 1).length, 'without a roof the top floor shows its walls').toBe(upper.walls.length)
})

test('the clock of the shaders begins anew before its steps can be seen, and no wave jumps', () => {
  let t = 0
  for (let day = 0; day < 30; day++) for (let i = 0; i < 1000; i++) t = onward(t, 86.4)
  expect(Math.fround(t + 0.016) - Math.fround(t)).toBeCloseTo(0.016, 2)
  expect(Math.sin(onward(2000 * Math.PI - 0.01, 0.02) * 6)).toBeCloseTo(Math.sin(0.06), 6)
})
