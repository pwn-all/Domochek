import { addAfterEffect } from '@react-three/fiber'
import { afterEach, beforeEach, describe, expect, test } from 'vitest'
import * as THREE from 'three'
import { contourAt, contoursOf, pointInPolygon } from '../src/lib/geometry'
import { sampleHome } from '../src/lib/sample'
import type { Device, Home, Id, Item, Level, Placement } from '../src/lib/types'
import { CONDITIONS, type Weather } from '../src/lib/weather'
import type { HouseSceneProps, Stacked } from '../src/scene/api'
import { lookAt } from '../src/scene/look'
import { itemRect } from '../src/scene/pose'
import { roofs, roofSurface } from '../src/scene/roof'
import { carry, drag, drawn, fingers, furnished, house, mark, markAt, middle, motion, onPage, point, rest, scene, show, tap, tapMark } from './draw'

type Selected = HouseSceneProps['selected']
const picked: Selected[] = [], placed: [Id, Placement['anchor'], Stacked?][] = [], moved: [Id, Id, unknown][] = []
const told: Partial<HouseSceneProps> = {
  onSelect: (s) => picked.push(s), onPlace: (l, a, _, on) => placed.push(on ? [l, a, on] : [l, a]),
  onMoveItem: (l, id, to) => moved.push([l, id, to]), onMovePlacement: (l, id, a) => moved.push([l, id, a]),
}
const at = (x: number, y: number, z: number) => onPage(new THREE.Vector3(x, y, z))
/** On the roof of the house over this place of the plan, or on the one of a gazebo. */
const onRoof = (home: Home, x: number, y: number) => { const p = { x, y }; for (const r of roofs(home)) { const s = roofSurface(r, p); if (s) return at(x, s.y, y) } throw new Error('no roof there') }
const YARD = [13, 0, 10] as const
const change = (home: Home, i: number, over: (l: Level) => Partial<Level>): Home => ({ ...home, levels: home.levels.map((l, k) => (k === i ? { ...l, ...over(l) } : l)) })

beforeEach(() => motion('reduce'))
afterEach(() => { picked.length = placed.length = moved.length = 0 })

describe('a tap', () => {
  test('on the closed house picks what stands outside, a marker and nothing on the roof', async () => {
    const { home, devices } = furnished()
    await house({ home, devices, ...told })
    await rest()
    await tap(onPage(middle(drawn('i24')[0]!)))
    await tapMark('p:p-cam')
    await tap(onRoof(home, 9.4, 7.6))
    // The bush is a fingertip wide from here: close beside it counts.
    const bush = onPage(middle(drawn('i31')[0]!)), box = new THREE.Box3().setFromObject(drawn('i31')[0]!), edge = at(box.max.x, middle(drawn('i31')[0]!).y, box.min.z)
    await tap({ x: edge.x + 5, y: bush.y })
    expect(picked).toEqual([{ type: 'item', id: 'i24' }, { type: 'placement', id: 'p-cam' }, null, { type: 'item', id: 'i31' }])
  })

  test('on a house without a roof picks the room that is seen from above', async () => {
    const { home, devices } = furnished(), bare: Home = { ...home, roof: 'none' }, upper = bare.levels[1]!
    await house({ home: bare, devices, ...told })
    await rest()
    // The wall in front of the bedroom looks into the children's room.
    await tap(at(2.2, upper.elevation, 2))
    expect(picked).toEqual([{ type: 'room', id: 'r-kids' }])
  })

  test('on an opened floor picks devices, furniture, names and rooms', async () => {
    const { home, devices } = furnished()
    await house({ home, devices, levelId: 'l0', ...told })
    await rest()
    await tapMark('p:p-lamp')
    await tapMark('r:r-kitchen')
    await tap(onPage(middle(drawn('i20')[0]!)))
    // The TV on the plan is the TV that was connected.
    await tap(onPage(middle(drawn('i3')[0]!)))
    await tap(at(4.9, 0, 5.6))
    expect(picked).toEqual([{ type: 'placement', id: 'p-lamp' }, { type: 'room', id: 'r-kitchen' }, { type: 'item', id: 'i20' }, { type: 'placement', id: 'p-tv' }, { type: 'room', id: 'r-living' }])
  })

  test('upstairs does not go through the floor to what stands below', async () => {
    const { home, devices } = furnished()
    await house({ home, devices, levelId: 'l1', ...told })
    await rest()
    const [ground, upper] = home.levels as [Level, Level], stairs = ground.items.filter((i) => i.kind === 'stairs')
    let taps = 0
    for (let x = 0.7; x < 9.6; x += 1.1)
      for (let y = 0.7; y < 7.6; y += 1.1) {
        const p = { x, y }
        if (stairs.some((s) => pointInPolygon(p, itemRect(s))) || !contourAt(contoursOf(upper), p)) continue
        await tap(at(x, upper.elevation, y))
        taps++
      }
    expect(picked).toHaveLength(taps)
    const below = new Set([...ground.items, ...ground.placements, ...ground.rooms].map((x) => x.id))
    expect(picked.filter((s) => s && below.has(s.id))).toEqual([])
    expect(new Set(picked.filter((s) => s?.type === 'room').map((s) => s!.id)).size, 'the rooms themselves are found').toBeGreaterThan(3)
  })

  test('on blinds picks the blinds', async () => {
    const { home, devices } = furnished({ 'p-blinds': { position: 0 } })
    await house({ home, devices, levelId: 'l0', focus: 'r-living', ...told })
    await rest()
    const blinds = drawn('p-blinds').at(-1)!, box = new THREE.Box3().setFromObject(blinds), c = box.getCenter(new THREE.Vector3())
    await tap(onPage(c.setY(box.min.y + 0.3)))
    expect(picked).toEqual([{ type: 'placement', id: 'p-blinds' }])
  })
})

test('blinds that tell only whether they are open hang as low as those that know their place', async () => {
  const { home, devices } = furnished({ 'p-blinds': { position: 0 } })
  await house({ home, devices, levelId: 'l0', focus: 'r-living', ...told })
  const height = async (state: Device['state'], online = true) => {
    await show({ devices: { ...devices, 'd-p-blinds': { ...devices['d-p-blinds']!, state, online } } })
    await rest()
    return +new THREE.Box3().setFromObject(drawn('p-blinds').at(-1)!).getSize(new THREE.Vector3()).y.toFixed(2)
  }
  const down = await height({ position: 0 }), up = await height({ position: 100 })
  expect(down - up).toBeGreaterThan(1)
  expect([await height({ status: 'closed' }), await height({ status: 'closed' }, false), await height({ status: 'open' }), await height({}), await height({ on: false })]).toEqual([down, down, up, up, down])
})

