import { expect, test } from 'vitest'
import { sampleHome } from './sample'
import type { Device } from './types'
import { deviceWords, matches } from './format'
import { available, defaults, moveTo, type House } from './widgets'

const device = (id: string, kind: Device['kind'], caps: string[]): Device => ({ id, name: id, kind, adapter: 'demo', online: true, state: {}, capabilities: caps.map((c) => ({ id: c, type: 'number' })) }) as unknown as Device
const house = (...list: Device[]): House => ({ devices: Object.fromEntries(list.map((d) => [d.id, d])), home: null, automations: [], people: [], forecast: false })

test('an empty home offers nothing, and nothing is shown that is not there', () => {
  expect(Object.values(available(house())).flat()).toEqual([])
  expect(defaults(house())).toEqual([])
})
test('widgets follow what the home has', () => {
  const h = house(device('lamp', 'light', ['on']), device('tv', 'plug', ['on', 'power']), device('heat', 'thermostat', ['target_temperature']))
  expect(defaults(h)).toEqual(['energy', 'group:light', 'group:plug', 'device:heat', 'usage'])
  expect(available({ ...h, home: sampleHome() }).rooms.length).toBeGreaterThan(3)
  expect(available(h).devices).toHaveLength(3)
})
test('water and gas get a card of their own', () => {
  const h = house(device('cold', 'water_meter', ['water']), device('valve', 'other', ['on', 'water_2']), device('boiler', 'gas_meter', ['gas']))
  expect(available(h).house).toEqual(['water', 'gas'])
  expect(defaults(h)).toEqual(['water', 'gas'])
  expect(available(house(device('air', 'climate_sensor', ['co2']))).house).toEqual(['air'])
})
test('a home still being set up starts with its rooms', () => {
  const h = { ...house(device('lamp', 'light', ['on'])), home: sampleHome() }
  expect(defaults(h)).toEqual(['group:light', ...available(h).rooms])
})
test('a widget takes the place it is dropped on', () => {
  expect(moveTo(['a', 'b', 'c', 'd'], 'a', 'c')).toEqual(['b', 'c', 'a', 'd'])
  expect(moveTo(['a', 'b', 'c', 'd'], 'd', 'b')).toEqual(['a', 'd', 'b', 'c'])
  expect(moveTo(['a', 'b'], 'x', 'b')).toEqual(['a', 'b'])
})

test('a widget is found by any part of its words', () => {
  const lamp = 'Отдельные устройства Торшёр Гостиная Lamp Лампа'
  expect([matches('', lamp), matches('гост торше', lamp), matches(' LAMP ', lamp), matches('кухня торшер', lamp)]).toEqual([true, true, true, false])
  expect(matches('торшер light', deviceWords(device('x', 'light', []), null))).toBe(true)
})
