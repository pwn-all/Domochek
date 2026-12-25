import { expect, test } from 'vitest'
import { isVoice, toInt16 } from './recorder'

test('a voice stands out from its room, not from a fixed line', () => {
  expect(isVoice(0.02, 0.004)).toBe(true)
  expect(isVoice(0.02, 0.012)).toBe(false) // A loud fan.
  expect(isVoice(0.008, 0.0005)).toBe(false) // A very quiet room: somebody shifts on a chair.
})

test('samples that are too loud are cut and do not wrap round', () => {
  expect([...toInt16(Float32Array.from([0, 1, -1, 1.7, -1.7, 0.5]))]).toEqual([0, 32767, -32767, 32767, -32767, 16384])
})