describe('a place for a device', () => {
  const ghost = () => mark('ghost')?.textContent
  test('is found on a wall, the roof, the fence and the grounds of the closed house', async () => {
    await house({ home: sampleHome(), placing: 'camera', ...told })
    await rest()
    const wall = at(5.6, 1.9, 8.15), roof = onRoof(sampleHome(), 9.4, 7.6), fence = at(2, 0.9, 14.05), grounds = at(...YARD)
    for (const [p, words] of [[wall, /Outside wall · /], [roof, /Roof/], [fence, /Fence · /], [grounds, /Outside, on the ground/]] as const) {
      await point(p)
      await expect.poll(ghost).toMatch(words)
      await tap(p)
    }
    expect(placed.map(([l, a]) => [l, a.type, a.type === 'wall' ? a.wallId : a.on])).toEqual([['l0', 'wall', 'g-s'], [expect.any(String), 'point', 'roof'], ['l0', 'wall', 'f-s'], ['l0', 'point', undefined]])
    // Panels show themselves as they will lie.
    await show({ placing: 'solar' })
    await point(roof)
    await expect.poll(ghost).toMatch(/Roof/)
    await point(grounds)
    await expect.poll(ghost).not.toMatch(/Roof/)
    await tap(grounds)
    expect(placed.at(-1)![1]).toMatchObject({ type: 'point' })
    await show({ placing: null })
    expect(mark('ghost')).toBeNull()
  })

  test('is found on the walls, the floor and the furniture of an opened one', async () => {
    await house({ home: sampleHome(), levelId: 'l0', placing: 'other', ...told })
    await rest()
    await tap(at(3.6, 0, 6.2))
    await tap(onPage(new THREE.Vector3(7.7, middle(drawn('i7')[0]!).y * 2, 2.9)))
    // The cut top of the wall between the rooms.
    const top = Math.max(...[...document.querySelectorAll('canvas')].map(() => 1.6))
    await tap(at(6, top, 4.1))
    expect(placed.map(([l, a]) => [l, a.type])).toEqual([['l0', 'point'], ['l0', 'point'], ['l0', 'wall']])
    expect(placed[1]![1].height).toBeGreaterThan(0.5)
    expect(placed[2]![1]).toMatchObject({ wallId: 'g-1' })
  })
})

test('a dryer is put on the washing machine, and a lamp behind it', async () => {
  const washer: Placement = { id: 'wash', deviceId: null, kind: 'washer', rot: 0, anchor: { type: 'point', x: 3.6, y: 6.2, height: 0.85 } }
  const plan = change(sampleHome(), 0, () => ({ placements: [washer] }))
  await house({ home: plan, levelId: 'l0', placing: 'dryer', ...told })
  await rest()
  const top = at(3.6, 0.85, 6.2)
  await point(top)
  await expect.poll(() => mark('ghost')?.textContent).toMatch(/1\.7/)
  // What is shown before the tap stands there as well, not inside the washing machine.
  const lows: number[] = []
  scene().scene.traverse((o) => { const m = o as THREE.Mesh; if (m.isMesh && (m.material as THREE.MeshBasicMaterial).opacity === 0.85) lows.push(new THREE.Box3().setFromObject(m).min.y) })
  expect(lows).toEqual([expect.closeTo(0.85 + drawn('wash')[0]!.getWorldPosition(new THREE.Vector3()).y, 1)])
  await tap(top)
  await show({ placing: 'light' })
  await tap(top)
  const [dryer, lamp] = placed.map(([, a]) => a as { x: number; y: number; height: number })
  expect(dryer).toMatchObject({ x: 3.6, y: 6.2 })
  expect(dryer!.height).toBeGreaterThan(1.5)
  expect(lamp).not.toMatchObject({ x: 3.6, y: 6.2 })
  // Nobody has said yet what it will be: it stands behind the machine, and on it should it be the dryer.
  await show({ placing: 'other' })
  await tap(top)
  expect(placed[2]).toMatchObject(['l0', expect.anything(), { kind: 'dryer', at: dryer }])
  expect(placed[2]![1]).not.toMatchObject({ x: 3.6, y: 6.2 })
})

test('a lock turns with its door', async () => {
  const base = sampleHome(), l0 = base.levels[0]!, door = l0.openings.find((o) => o.kind === 'door')!
  const lock: Placement = { id: 'lock', deviceId: 'lock', kind: 'lock', rot: 0, anchor: { type: 'wall', wallId: door.wallId, offset: door.offset + (door.hinge ?? 1) * (door.width / 2 - 0.12), height: 1.05, side: 1 } }
  const home = change(base, 0, () => ({ placements: [lock] }))
  const is = (open: boolean) => ({ lock: { id: 'lock', name: 'lock', kind: 'lock', adapter: 'demo', online: true, lastSeen: null, capabilities: [], state: { lock: !open, contact: open } } }) as unknown as Record<Id, Device>
  await house({ home, devices: is(false), levelId: 'l0', ...told })
  await rest()
  const shut = middle(drawn('lock')[0]!)
  await show({ devices: is(true) })
  await rest()
  const wide = middle(drawn('lock')[0]!)
  expect(wide.distanceTo(shut)).toBeGreaterThan(0.3)
  // A second one put on the door while it stands open belongs to the door, not to the floor beneath.
  const wall = l0.walls.find((w) => w.id === door.wallId)!, hinge = (door.offset - (door.hinge ?? 1) * door.width / 2) / Math.hypot(wall.b.x - wall.a.x, wall.b.y - wall.a.y)
  const at0 = { x: wall.a.x + (wall.b.x - wall.a.x) * hinge, y: wall.a.y + (wall.b.y - wall.a.y) * hinge }, half = { x: (wide.x + at0.x) / 2, z: (wide.z + at0.y) / 2 }
  await show({ placing: 'lock' })
  await tap(at(half.x, wide.y, half.z))
  expect(placed.at(-1)![1]).toMatchObject({ type: 'wall', wallId: door.wallId })
  expect(Math.abs((placed.at(-1)![1] as { offset: number }).offset - door.offset)).toBeLessThan(door.width / 2)
})

