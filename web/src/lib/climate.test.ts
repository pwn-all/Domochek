import { expect, test } from 'vitest'
import { insideNow, outsideSensor } from './climate'
import { sampleHome } from './sample'
import type { Device, DeviceKind, Placement } from './types'

const device = (id: string, kind: DeviceKind, state: Device['state'], online = true) => ({ id, name: id, kind, state, online, capabilities: [] }) as unknown as Device

test('what hangs outside does not warm the rooms', () => {
  const home = sampleHome(), at = (deviceId: string, x: number, y: number): Placement => ({ id: 'p' + deviceId, deviceId, kind: 'climate_sensor', rot: 0, anchor: { type: 'point', x, y, height: 1 } })
  home.levels[0]!.placements.push(at('yard', -3, -3), at('room', 2, 2))
  const yard = device('yard', 'climate_sensor', { temperature: 2 }), room = device('room', 'climate_sensor', { temperature: 20, humidity: 40 })
  const all = [yard, room, device('loose', 'thermostat', { temperature: 24 }), device('boiler', 'boiler', { temperature: 60 }), device('silent', 'ac', { temperature: 30 }, false)]
  const now = insideNow(home, all)
  expect([now.count, now.temp, now.humidity, now.cold?.d.id, now.hot?.d.id]).toEqual([3, 22, 40, 'room', 'loose'])
  expect(outsideSensor(home, all)).toBe(yard)
  expect(outsideSensor(home, [yard, device('w', 'weather', {})])?.id).toBe('w')
  expect(insideNow(home, [yard])).toEqual({ count: 0, temp: null, humidity: null })
})
