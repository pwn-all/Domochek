import { describe, expect, test } from 'vitest'
import { dangerOf } from '../lib/device-ui'
import { assignRooms, contours, footprints, heading, pointInPolygon, polygonArea } from '../lib/geometry'
import { sampleHome } from '../lib/sample'
import type { Device, Level, Pt, Wall } from '../lib/types'
import { adaptAnchor, deviceAnchor, faceAnchor, placeName, snapItem, wallAnchor } from './anchor'
import { offsetPolygon } from './geo'
import { rectangles, roofs, roofShape, roofSurface, PITCH, settleOnRoofs, spotOf } from './roof'
import { flowDirection, houseLoad, lampState, powerColor, roomPower, roomTemps, tempColor } from './scales'
import { skyAt, skyVector } from './sun'
import { wallPieces, watchedOpenings, wallsGeometry, withGate } from './walls'

const home = sampleHome()
const ground = home.levels[0]!, upper = home.levels[1]!
const device = (id: string, kind: Device['kind'], state: Device['state'], online = true): Device =>
  ({ id, name: id, kind, adapter: 'demo', online, lastSeen: null, capabilities: [], state })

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

  test('a gate drive put on a plain fence brings the gate with it, one put beside a gate does not', () => {
    const drive = ground.placements.find((p) => p.id === 'p-gate2')!, bare = { ...ground, openings: ground.openings.filter((o) => o.id !== 'o12') }
    expect(withGate(ground, drive)).toBe(ground)
    const made = withGate(bare, drive).openings.at(-1)!
    expect(made).toMatchObject({ kind: 'garage', width: 3 })
    expect(watchedOpenings(withGate(bare, drive)).get(made.id)).toEqual(['p-gate2'])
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
  test('rooms collect their sensors and loads', () => {
    const bind = (id: string) => ground.placements.find((p) => p.id === id)!
    const level = { ...ground, placements: [{ ...bind('p-climate'), deviceId: 'c' }, { ...bind('p-thermo'), deviceId: 't' }, { ...bind('p-plug-kitchen'), deviceId: 'p' }, { ...bind('p-meter'), deviceId: 'm' }, { ...bind('p-lamp'), deviceId: 'l' }] }
    const devices = { c: device('c', 'climate_sensor', { temperature: 20 }), t: device('t', 'thermostat', { temperature: 23 }), p: device('p', 'plug', { power: 90 }), m: device('m', 'meter', { power: 900 }), l: device('l', 'light', { power: 7 }) }
    const list = contours(level)
    expect([...roomTemps(level, list, devices)]).toEqual([['r-kitchen', 20], ['r-hall', 23]])
    expect(Object.fromEntries(roomPower(level, list, devices))).toEqual({ 'r-kitchen': 90, 'r-living': 7 })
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
    expect(adaptAnchor(ground, { type: 'point', x: 3, y: -2.5, height: 0 }, 'camera', false)).toEqual({ type: 'point', x: 3, y: -2.5, height: 2.5 })
    // Next to a fence it goes on the fence, no higher than that is.
    expect(adaptAnchor(ground, { type: 'point', x: 3, y: -4, height: 0 }, 'camera', false)).toMatchObject({ type: 'wall', wallId: 'f-n', height: 1.6 })
    expect(adaptAnchor(ground, { type: 'point', x: 3, y: -0.6, height: 0 }, 'camera', false)).toMatchObject({ wallId: 'g-n', side: 1 })
    expect(adaptAnchor(ground, { type: 'point', x: 2.6, y: 4.6, height: 0.45 }, 'light', true)).toMatchObject({ height: 0.45 })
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
  test('furniture snaps to the grid and backs against a near wall', () => {
    expect(snapItem(ground, { w: 1, d: 0.6, h: 2, rot: 30 }, { x: 3.03, y: 4.01 })).toEqual({ x: 3.05, y: 4, rot: 30 })
    const at = snapItem(ground, { w: 1, d: 0.6, h: 2, rot: 30 }, { x: 3, y: 0.6 })
    expect(at.y).toBeCloseTo(0.45)
    // Back to the north wall: the front faces plan-down.
    expect(heading(at.rot).y).toBeCloseTo(1)
    // In the corner its side does not stick into the other wall.
    expect(snapItem(ground, { w: 1, d: 0.6, h: 2, rot: 30 }, { x: 0.6, y: 0.4 }).x).toBeGreaterThan(0.5)
    expect(snapItem(ground, { w: 1, d: 0.6, h: 0.02, rot: 0 }, { x: 3, y: 0.6 }).y).toBeCloseTo(0.6)
  })
})

test('what a sensor warns about, the gravest first', () => {
  expect(dangerOf(device('a', 'climate_sensor', { co2: 1199 }))).toBeNull()
  expect(dangerOf(device('a', 'climate_sensor', { co2: 1200 }))).toBe('co2')
  expect(dangerOf(device('a', 'smoke', { smoke: true, gas_leak: true, co2: 3000 }))).toBe('smoke')
  // What an unreachable sensor said last is no news.
  expect(dangerOf(device('a', 'leak', { leak: true }, false))).toBeNull()
})