describe('moving things', () => {
  test('furniture is dragged over the floor, and two fingers put it back', async () => {
    const { home, devices } = furnished()
    await house({ home, devices, levelId: 'l0', editing: true, ...told })
    await rest()
    const car = middle(drawn('i20')[0]!)
    await drag(onPage(car), at(car.x, car.y, car.z - 0.6))
    expect(moved).toMatchObject([['l0', 'i20', {}]])
    expect((moved[0]![2] as Item).y).toBeLessThan(car.z - 0.3)
    // A second finger is for turning the house: what the first one had begun goes back.
    const was = middle(drawn('i20')[0]!), p = onPage(was)
    await fingers([p, { x: p.x + 60, y: p.y }], [{ x: p.x + 200, y: p.y }, { x: p.x + 260, y: p.y }])
    expect(moved).toHaveLength(1)
    expect(middle(drawn('i20')[0]!).distanceTo(was)).toBeLessThan(0.01)
    await rest()
    // A tap is still a tap.
    await tap(onPage(middle(drawn('i20')[0]!)))
    expect(picked.at(-1)).toEqual({ type: 'item', id: 'i20' })
  })

  test('in a cellar nothing goes into the earth beside it', async () => {
    const { home, devices } = furnished(), cellar = change(home, 0, () => ({ kind: 'basement', elevation: -2.9 })), level = cellar.levels[0]!
    await house({ home: cellar, devices, levelId: 'l0', editing: true, ...told })
    await rest()
    const inside = (p: { x: number; y: number }) => !!contourAt(contoursOf(level), p)
    const car = middle(drawn('i20')[0]!), from = onPage(car), lamp = await markAt('p:p-lamp')
    await drag(from, { x: from.x + 700, y: from.y })
    await drag(lamp, { x: lamp.x + 900, y: lamp.y })
    expect(moved.filter((m) => (m[2] as Placement['anchor']).type !== 'wall' && !inside(m[2] as Item))).toEqual([])
    await drag(onPage(car), at(car.x, car.y, car.z - 0.6))
    expect(moved.at(-1)).toMatchObject(['l0', 'i20', {}])
    expect(inside(moved.at(-1)![2] as Item)).toBe(true)
  })

  test('a device slides along the walls inside, and outside from the wall to the roof and to the ground', async () => {
    const { home, devices } = furnished()
    await house({ home, devices, levelId: 'l0', editing: true, ...told })
    await rest()
    // There and back again it stands where it stood.
    const stood = home.levels[0]!.placements.find((p) => p.id === 'p-smoke')!.anchor as { x: number; y: number }, mark = await markAt('p:p-smoke')
    await drag(mark, mark, { middle: async () => { await point({ x: mark.x + 40, y: mark.y }); await point(mark) } })
    expect(moved.at(-1)).toMatchObject(['l0', 'p-smoke', { x: expect.closeTo(stood.x, 1), y: expect.closeTo(stood.y, 1) }])
    await carry('p:p-lamp', at(3.4, 0.8, 5.8))
    expect(moved.at(-1)).toMatchObject(['l0', 'p-lamp', { type: 'point', x: expect.closeTo(3.4, 0), y: expect.closeTo(5.8, 0) }])
    // Onto a table, and from there it does not hang beside it.
    await carry('p:p-lamp', onPage(new THREE.Vector3(7.7, middle(drawn('i7')[0]!).y * 2, 2.9)))
    expect((moved.at(-1)![2] as Placement['anchor']).height).toBeLessThan(1.3)
    await carry('p:p-climate', at(6, 1.4, 1.2))
    expect(moved.at(-1)).toMatchObject(['l0', 'p-climate', { type: 'wall', wallId: 'g-1' }])
    // Taken hold of at its foot, it is the foot that follows the finger.
    const lamp = { id: 'lamp', deviceId: null, kind: 'light' as const, rot: 0, anchor: { type: 'point' as const, x: 3, y: 4.5, height: 1.5 } }
    await show({ home: change(home, 0, () => ({ items: [], placements: [lamp] })) })
    await rest()
    await drag(at(3, 0.02, 4.5), at(3.6, 0.02, 4.5))
    expect(moved.at(-1)).toMatchObject(['l0', 'lamp', { type: 'point', x: expect.closeTo(3.6, 0), y: expect.closeTo(4.5, 0), height: 1.5 }])
    // From here on only the plan says where it is, and this one has not changed.
    await expect.poll(() => middle(drawn('lamp')[0]!).x).toBeCloseTo(3, 1)
    // A dryer that stood beside the washing machine is put on it.
    const stand = (kind: 'washer' | 'dryer', x: number) => ({ id: kind, deviceId: null, kind, rot: 0, anchor: { type: 'point' as const, x, y: 4.5, height: 0.85 } })
    await show({ home: change(home, 0, () => ({ items: [], placements: [stand('washer', 3), stand('dryer', 5)] })) })
    await rest()
    await carry('p:dryer', at(3, 0.85, 4.5))
    expect(moved.at(-1)).toMatchObject(['l0', 'dryer', { type: 'point', x: 3, y: 4.5, height: expect.closeTo(1.7) }])
    await carry('p:dryer', at(6, 0.85, 4.5))
    expect(moved.at(-1)).toMatchObject(['l0', 'dryer', { type: 'point', x: expect.closeTo(6, 0), height: 0.85 }])
    // Also one that hangs on the wall, onto a machine that is drawn as furniture.
    const machine = { id: 'm', kind: 'washing_machine' as const, x: 3, y: 4.5, w: 0.6, d: 0.58, h: 0.85, rot: 0 }, wallId = home.levels[0]!.walls[0]!.id
    await show({ home: change(home, 0, () => ({ items: [machine], placements: [{ ...stand('dryer', 5), anchor: { type: 'wall' as const, wallId, offset: 2, height: 1, side: -1 as const } }] })) })
    await rest()
    await carry('p:dryer', at(3, 0.85, 4.5))
    expect(moved.at(-1)).toMatchObject(['l0', 'dryer', { type: 'point', x: 3, y: 4.5, height: expect.closeTo(1.7) }])
    // Pushed a little aside on its table, it stays on it.
    const table = { id: 'night', kind: 'nightstand' as const, x: 3, y: 4.5, w: 1.2, d: 0.4, h: 0.5, rot: 0 }
    await show({ home: change(home, 0, () => ({ items: [table], placements: [{ ...lamp, anchor: { ...lamp.anchor, height: 0.84 } }] })) })
    await rest()
    await carry('p:lamp', at(3.4, 0.84, 4.5))
    expect(moved.at(-1)).toMatchObject(['l0', 'lamp', { type: 'point', x: expect.closeTo(3.4, 1), y: expect.closeTo(4.5, 1), height: 0.84 }])
    await show({ home, levelId: null })
    await rest()
    await carry('p:p-cam', onRoof(home, 9.4, 7.6))
    expect(moved.at(-1)).toMatchObject([expect.any(String), 'p-cam', { type: 'point', on: 'roof' }])
    await carry('p:p-sprinkler', at(...YARD))
    expect(moved.at(-1)).toMatchObject(['l0', 'p-sprinkler', { type: 'point', x: expect.closeTo(YARD[0], 0), y: expect.closeTo(YARD[2], 0) }])
    // On a pole it is the top that follows the finger, not the ground behind it.
    const pole = { id: 'pole', deviceId: null, kind: 'light' as const, rot: 0, anchor: { type: 'point' as const, x: 11, y: 11, height: 1.5 } }
    await show({ home: change(home, 0, (l) => ({ placements: [...l.placements, pole] })) })
    await rest()
    await carry('p:pole', at(YARD[0], 1.5, YARD[2]))
    expect(moved.at(-1)).toMatchObject(['l0', 'pole', { type: 'point', x: expect.closeTo(YARD[0], 0), y: expect.closeTo(YARD[2], 0), height: 1.5 }])
  })

  test('a machine held by its edge does not jump under the finger', async () => {
    const home = sampleHome(), washer = { id: 'wash', deviceId: null, kind: 'washer' as const, rot: 0, anchor: { type: 'point' as const, x: 4, y: 5, height: 0 } }
    await house({ home: change(home, 0, () => ({ items: [], placements: [washer] })), ...told, levelId: 'l0', editing: true })
    await rest()
    const body = new THREE.Box3().setFromObject(drawn('wash')[0]!), edge = (by: number) => at(body.max.x - 0.08 + by, body.max.y, (body.min.z + body.max.z) / 2)
    await drag(edge(0), edge(0.6))
    const [, id, anchor] = moved.at(-1) as [Id, Id, { x: number; y: number }]
    expect([id, anchor.x, anchor.y]).toEqual(['wash', expect.closeTo(4.6, 0), expect.closeTo(5, 0)])
    expect(Math.abs(anchor.x - 4.6)).toBeLessThan(0.15)
  })

  test('furniture pulled to the horizon stays near the house', async () => {
    const { home, devices } = furnished()
    await house({ home, devices, editing: true, ...told })
    await rest()
    // As low as the camera goes.
    const r = scene().gl.domElement.getBoundingClientRect()
    await drag({ x: r.x + 30, y: r.y + 560 }, { x: r.x + 30, y: r.y + 60 })
    await rest()
    const { camera } = scene(), ahead = camera.getWorldDirection(new THREE.Vector3()).setY(0).normalize().multiplyScalar(2000).add(camera.position)
    const tree = onPage(middle(drawn('i24')[0]!))
    await drag(tree, { x: tree.x, y: at(ahead.x, 0, ahead.z).y })
    expect(moved).toMatchObject([['l0', 'i24', {}]])
    const to = moved[0]![2] as Item
    expect(Math.hypot(to.x, to.y)).toBeLessThan(40)
  })

  test('a gazebo takes along what lies on its roof', async () => {
    const { home, devices } = furnished()
    await house({ home, devices, editing: true, ...told })
    await rest()
    const from = onRoof(change(home, 0, () => ({ walls: [] })), 1.4, 12.6)
    await drag(from, { x: from.x + 60, y: from.y })
    expect(moved).toMatchObject([['l0', 'i32', { x: expect.any(Number) }]])
    expect((moved[0]![2] as Item).x).toBeGreaterThan(4)
  })

  test('a device that somebody else takes off the plan in the middle of it is let go', async () => {
    const { home, devices } = furnished()
    await house({ home, devices, levelId: 'l0', editing: true, ...told })
    await rest()
    // The wall goes that it is over.
    await carry('p:p-climate', at(6, 1.4, 1.2), { middle: () => show({ home: change(home, 0, (l) => ({ walls: l.walls.filter((w) => w.id !== 'g-1') })) }) })
    expect(moved).toEqual([])
    await show({ home })
    await rest()
    const to = at(3.4, 0.8, 5.8)
    await carry('p:p-lamp', to, { middle: async () => {
      await show({ home: change(home, 0, (l) => ({ placements: l.placements.filter((p) => p.id !== 'p-lamp') })) })
      await rest()
      await point({ x: to.x + 20, y: to.y })
    } })
    expect([moved, (scene().controls as unknown as { enabled: boolean }).enabled]).toEqual([[], true])
    // The same when its whole floor goes and the finger does not move any more.
    await show({ home })
    await rest()
    await carry('p:p-lamp', to, { middle: async () => {
      await show({ home: { ...home, levels: home.levels.slice(1) } })
      await rest()
    } })
    expect([moved, (scene().controls as unknown as { enabled: boolean }).enabled]).toEqual([[], true])
    // Or when the floor goes that it is over.
    await show({ home, levelId: null })
    await rest()
    await carry('p:p-cam', onRoof(home, 9.4, 7.6), { middle: () => show({ home: { ...home, levels: home.levels.slice(0, 1) } }) })
    expect(moved).toEqual([])
  })

  test('panels go from the roof to the ground', async () => {
    const plan = change(sampleHome(), 1, (l) => ({ placements: [...l.placements, { id: 'sun', deviceId: null, kind: 'solar', rot: 0, anchor: { type: 'point', x: 5, y: 6, height: 4, on: 'roof' } } as Placement] }))
    await house({ home: plan, editing: true, ...told })
    await rest()
    await drag(onPage(middle(drawn('sun')[0]!)), at(...YARD))
    expect(moved.at(-1)).toMatchObject(['l0', 'sun', { type: 'point' }])
    expect((moved.at(-1)![2] as { on?: string }).on).toBeUndefined()
  })

  test('panels on a roof that hangs above the lifted floors slide along it and stay on it', async () => {
    const plan = change(sampleHome(), 1, (l) => ({ items: l.items.filter((i) => i.kind !== 'solar'), placements: [{ id: 'sun', deviceId: null, kind: 'solar', rot: 0, anchor: { type: 'point', x: 5, y: 6, height: 4, on: 'roof' } }] }))
    await house({ home: plan, mode: 'energy', exploded: true, editing: true, ...told })
    await rest()
    const from = middle(drawn('sun')[0]!), to = from.clone().add(new THREE.Vector3(-2, 0, 0))
    let held = from
    await drag(onPage(from), onPage(to), { middle: () => void (held = middle(drawn('sun')[0]!)) })
    expect(held.distanceTo(to), 'it is under the finger').toBeLessThan(0.3)
    expect(moved).toMatchObject([['l1', 'sun', { type: 'point', on: 'roof', x: expect.closeTo(3, 0) }]])
    // Over the side of the roof there is nowhere to go.
    const r = scene().gl.domElement.getBoundingClientRect()
    await drag(onPage(from), { x: r.left + 20, y: r.top + 20 })
    expect(moved.slice(1).every(([l, , a]) => l === 'l1' && (a as { on?: string }).on === 'roof')).toBe(true)
  })
})

