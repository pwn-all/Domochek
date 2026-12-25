import { expect, test } from 'vitest'
import type { Home, Item, Level, Wall } from '../lib/types'
import { arrayOf, roofGeometry, roofs } from './roof'
import { carry, coverWalls, looseWalls, postSpots, shelterOf } from './shelter'

const wall = (id: string, ax: number, ay: number, bx: number, by: number): Wall => ({ id, a: { x: ax, y: ay }, b: { x: bx, y: by }, thickness: 0.3 })
const house = [wall('h1', 0, 0, 7, 0), wall('h2', 7, 0, 7, 6), wall('h3', 7, 6, 0, 6), wall('h4', 0, 6, 0, 0)]
// Three sides of a gazebo, open to the north.
const three = [wall('w1', -0.65, 23.1, -0.65, 26.25), wall('w2', -0.65, 26.25, 5.6, 26.25), wall('w3', 5.6, 26.25, 5.6, 23.1)]
const plan = (items: Item[] = [], walls = [...house, ...three]): Level => ({ id: 'l', name: '', kind: 'floor', elevation: 0, height: 2.7, walls, openings: [], rooms: [], items, placements: [] })
const home = (level: Level, roof: Home['roof'] = 'flat') => ({ name: '', kind: 'house', northDeg: 0, roof, levels: [level] }) as unknown as Home

test('three walls that close no room get a roof as high as they are', () => {
  const level = plan()
  expect(looseWalls(level).map((w) => w.id)).toEqual(['w1', 'w2', 'w3'])
  expect(coverWalls(level, 'h1')).toBeNull()
  for (const id of ['w1', 'w2', 'w3']) {
    const roof = coverWalls(level, id)!
    expect(roof.kind).toBe('canopy')
    expect([roof.x, roof.y]).toEqual([expect.closeTo(2.48, 1), expect.closeTo(24.68, 1)])
    expect([roof.w, roof.d].sort()).toEqual([3.15, 6.25])
    expect(shelterOf(level, roof)).toMatchObject({ onWalls: true, height: 2.7 })
    // Covered once is enough.
    expect(coverWalls(plan([roof]), 'w2')).toBeNull()
  }
})

test('a shelter has its own roof even when the house has none', () => {
  const gazebo: Item = { id: 'g', kind: 'gazebo', x: 15, y: 15, w: 3.6, d: 3.6, h: 2.2, rot: 0 }
  const own = roofs(home(plan([gazebo]), 'none')).filter((r) => r.item)
  expect(own).toHaveLength(1)
  expect(own[0]!.base).toBeCloseTo(2.2)
  expect(roofGeometry(own[0]!).getAttribute('position').count).toBeGreaterThan(0)
  expect(shelterOf(plan([gazebo]), gazebo)).toEqual({ onWalls: false, height: 2.2, held: '0'.repeat(postSpots(3.6, 3.6).length) })
})

test('panels put on a gazebo lie on its roof and go where it goes', () => {
  const gazebo: Item = { id: 'g', kind: 'gazebo', x: 15, y: 15, w: 3.6, d: 3.6, h: 2.2, rot: 0 }
  const level = { ...plan([gazebo]), placements: [{ id: 'p', kind: 'solar', deviceId: null, anchor: { type: 'point', x: 15, y: 15.9, height: 3, on: true } }] } as unknown as Level
  const list = roofs(home(level))
  expect(arrayOf(level, 0, level.placements[0]!, list, 0)).toMatchObject({ mount: 'roof' })
  const moved = carry(level, gazebo, { ...gazebo, x: 18, rot: 90 }).placements[0]!.anchor
  expect(moved).toMatchObject({ x: expect.closeTo(17.1), y: expect.closeTo(15) })
})
