import { expect, it } from 'vitest'
import { contours, projectOnWall } from './geometry'
import { starterHome } from './starter'

const none = { basement: false, attic: false, garage: false, annex: false, solar: false, battery: false, ev: false }

it('builds a house with everything ticked', () => {
  const h = starterHome({ kind: 'house', name: 'H', lang: 'ru', floors: 2, area: 80, roof: 'flat', extras: { basement: true, attic: true, garage: true, annex: true, solar: true, battery: true, ev: true } })
  expect(h.levels.map((l) => l.kind)).toEqual(['basement', 'floor', 'floor', 'attic'])
  const ground = h.levels.find((l) => l.id === 'l0')!
  expect(ground.elevation).toBe(0)
  expect(contours(ground)).toHaveLength(3)
  expect(ground.rooms.map((r) => r.type)).toEqual(['garage'])
  expect(contours(h.levels[2]!)[0]!.area).toBeCloseTo(80, -1)
  expect(h.levels.at(-1)!.items.map((i) => i.kind)).toEqual(['solar', 'solar'])
  expect(h.roof).toBe('flat')
  expect(h.levels.map((l) => l.id)).toEqual(['basement', 'l0', 'l1', 'attic'])
  expect(h.levels.map((l) => l.openings.filter((o) => o.kind === 'door').length)).toEqual([0, 1, 0, 0])
  // The door swings inwards, and every window is in an outer wall that nothing was built against.
  const door = ground.openings.find((o) => o.kind === 'door')!, front = ground.walls.find((w) => w.id === door.wallId)!
  expect(front.a.y).toBe(front.b.y)
  expect(projectOnWall(front, { x: 5, y: 4 }).side).toBe(door.side)
  const sides = ground.openings.filter((o) => o.kind === 'window').map((o) => ground.walls.find((w) => w.id === o.wallId)!)
  expect(sides.length).toBeGreaterThanOrEqual(4)
  expect(sides.every((w) => w.a.y === w.b.y)).toBe(true)
})
it('starts an apartment with an empty sheet', () => {
  const h = starterHome({ kind: 'apartment', name: 'A', lang: 'en', floors: 1, area: 0, roof: 'gable', extras: none })
  expect(h.levels).toHaveLength(1)
  expect(h.levels[0]!.walls).toEqual([])
  expect(h.roof).toBe('none')
})