describe('moving things that stand under the open sky', () => {
  const thing = (kind: Placement['kind'], anchor: Placement['anchor']): Placement => ({ id: 'thing', deviceId: null, kind, rot: 0, anchor })
  const by = (from: THREE.Vector3, x: number) => from.clone().add(new THREE.Vector3(x, 0, 0))
  test('a camera on the roof over the first floor is under the finger', async () => {
    const plan = change(sampleHome(), 1, (l) => ({ items: [], placements: [...l.placements, thing('camera', { type: 'point', x: 5, y: 6, height: 4, on: 'roof' } as Placement['anchor'])] }))
    await house({ home: plan, editing: true, ...told })
    await rest()
    const from = middle(drawn('thing')[0]!), to = by(from, -2)
    let held = from
    await drag(onPage(from), onPage(to), { middle: () => void (held = middle(drawn('thing')[0]!)) })
    expect(held.distanceTo(to)).toBeLessThan(0.4)
    expect(moved).toMatchObject([['l1', 'thing', { on: 'roof' }]])
  })
  test('panels in the yard stay in the yard while the floors are apart', async () => {
    const plan = change(sampleHome(), 0, (l) => ({ placements: [...l.placements, thing('solar', { type: 'point', x: YARD[0], y: YARD[2], height: 0 })] }))
    await house({ home: plan, exploded: true, editing: true, ...told })
    await rest()
    // As far as the finger goes, wherever it has taken hold of them.
    const from = onPage(middle(drawn('thing')[0]!)), was = at(...YARD), to = at(YARD[0] + 1, 0, YARD[2])
    await drag(from, { x: from.x + to.x - was.x, y: from.y + to.y - was.y })
    expect(moved).toMatchObject([['l0', 'thing', { type: 'point', x: expect.closeTo(YARD[0] + 1, 0), y: expect.closeTo(YARD[2], 0) }]])
  })
})

