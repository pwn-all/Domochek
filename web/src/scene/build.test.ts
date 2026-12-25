import { expect, test } from 'vitest'
import { Builder, PAL } from './build'

test('merges coloured primitives into one geometry standing on the floor', () => {
  const g = new Builder().box(1, 2, 1, 0, 0, 0, PAL.wood).cyl(0.2, 0.2, 1, 2, 0, 0, PAL.metal, 8).ball(0.5, 0.5, 0.5, 0, 3, 0, PAL.leaf).build()
  g.computeBoundingBox()
  expect(g.getAttribute('color').count).toBe(g.getAttribute('position').count)
  expect(g.boundingBox!.min.y).toBeCloseTo(0)
  expect(g.boundingBox!.max.y).toBeCloseTo(3.5)
  expect(g.boundingBox!.max.x).toBeCloseTo(2.2)
})
