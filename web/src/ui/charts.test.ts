import { expect, it } from 'vitest'
import { ticks } from './charts'

it('a scale ends, also for averages that differ by a rounding error', () => {
  expect(ticks(21.3, 21.300000000000004).length).toBeLessThan(10)
  expect(new Set(ticks(0, 0.1 + 0.2 - 0.3)).size, 'what is left of a sum that is nothing').toBeGreaterThan(3)
  expect(ticks(0, 0.02)).toEqual([0, 0.005, 0.01, 0.015, 0.02])
})