describe('the camera', () => {
  const eye = () => scene().camera.position.clone()
  test('goes up to a thing and comes back, and stands still when it has arrived', async () => {
    const { home, devices } = furnished()
    await house({ home, devices, ...told })
    await rest()
    const far = eye()
    for (const thing of [{ type: 'placement', id: 'p-tv' }, { type: 'item', id: 'i7' }, { type: 'placement', id: 'p-cam' }, { type: 'placement', id: 'p-lamp' }] as const) {
      const look = lookAt(home, thing)!
      await show({ look, levelId: look.levelId, focus: look.room, selected: thing })
      await rest()
      const spot = new THREE.Vector3(look.spot.x, look.spot.y, look.spot.z)
      expect(eye().distanceTo(spot), thing.id).toBeLessThan(far.distanceTo(spot) * 0.7)
      const p = onPage(spot), r = scene().gl.domElement.getBoundingClientRect()
      expect(p.x > r.left && p.x < r.right && p.y > r.top && p.y < r.bottom, `${thing.id} is in the picture`).toBe(true)
    }
    await show({ look: null, levelId: null, focus: null, selected: null })
    await rest()
    expect(eye().distanceTo(far)).toBeLessThan(6)
  })

  test('goes round a place inside an L-shaped room and not round one next door', async () => {
    const corners = [[0, 0], [6, 0], [6, 2], [2, 2], [2, 6], [0, 6]] as const
    const home = change(sampleHome(), 0, () => ({ openings: [], items: [], placements: [], walls: corners.map(([x, y], i) => ({ id: 'w' + i, a: { x, y }, b: { x: corners[(i + 1) % 6]![0], y: corners[(i + 1) % 6]![1] }, thickness: 0.2 })), rooms: [{ id: 'hall', type: 'hall', name: 'Hall', anchor: { x: 1, y: 1 } }] }))
    await house({ home, levelId: 'l0', focus: 'hall', ...told })
    await rest()
    const { x, z } = (scene().controls as unknown as { target: THREE.Vector3 }).target
    expect(contourAt(contoursOf(home.levels[0]!), { x, y: z })?.id).toBe('hall')
  })

  test('comes to rest in front of a terrace wider than it may go away', async () => {
    const terrace: Item = { id: 't', kind: 'terrace', x: 0, y: 0, w: 30, d: 10, h: 0.12, rot: 0 }
    const plan: Home = { name: '', kind: 'house', northDeg: 0, roof: 'none', levels: [{ id: 'l', name: '', kind: 'floor', elevation: 0, height: 2.7, walls: [], openings: [], rooms: [], placements: [], items: [terrace] }] }
    await motion('no-preference')
    await house({ home: plan, ...told })
    await rest()
    await show({ look: lookAt(plan, { type: 'item', id: 't' }), selected: { type: 'item', id: 't' } })
    await rest()
  })

  test('follows a robot that drives away', { timeout: 240_000 }, async () => {
    await motion('no-preference')
    // The water in the garden of the demo house moves all the time, and here nothing may.
    const { home, devices } = furnished({ 'p-vacuum': { status: 'cleaning', on: true } }, change(sampleHome(), 0, (l) => ({ items: l.items.filter((i) => !['pond', 'fountain', 'pool'].includes(i.kind)) })))
    const look = lookAt(home, { type: 'placement', id: 'p-vacuum' })!
    await house({ home, devices, look, levelId: 'l0', focus: look.room, ...told })
    const robot = () => middle(drawn('p-vacuum').find((o) => o.userData.moves)!)
    await expect.poll(() => drawn('p-vacuum').some((o) => o.userData.moves)).toBe(true)
    const from = robot(), eyes = eye()
    await expect.poll(() => robot().distanceTo(from), { timeout: 60_000 }).toBeGreaterThan(0.6)
    expect(eye().distanceTo(eyes)).toBeGreaterThan(0.3)
    await show({ devices: { ...devices, 'd-p-vacuum': { ...devices['d-p-vacuum']!, state: { status: 'docked' } } } })
    await expect.poll(() => robot().distanceTo(from), { timeout: 60_000 }).toBeLessThan(0.1)
    // While nobody looks into the house it comes home by itself, and is not met on its way an hour later.
    await show({ devices })
    await expect.poll(() => robot().distanceTo(from), { timeout: 60_000 }).toBeGreaterThan(0.6)
    await show({ levelId: null, focus: undefined, look: undefined })
    await rest()
    await show({ devices: { ...devices, 'd-p-vacuum': { ...devices['d-p-vacuum']!, state: { status: 'docked' } } } })
    await new Promise((r) => setTimeout(r, 300))
    await show({ levelId: 'l0', focus: look.room, look })
    await expect.poll(() => drawn('p-vacuum').some((o) => o.userData.moves)).toBe(true)
    const there = robot()
    await rest()
    expect(robot().distanceTo(there), 'it does not drive any more').toBeLessThan(0.02)
  })

  test('walks round the house on show until somebody touches it', async () => {
    await motion('no-preference')
    await house({ home: sampleHome(), showcase: true, ...told })
    // Round and round at the same height, once it has come to where it looks from.
    await expect.poll(async () => { const a = eye(); await new Promise((r) => setTimeout(r, 400)); const b = eye(); return Math.abs(a.y - b.y) < 1e-6 && a.distanceTo(b) > 0.05 }, { timeout: 25_000 }).toBe(true)
    const r = scene().gl.domElement.getBoundingClientRect()
    await drag({ x: r.x + 60, y: r.y + 500 }, { x: r.x + 200, y: r.y + 500 })
    // The water of the pond goes on, so the picture never rests; the camera does.
    await expect.poll(async () => { const b = eye(); await new Promise((r) => setTimeout(r, 400)); return eye().distanceTo(b) }).toBeLessThan(0.01)
  })
})

test('a house on wide grounds is in sight on a narrow screen', async () => {
  const corners = [[-45, -46], [55, -46], [55, 54], [-45, 54]] as const
  const wide = change(sampleHome(), 0, (l) => ({ walls: [...l.walls.filter((w) => !w.fence), ...corners.map(([x, y], i) => ({ id: 'f' + i, a: { x, y }, b: { x: corners[(i + 1) % 4]![0], y: corners[(i + 1) % 4]![1] }, thickness: 0.08, fence: 1.6 }))] }))
  await house({ home: wide, inset: { top: 0, right: 330, bottom: 0, left: 330 }, ...told })
  await rest()
  expect(mark('p:p-cam')!.parentElement!.style.display).toBe('')
})

test('panels on grounds without a house stand on the lawn, whichever floor is chosen', async () => {
  const grounds = change({ ...sampleHome(), levels: [sampleHome().levels[0]!] }, 0, (l) => ({ walls: l.walls.filter((w) => w.fence), openings: [], rooms: [], items: [], placements: [{ id: 'sun', deviceId: null, kind: 'solar', rot: 0, anchor: { type: 'point', x: 4, y: 4, height: 1.5 } }] }))
  await house({ home: grounds, ...told })
  for (const levelId of [null, 'l0']) {
    await show({ levelId })
    await rest()
    const size = new THREE.Box3().setFromObject(drawn('sun')[0]!).getSize(new THREE.Vector3())
    expect([size.x > 3, size.y > 1], 'panels on their stand').toEqual([true, true])
    expect(mark('p:sun')!.parentElement!.style.display).toBe('')
  }
})

test('the photo of a camera behind the roof stays in sight after the movement', async () => {
  const { home, devices } = furnished()
  const inside = change(home, 0, (l) => ({ placements: [...l.placements, { id: 'eye', deviceId: 'd-p-cam', kind: 'camera', rot: 0, anchor: { type: 'point', x: 5, y: 6, height: 2 } }] }))
  await house({ home: inside, devices, ...told })
  await rest()
  expect(mark('p:eye')!.parentElement!.style.display).toBe('none')
  await show({ caught: { 'd-p-cam': 'data:image/gif;base64,R0lGODlhAQABAAAAACw=' } })
  await rest()
  expect(mark('p:eye')!.parentElement!.style.display).toBe('')
})

