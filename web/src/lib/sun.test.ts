import { expect, it } from 'vitest'
import { sunPosition } from './sun'

it('puts the sun where almanacs do (Berlin)', () => {
  const noon = sunPosition(Date.UTC(2026, 5, 21, 11, 8), 52.52, 13.405)
  expect(noon.altitude).toBeCloseTo(60.9, 0)
  expect(noon.azimuth).toBeCloseTo(180, -1)
  const morning = sunPosition(Date.UTC(2026, 5, 21, 2, 43), 52.52, 13.405)
  expect(Math.abs(morning.altitude + 0.8)).toBeLessThan(0.6)
  expect(morning.azimuth).toBeGreaterThan(40)
  expect(morning.azimuth).toBeLessThan(55)
})
