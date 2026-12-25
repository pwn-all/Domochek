import { expect, test } from 'vitest'
import { CATALOG } from '../lib/catalog'
import { itemModel } from './furniture'

// Foliage is round, so it cannot reach the corners of its box.
const ROUND = new Set(['tree', 'bush', 'plant'])

test.each(Object.entries(CATALOG))('%s fills its box and stands on the floor', (kind, { w, d, h }) => {
  const { solid } = itemModel(kind, w, d, h)
  solid.computeBoundingBox()
  const { min, max } = solid.boundingBox!
  const eps = 0.02
  expect(min.x).toBeGreaterThanOrEqual(-w / 2 - eps)
  expect(max.x).toBeLessThanOrEqual(w / 2 + eps)
  expect(min.z).toBeGreaterThanOrEqual(-d / 2 - eps)
  expect(max.z).toBeLessThanOrEqual(d / 2 + eps)
  expect(max.y).toBeLessThanOrEqual(h + eps)
  expect(Math.abs(min.y)).toBeLessThan(0.005)
  const reach = ROUND.has(kind) ? 0.7 : 0.8
  expect(max.x - min.x).toBeGreaterThanOrEqual(w * reach)
  expect(max.z - min.z).toBeGreaterThanOrEqual(d * reach)
  expect(max.y - min.y).toBeGreaterThanOrEqual(h * reach)
  expect(solid.getAttribute('position').count / 3).toBeLessThan(1500)
  expect(solid.getAttribute('color').count).toBe(solid.getAttribute('position').count)
})

test('only the shower has glass', () => {
  expect(itemModel('shower', 0.9, 0.9, 2.05).glass).toBeDefined()
  expect(itemModel('sofa', 2.1, 0.95, 0.8).glass).toBeUndefined()
})

test('models are cached by kind and size', () => {
  expect(itemModel('sofa', 2, 1, 0.8)).toBe(itemModel('sofa', 2, 1, 0.8))
  expect(itemModel('sofa', 2, 1, 0.8)).not.toBe(itemModel('sofa', 2.2, 1, 0.8))
})

test('an unknown kind is a plain box', () => {
  for (const kind of ['spaceship', 'toString']) {
    const { solid } = itemModel(kind, 1, 2, 3)
    solid.computeBoundingBox()
    expect(solid.getAttribute('position').count).toBe(36)
    expect(solid.boundingBox!.getSize(solid.boundingBox!.min.clone()).toArray()).toEqual([1, 3, 2])
  }
})