test('a camera meant to hang higher than the ceiling is in sight in its room', async () => {
  const { home, devices } = furnished()
  const low = (height: number) => change(home, 0, (l) => ({ height: 2.4, placements: l.placements.map((p) => (p.anchor.type === 'wall' ? { ...p, anchor: { ...p.anchor, height } } : p)) }))
  const seen = () => [...document.querySelectorAll<HTMLElement>('.mh-anchor')].filter((e) => e.style.display !== 'none').map((e) => e.dataset.key).sort()
  await house({ home: low(1.5), devices, levelId: 'l0', focus: 'r-kitchen', ...told })
  await rest()
  const before = seen()
  await show({ home: low(2.5) })
  await rest()
  expect(seen()).toEqual(before)
})

test('a camera on a gable stays up there', async () => {
  const { home, devices } = furnished(), wall = home.levels[1]!.walls[0]!.id
  const up = (height: number) => change({ ...home, roof: 'gable' }, 1, (l) => ({ placements: [...l.placements, { id: 'eye', deviceId: 'd-p-cam', kind: 'camera', rot: 0, anchor: { type: 'wall', wallId: wall, offset: 1, side: 1, height } }] }))
  await house({ home: up(2.4), devices, ...told })
  await rest()
  const at = () => middle(drawn('eye').at(-1)!).y, low = at()
  await show({ home: up(4.2) })
  await rest()
  expect(at() - low).toBeCloseTo(1.8, 1)
})

test('after a floor was open the same markers are in sight as before', async () => {
  const { home, devices } = furnished()
  await house({ home, devices, ...told })
  await rest()
  const seen = () => [...document.querySelectorAll<HTMLElement>('.mh-anchor')].filter((e) => e.style.display !== 'none').map((e) => e.dataset.key).sort()
  const before = seen()
  expect(before).toContain('p:p-cam')
  expect(before).not.toContain('p:p-window')
  await show({ levelId: 'l0' })
  await rest()
  await show({ levelId: null })
  await rest()
  expect(seen()).toEqual(before)
})

