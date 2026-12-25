import { expect, test } from 'vitest'
import type { Device } from './types'
import { fromCode, weatherNow, type Forecast } from './weather'

const station = (state: Device['state'], unit = 'mm/h', adapter = 'mqtt'): Device => ({ id: 's', name: 's', kind: 'weather', adapter, online: true, lastSeen: null, capabilities: [{ id: 'rain', type: 'number', unit }], state })
const area = (weather_code: number, temperature_2m = 10) => ({ current: { temperature_2m, relative_humidity_2m: 60, weather_code, wind_speed_10m: 4, wind_direction_10m: 90 } }) as Forecast

test('weather codes', () => {
  expect([0, 2, 3, 45, 53, 65, 73, 82, 86, 95, 99].map((c) => fromCode(c)[0])).toEqual(['sunny', 'partly', 'cloudy', 'fog', 'rain', 'rain', 'snow', 'rain', 'snow', 'thunder', 'hail'])
  expect(fromCode(61)[1]).toBeLessThan(fromCode(65)[1])
})

test('what the station measures beats the forecast', () => {
  const now = (d: Device | undefined, f: Forecast | null, altitude = 30, dripping = false) => weatherNow(d, f, altitude, dripping)?.condition
  expect(now(undefined, null)).toBeUndefined()
  expect(now(undefined, area(95))).toBe('thunder')
  expect(now(station({ rain: 3, temperature: 8 }), area(0))).toBe('rain')
  expect(now(station({ rain: 3, temperature: -2 }), area(0))).toBe('snow')
  expect(now(station({ rain: 0 }), area(63))).toBe('cloudy')
  // Thunder is more than the gauge can tell; a count of millimetres says nothing until it moves.
  expect(now(station({ rain: 3 }), area(95))).toBe('thunder')
  expect(now(station({ rain: 812 }, 'mm'), area(0))).toBe('sunny')
  expect(now(station({ rain: 812.2 }, 'mm'), area(0), 30, true)).toBe('rain')
  // On its own it judges clouds by the light, but not at night.
  expect(now(station({ illuminance: 50_000 }), null)).toBe('sunny')
  expect(now(station({ illuminance: 6_000 }), null)).toBe('cloudy')
  expect(now(station({ illuminance: 0 }), null, -20)).toBe('sunny')
  expect(now(station({ temperature: 5 }, 'mm'), null)).toBeNull()
})

test('a virtual station gives way to a real forecast unless it was told what to show', () => {
  expect(weatherNow(station({ rain: 4, temperature: 25 }, 'mm/h', 'demo'), area(0), 30)).toMatchObject({ condition: 'sunny', temp: 10, area: true })
  expect(weatherNow(station({ condition: 'hail' }, 'mm/h', 'demo'), area(0), 30)?.condition).toBe('hail')
  expect(weatherNow(station({ condition: 'auto', rain: 4 }, 'mm/h', 'demo'), null, 30)?.condition).toBe('rain')
})
