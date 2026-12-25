import { expect, test } from 'vitest'
import { told } from './format'
import { dayOf, dayRange, pairsFor } from './footage'
import type { Device, Home } from './types'

const device = (id: string, name: string, kind: string) => ({ id, name, kind, capabilities: [], state: {} }) as unknown as Device
const devices = Object.fromEntries([device('c1', 'Front camera', 'camera'), device('c2', 'Eye', 'camera'), device('w', 'Leak sensor', 'leak'), device('b', 'Bathroom fan', 'fan')].map((d) => [d.id, d]))
const at = (deviceId: string, roomId: string | null) => ({ id: 'p' + deviceId, deviceId, roomId })
const home = { levels: [{ rooms: [{ id: 'r', name: 'Bathroom' }], placements: [at('c2', 'r'), at('w', 'r'), at('b', 'r'), at('c1', null)] }] } as unknown as Home

test('typed words become cameras and what they saw', () => {
  expect(pairsFor('front person', devices, home)).toEqual(['c1 person'])
  expect(pairsFor('bathroom', devices, home).every((p) => p.startsWith('c2 '))).toBe(true)
  expect(pairsFor('bathroom vehicle', devices, home)).toEqual(['c2 vehicle'])
  expect(pairsFor('elephant', devices, home)).toEqual([])
})

test('a day goes from midnight to midnight', () => {
  const [from, to] = dayRange('2026-12-31')
  expect([dayOf(from), dayOf(to - 1), dayOf(to)]).toEqual(['2026-12-31', '2026-12-31', '2027-01-01'])
})

test('a message says where it happened, once', () => {
  const say = (deviceId: string | null, body: string) => { const m = told({ title: 'Water detected', body, deviceId }, devices, home); return [m.text, m.place] }
  expect(say('w', 'Leak sensor')).toEqual(['Leak sensor', 'Bathroom'])
  expect(say('w', 'Come home')).toEqual(['Come home · Leak sensor', 'Bathroom'])
  expect(say('b', 'Bathroom fan')).toEqual(['Bathroom fan', ''])
  expect(say('c1', 'Front camera')).toEqual(['Front camera', 'Outside'])
  expect(say('w', 'Leak sensor, Bathroom')).toEqual(['Leak sensor, Bathroom', ''])
  expect(say('gone', 'Old sensor')).toEqual(['Old sensor', ''])
  expect(say(null, '')).toEqual(['', ''])
})