describe('what is going on', () => {
  const words = (id: Id) => mark(id)?.textContent
  test('dangers are written over the place, on the closed house and inside', async () => {
    const { home, devices } = furnished({ 'p-smoke': { smoke: true }, 'p-gas-leak': { gas_leak: true }, 'p-climate': { co2: 2400, temperature: 21 } })
    await house({ home, devices, ...told })
    await rest()
    expect(words('p:p-smoke')).toBe('Smoke!')
    expect(mark('p:p-smoke')!.className).toContain('is-danger')
    await show({ levelId: 'l0' })
    await rest()
    expect(words('p:p-gas-leak')).toBe('Gas!')
    expect(words('p:p-climate')).toBe('2,400 ppm')
  })

  test('power is counted once and flows to and from the house', async () => {
    const { home, devices } = furnished({ 'p-solar': { power: 3000 }, 'p-battery': { power: 500, soc: 60 }, 'p-ev': { power: 1000 }, 'p-plug-tv': { power: 100, power_2: 50 }, 'p-blinds': { online: false, power: 5 } })
    // The meter is known to the hub but was never put on the plan.
    const meter = { ...devices['d-p-meter']!, id: 'meter', state: { power: 700 } }, unplaced = change(home, 0, (l) => ({ placements: l.placements.filter((p) => p.id !== 'p-meter') }))
    delete devices['d-p-meter']
    await house({ home: unplaced, devices: { ...devices, meter }, mode: 'energy', exploded: true, ...told })
    await rest()
    // 700 from the grid and 3000 from the sun, 500 into the battery; 1000 of it for the car, which has its own line.
    expect(words('hub')).toBe('2.2 kW')
    expect(words('p:p-plug-tv')).toBe('150 W')
    expect(words('r:r-living')).toBe('150 W')
    expect(mark('p:p-blinds')!.className).toContain('is-offline')
  })

  test('a lock says locked only when it is, and a jammed one looks like neither', async () => {
    const light = async (state: Device['state']) => {
      const { home, devices } = furnished({ 'p-lock': state })
      await house({ home, devices, ...told })
      await rest()
      return ((drawn('p-lock')[0]!.parent!.children.at(-1) as THREE.Mesh).material as THREE.MeshBasicMaterial).color.getHexString()
    }
    const [locked, open, jammed, unknown] = [await light({ lock: true }), await light({ lock: false }), await light({ lock: null as never, jammed: true }), await light({})]
    expect(new Set([locked, open, jammed, unknown]).size).toBe(4)
  })

  test('a tap that does not say whether it is open looks neither open nor shut', async () => {
    const plan = change({ ...sampleHome(), roof: 'none' }, 1, (l) => ({ placements: [{ id: 'tap', deviceId: null, kind: 'valve', rot: 0, anchor: { type: 'wall', wallId: l.walls[0]!.id, offset: 2, height: 0.7, side: -1 } }] }))
    const light = async (state: Device['state']) => {
      const { home, devices } = furnished({ tap: state }, change(plan, 0, () => ({ items: [], placements: [] })))
      await house({ home, devices, levelId: 'l1', ...told })
      await rest()
      return ((drawn('tap')[0]!.parent!.children.at(-1) as THREE.Mesh).material as THREE.MeshBasicMaterial).color.getHexString()
    }
    expect(new Set([await light({ on: true }), await light({ on: false }), await light({})]).size).toBe(3)
  })

  test('a house without a roof shows its lamps and its robot at work, one with a roof only its windows', async () => {
    await motion('no-preference')
    const { home, devices } = furnished({ 'p-lamp': { on: true }, 'p-vacuum': { status: 'cleaning', on: true } })
    const lit = () => { let n = 0; scene().scene.traverse((o) => void (o instanceof THREE.PointLight && o.intensity > 0 && n++)); return n }
    const robot = () => middle(drawn('p-vacuum').find((o) => o.userData.moves)!), goes = async () => { const a = robot(); await new Promise((r) => setTimeout(r, 700)); return robot().distanceTo(a) > 0.02 }
    const plan = { ...home, levels: [{ ...home.levels[0]!, placements: home.levels[0]!.placements.filter((p) => p.kind !== 'light' || p.id === 'p-lamp') }] }
    await house({ home: { ...plan, roof: 'none' }, devices, ...told })
    await expect.poll(lit, { timeout: 20_000 }).toBe(1)
    await expect.poll(goes, { timeout: 20_000 }).toBe(true)
    await show({ home: { ...plan, roof: 'flat' } })
    await expect.poll(lit, { timeout: 20_000 }).toBe(0)
    await expect.poll(goes, { timeout: 20_000 }).toBe(false)
  })

  test('lamps in the rooms of a closed house leave the real light to the one outside', async () => {
    const lamp = (id: Id, x: number, y: number): Placement => ({ id, deviceId: null, kind: 'light', rot: 0, anchor: { type: 'point', x, y, height: 1.5 } }), rooms = [1, 2, 3, 4, 5].map((x) => lamp('in' + x, x, 2))
    const { home, devices } = furnished(Object.fromEntries([...rooms, lamp('out', 0, 0)].map((p) => [p.id, { on: true }])), change(sampleHome(), 0, () => ({ placements: [...rooms, lamp('out', -2, 4)] })))
    const lit = () => { const out: number[] = []; scene().scene.traverse((o) => void (o instanceof THREE.PointLight && o.intensity > 0 && out.push(+o.position.x.toFixed(1)))); return out }
    await house({ home, devices, ...told })
    await rest()
    expect(lit()).toEqual([-2])
    await show({ levelId: 'l0' })
    await rest()
    expect(lit()).toHaveLength(4)
  })

  test('water that runs on another floor does not keep the pictures coming', async () => {
    await motion('no-preference')
    const plan = change({ ...sampleHome(), roof: 'none' }, 1, (l) => ({ placements: [{ id: 'tap', deviceId: null, kind: 'valve', rot: 0, anchor: { type: 'wall', wallId: l.walls[0]!.id, offset: 2, height: 0.7, side: -1 } }] }))
    const { home, devices } = furnished({ tap: { on: true, flow: 5 } }, change(plan, 0, () => ({ items: [], placements: [] })))
    const pictures = async () => { let n = 0; const off = addAfterEffect(() => void n++); await new Promise((r) => setTimeout(r, 1500)); off(); return n }
    await house({ home, devices, levelId: 'l1', ...told })
    await expect.poll(pictures, { timeout: 20_000 }).toBeGreaterThan(3)
    await show({ levelId: 'l0' })
    await expect.poll(pictures, { timeout: 20_000 }).toBeLessThan(2)
  })

  test('an air conditioner swings its flaps only when it says that it does', async () => {
    await motion('no-preference')
    const plan = change({ ...sampleHome(), roof: 'none' }, 0, (l) => ({ items: [], placements: [{ id: 'cool', deviceId: null, kind: 'ac', rot: 0, anchor: { type: 'wall', wallId: l.walls[0]!.id, offset: 2, height: 2.2, side: -1 } }] }))
    const lean = () => { const of: number[] = []; scene().scene.traverseVisible((o) => { const u = ((o as THREE.Mesh).material as THREE.ShaderMaterial | undefined)?.uniforms?.uLean; if (u) of.push(...(u.value as THREE.Vector2).toArray()) }); return of }
    const { home, devices } = furnished({ cool: { mode: 'cool', swing_mode: 'both' } }, change(plan, 1, () => ({ items: [], placements: [] })))
    await house({ home, devices, levelId: 'l0', ...told })
    await expect.poll(() => lean().map((x) => x !== 0), { timeout: 20_000 }).toEqual([true, true])
    for (const [swing_mode, ways] of [['vertical', [false, true]], ['horizontal', [true, false]], ['on', [false, true]]] as const) {
      await show({ devices: { 'd-cool': { ...devices['d-cool']!, state: { mode: 'cool', swing_mode } } } })
      await expect.poll(() => lean().map((x) => x !== 0), { timeout: 20_000 }).toEqual(ways)
    }
    for (const swing_mode of [null, 'fixedTop', 'mid_up']) {
      await show({ devices: { 'd-cool': { ...devices['d-cool']!, state: { mode: 'cool', swing_mode } } } })
      await expect.poll(lean, { timeout: 20_000 }).toEqual([0, 0])
    }
    // Some have a flap for each way.
    await show({ devices: { 'd-cool': { ...devices['d-cool']!, state: { mode: 'cool', swing_mode: 'off', swing_mode_2: 'on' } } } })
    await expect.poll(() => lean().some((x) => x !== 0), { timeout: 20_000 }).toBe(true)
  })

  test('a robot cleans the room under the panels on the roof', async () => {
    await motion('no-preference')
    const corners = [[0, 0], [3.5, 0], [3.5, 2.2], [0, 2.2]] as const
    const plan: Home = { name: '', kind: 'house', northDeg: 0, roof: 'flat', levels: [{
      id: 'l', name: '', kind: 'floor', elevation: 0, height: 2.7, openings: [], rooms: [], walls: corners.map(([x, y], i) => ({ id: 'w' + i, a: { x, y }, b: { x: corners[(i + 1) % 4]![0], y: corners[(i + 1) % 4]![1] }, thickness: 0.15 })),
      items: [{ id: 'sun', kind: 'solar', x: 1.75, y: 1.1, w: 3.4, d: 1.75, h: 0.1, rot: 0, mount: 'roof' }],
      placements: [{ id: 'bot', deviceId: null, kind: 'vacuum', rot: 0, anchor: { type: 'point', x: 1.7, y: 0.4, height: 0.12 } }],
    }] }
    const { home, devices } = furnished({ bot: { status: 'cleaning', on: true } }, plan), robot = () => middle(drawn('bot').find((o) => o.userData.moves)!)
    await house({ home, devices, levelId: 'l', ...told })
    await expect.poll(() => drawn('bot').some((o) => o.userData.moves)).toBe(true)
    const from = robot()
    await expect.poll(() => robot().distanceTo(from), { timeout: 20_000 }).toBeGreaterThan(0.3)
    // While something hides it, no picture is drawn for it.
    const pictures = async () => { let n = 0; const off = addAfterEffect(() => void n++); await new Promise((r) => setTimeout(r, 1500)); off(); return n }
    scene().scene.visible = false
    await expect.poll(pictures, { timeout: 20_000 }).toBeLessThan(2)
  })

  test('a door that gets a sensor is not rolled up like the garage door after it', async () => {
    const { home, devices } = furnished({ 'p-gate': { position: 100 } }), door = home.levels[0]!.openings.find((o) => o.id === 'o11')!
    const plan = change(home, 0, (l) => ({ openings: [door, ...l.openings.filter((o) => o.id !== 'o11')], placements: l.placements.filter((p) => p.kind === 'gate') }))
    const rolled = () => { let n = 0; scene().scene.traverse((o) => void (o.scale.y < 0.1 && n++)); return n }
    await house({ home: plan, devices, ...told })
    await rest()
    const before = rolled()
    await show({ home: change(plan, 0, (l) => ({ placements: [...l.placements, { id: 'new', deviceId: null, kind: 'contact', rot: 0, anchor: { type: 'wall', wallId: door.wallId, offset: door.offset, height: 2, side: 1 } }] })) })
    await rest()
    expect([before > 0, rolled()]).toEqual([true, before])
    // Half open in an opened house it ends where the walls are cut.
    const half = furnished({ 'p-gate': { position: 50 } })
    await show({ ...half, levelId: 'l0' })
    await rest()
    const cut = 1.7, tops = () => { const all: number[] = []; scene().scene.traverse((o) => void (o.scale.x === 1 && o.scale.y > 0.2 && o.scale.y < 0.9 && o.position.y > 0.5 && o.visible && all.push(o.position.y + o.scale.y * cut))); return all }
    expect(tops()).toEqual([expect.closeTo(cut, 1)])
    // Seen from the drive its wall makes way for the eye, and nothing of the door stays behind in the air.
    const look = lookAt(half.home, { type: 'item', id: 'i20' })!
    await show({ ...half, look, levelId: 'l0', focus: look.room })
    await rest()
    expect(tops()).toEqual([])
  })

  test('rooms say how warm they are', async () => {
    const { home, devices } = furnished({ 'p-climate': { temperature: 20.4 } })
    await house({ home, devices, mode: 'climate', levelId: 'l0', ...told })
    await rest()
    expect([...document.querySelectorAll('.mh-label')].map((e) => e.textContent)).toContain('Kitchen20.4°C')
  })
})

