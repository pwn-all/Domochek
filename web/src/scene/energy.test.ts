import { expect, test } from 'vitest'
import { heading } from '../lib/geometry'
import { sampleHome } from '../lib/sample'
import type { Device, DeviceKind, Item, Placement } from '../lib/types'
import { energyNodes, parkAt, parked, streams, type EnergyNode } from './energy'
import { itemPose, itemRect } from './pose'
import { arrayOf, layOn, roofs, roofSurface } from './roof'
import { skyVector } from './sun'

const home = sampleHome(), [ground, upper] = home.levels as [typeof home.levels[0], typeof home.levels[0]]
const node = (kind: EnergyNode['kind'], power: number): EnergyNode => ({ id: kind, kind, power, levelId: 'l0', x: 0, z: 0, h: 1 })
const flows = (...nodes: EnergyNode[]) => Object.fromEntries(streams(nodes, { levelId: 'l0', x: 0, z: 0, h: 1 }).map((s) => [s.id, s.power]))

test('the sun serves the house, then the battery, the car and the grid', () => {
  // 3000 W from the roof, 800 W from the grid; the battery takes 1000 W, the car 2300 W, so the house uses 500 W.
  expect(flows(node('solar', 3000), node('meter', 800), node('battery', 1000), node('ev_charger', 2300)))
    .toEqual({ 'solar>house': 500, 'solar>battery': 1000, 'solar>ev_charger': 1500, 'meter>ev_charger': 800 })
  expect(flows(node('solar', 3000), node('meter', -2500))).toEqual({ 'solar>house': 500, 'solar>meter': 2500 })
  expect(flows(node('solar', 0), node('battery', -700), node('meter', 300))).toEqual({ 'battery>house': 700, 'meter>house': 300 })
})

const solar = (x: number, y: number, on?: 'roof', rot = 0): Placement => ({ id: 's', deviceId: 'd', kind: 'solar', rot, anchor: { type: 'point', x, y, height: 0, ...(on && { on }) } as Placement['anchor'] })

test.each(['gable', 'flat'] as const)('panels put anywhere on a %s roof lie whole on it', (kind) => {
  const list = roofs({ ...home, roof: kind })
  // On the ridge, at the eaves, at the chimney, in the corner.
  for (const [x, y] of [[5, 4], [5, 7.9], [7.3, 5.9], [2.7, 2.1], [0.2, 0.2]] as const) {
    const item = arrayOf(upper, 1, solar(x, y, 'roof'), list)!, roof = list.find((r) => r.level === 1)!
    expect(item.mount).toBe('roof')
    const tilts = [item, ...itemRect(item)].map((p) => roofSurface(roof, p)?.tilt)
    expect(tilts.every((t) => t !== undefined && t === tilts[0])).toBe(true)
    expect(layOn(roof, item)).toMatchObject({ x: item.x, y: item.y, fits: true })
  }
  expect(itemPose(arrayOf(upper, 1, solar(5, 7, 'roof'), list)!, list).rack > 0).toBe(kind === 'flat')
})

test('panels on the ground stand on a stand and look south, or where they are turned', () => {
  const list = roofs(home), item = arrayOf(ground, 0, solar(-4, 2), list, 20)!, pose = itemPose(item, list)
  expect(item).toMatchObject({ mount: 'ground', rot: -20 })
  // Where the sun stands at noon.
  const south = skyVector(180, 0, 20), front = heading(item.rot)
  expect([front.x, front.y]).toEqual([expect.closeTo(south[0]), expect.closeTo(south[2])])
  expect(pose.roof).toBeNull()
  expect(pose.position.y - (item.d / 2) * Math.sin(pose.rack)).toBeCloseTo(0.45)
  expect(arrayOf(ground, 0, solar(-4, 2, undefined, 45), list, 20)!.rot).toBe(25)
  // Indoors and on a wall it is the inverter.
  expect(arrayOf(ground, 0, solar(3, 4), list)).toBeNull()
})

test('a charging car stands beside its charger, clear of walls and things', () => {
  const charger = ground.placements.find((p) => p.kind === 'ev_charger')!, at = parkAt(ground, charger)!
  expect(at.x).toBeGreaterThan(14.8)
  for (const c of itemRect({ ...at, w: 1.85, d: 4.5 })) expect(c.x > 14.1 && c.x < 18.5).toBe(true)
  const device = (kind: DeviceKind, power: number): Device => ({ id: kind, name: kind, kind, adapter: 'demo', online: true, lastSeen: null, capabilities: [], state: { power } })
  const bound = (p: Placement, power: number, items: Item[] = ground.items) => parked({ ...home, levels: [{ ...ground, items, placements: [{ ...p, deviceId: 'ev_charger' }] }] }, { ev_charger: device('ev_charger', power) }, [])[0]!
  expect(bound(charger, 3700)).toMatchObject({ on: true, item: false })
  expect(bound(charger, 0).on).toBe(false)
  // The car drawn in the garage is the one a charger in there feeds.
  expect(bound({ ...charger, anchor: { type: 'wall', wallId: 'g-e', offset: 3.4, height: 1.2, side: 1 } }, 3700)).toMatchObject({ item: true, x: 12 })
})

test('power starts at the panels, wherever they are', () => {
  // Without the panel on the gazebo.
  const ground = { ...home.levels[0]!, items: home.levels[0]!.items.filter((i) => i.kind !== 'solar') }
  const list = roofs(home), devices = { d: { id: 'd', name: '', kind: 'solar', adapter: 'demo', online: true, lastSeen: null, capabilities: [], state: { power: 1000 } } as Device }
  const at = (p: Placement, items = upper.items) => energyNodes({ ...home, levels: [ground, { ...upper, items, placements: [p] }] }, devices, list).nodes
  const wall: Placement = { ...solar(0, 0), anchor: { type: 'wall', wallId: 'u-n', offset: 1, height: 1, side: 1 } }
  expect(at(wall).map((n) => [n.panels, n.power])).toEqual([['u12', 500], ['u13', 500]])
  expect(at(solar(5, 6, 'roof'))).toMatchObject([{ panels: 's', power: 1000 }])
  expect(at(wall, [])).toMatchObject([{ power: 1000 }])
})