describe('the sky', () => {
  const of = (condition: Weather['condition'], over: Partial<Weather> = {}): Weather => ({ condition, strength: 1, temp: 10, humidity: 50, wind: 6, from: 240, night: false, area: false, ...over })
  /** What falls from the sky now: each kind of drop has an amount. */
  const falls = () => { let n = 0; scene().scene.traverseVisible((o) => void (n += Number(((o as THREE.Mesh).material as THREE.ShaderMaterial | undefined)?.uniforms?.uAmount?.value > 0.3))); return n }
  test('every kind of weather is drawn over the closed house and stays out of the opened one', async () => {
    await motion('no-preference')
    await house({ home: sampleHome(), weather: null, ...told })
    for (const c of CONDITIONS) {
      await show({ weather: of(c), sun: { azimuth: 160, altitude: 40 } })
      await expect.poll(() => falls() > 0, { message: c, timeout: 20_000 }).toBe(['rain', 'thunder', 'hail', 'snow'].includes(c))
    }
    await show({ weather: of('rain') })
    await expect.poll(falls, { timeout: 20_000 }).toBeGreaterThan(0)
    // An opened floor would be rained in.
    await show({ levelId: 'l0' })
    await expect.poll(falls, { timeout: 20_000 }).toBe(0)
    await show({ levelId: null, weather: of('sunny', { night: true, wind: 0 }), sun: { azimuth: 0, altitude: -30 }, dark: true })
    await motion('reduce')
    await rest()
  })
})

test('what stands on the roof is drawn there, can be tapped and moved', async () => {
  const on = (id: Id, kind: Placement['kind'], x: number): Placement => ({ id, deviceId: null, kind, rot: 0, anchor: { type: 'point', x, y: 7.4, height: 4, on: 'roof' } }) as Placement
  const plan = change(change(sampleHome(), 1, (l) => ({ placements: [on('mast', 'weather', 9.3), on('eye', 'camera', 0.8)] , items: l.items.filter((i) => i.kind !== 'solar') })), 0, (l) => ({ items: [...l.items, { id: 'deck', kind: 'canopy', x: 12.5, y: 11, w: 3, d: 2.4, h: 2.3, rot: 0 }] }))
  await house({ home: plan, ...told })
  await rest()
  const mast = new THREE.Box3().setFromObject(drawn('mast')[0]!)
  expect(mast.min.y, 'it does not come through the ceiling').toBeGreaterThan(5.5)
  await tapMark('p:mast')
  await tap(onRoof(change(plan, 0, () => ({ walls: [] })), 12.5, 11))
  expect(picked).toEqual([{ type: 'placement', id: 'mast' }, { type: 'item', id: 'deck' }])
  await show({ editing: true })
  await carry('p:mast', onRoof(plan, 6, 7.4))
  expect(moved).toMatchObject([['l1', 'mast', { on: 'roof', x: expect.closeTo(6, 0) }]])
})

test('the names over the things are right from the first picture after a leap', async () => {
  await house({ home: sampleHome(), ...told })
  await rest()
  const meant: string[] = [], late: string[] = []
  const off = addAfterEffect(() => {
    const el = document.querySelector<HTMLElement>('[data-key="p:p-lamp"]')
    if (!el?.style.transform) return
    const to = new DOMMatrix(el.style.transform), is = el.getBoundingClientRect(), page = el.closest('.mh-scene')!.getBoundingClientRect()
    meant.push(el.style.transform)
    if (Math.hypot(is.x - page.x - to.e, is.y - page.y - to.f) > 1) late.push(`${is.x}, ${is.y} for ${el.style.transform}`)
  })
  await show({ levelId: 'l0' })
  await markAt('p:p-lamp')
  await rest()
  expect([...new Set(meant)]).toHaveLength(1)
  await show({ focus: 'r-living' })
  await rest()
  off()
  expect(new Set(meant).size, 'it went along').toBeGreaterThan(1)
  expect(late).toEqual([])
})

test('a picture of the house can be taken for its card', async () => {
  const shoot: { current: (() => HTMLCanvasElement) | null } = { current: null }
  await house({ home: sampleHome(), still: true, levelId: 'l0', focus: 'r-living', shoot, ...told })
  await rest()
  const shot = shoot.current!(), all = shot.getContext('2d')!.getImageData(0, 0, shot.width, shot.height).data
  expect(new Set(Array.from({ length: 500 }, (_, i) => all[Math.floor((i * all.length) / 500 / 4) * 4])).size, 'there is something on it').toBeGreaterThan(5)
  // The next room comes at once, without a flight.
  await show({ focus: 'r-kitchen', jump: true })
  await rest()
  const p = at(8, 0, 2.3), r = scene().gl.domElement.getBoundingClientRect()
  expect(Math.hypot(p.x - r.x - r.width / 2, p.y - r.y - r.height / 2)).toBeLessThan(r.width / 5)
})

test('a cellar shows itself from outside when something is wrong in it', async () => {
  const { home, devices } = furnished()
  const cellar: Level = { ...home.levels[0]!, id: 'c', name: 'Cellar', kind: 'basement', elevation: -2.6, height: 2.3, openings: [], items: [], rooms: [], placements: [{ id: 'wet', deviceId: 'd-wet', kind: 'leak', rot: 0, anchor: { type: 'point', x: 3, y: 3, height: 0.05 } }], walls: home.levels[1]!.walls.map((w) => ({ ...w, id: 'c' + w.id })) }
  const plan = { ...home, levels: [cellar, ...home.levels] }, leak = (on: boolean) => ({ ...devices, 'd-wet': { ...devices['d-p-smoke']!, id: 'd-wet', kind: 'leak' as const, state: { leak: on } } })
  await house({ home: plan, devices: leak(false), ...told })
  await rest()
  expect(mark('p:wet')!.parentElement!.style.display).toBe('none')
  await show({ devices: leak(true) })
  await rest()
  expect(mark('p:wet')!.parentElement!.style.display).toBe('')
  expect(mark('p:wet')!.textContent).toBe('Water!')
  // So it does when a sensor sees somebody there: some say that things move, some that a person is there. And while a gate closes, and as long as a photo is shown.
  const guard = (kind: 'motion' | 'gate' | 'camera') => change(plan, 0, () => ({ placements: [{ id: 'wet', deviceId: 'd-wet', kind, rot: 0, anchor: { type: 'point', x: 3, y: 3, height: 2 } }] })), photo = { 'd-wet': 'data:image/gif;base64,R0lGODlhAQABAAAAACw=' }
  for (const [kind, state, shown, caught] of [['motion', { occupancy: true }, ''], ['motion', { occupancy: false }, 'none'], ['motion', { motion: true }, ''], ['gate', { status: 'closed' }, 'none'], ['gate', { status: 'closing' }, ''], ['camera', { motion: false }, 'none'], ['camera', { motion: false }, '', photo]] as const) {
    await show({ home: guard(kind), caught, devices: { ...devices, 'd-wet': { ...devices['d-p-smoke']!, id: 'd-wet', kind, state } } })
    await rest()
    expect(mark('p:wet')!.parentElement!.style.display, kind + JSON.stringify(state)).toBe(shown)
  }
})

test('every form of roof is built, with none the rooms are open', async () => {
  await house({ home: sampleHome(), ...told })
  await rest()
  const roofs = () => { let n = 0; scene().scene.traverseVisible((o) => void (n += Number(o.userData.roof !== undefined))); return n }
  const gable = roofs()
  await show({ home: { ...sampleHome(), roof: 'flat' } })
  await rest()
  const flat = roofs()
  await show({ home: { ...sampleHome(), roof: 'none' } })
  await rest()
  expect(gable).toBeGreaterThan(roofs())
  expect(flat).toBeGreaterThan(roofs())
  await tap(onPage(new THREE.Vector3(8, 3.1, 2)))
  expect(picked).toHaveLength(1)
})
