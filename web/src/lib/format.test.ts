import { expect, it } from 'vitest'
import { capName, clocks, lasting, price, titleOf, valueText } from './format'
import { unpriced } from './power'
import type { Capability, Device, Home } from './types'

it('the hour that comes twice in autumn is told from the first one', () => {
  expect(clocks(['2026-10-25T01:00', '2026-10-25T02:00', '2026-10-25T02:00', '2026-10-25T03:00'], { hour: '2-digit', minute: '2-digit' })).toEqual(['01:00', '02:00', '02:00 (2)', '03:00'])
})

it('a pause is told to the second', () => {
  expect([0, 9, 60, 90, 300].map(lasting)).toEqual(['0 s', '9 s', '1 min', '1 min 30 s', '5 min'])
})

it('the price of a unit keeps what is less than a cent', () => {
  expect([0.3, 0.2875].map((v) => price(v, 'EUR'))).toEqual(['€0.30', '€0.2875'])
  expect(valueText({ id: 'price', type: 'number', unit: 'EUR/kWh' }, 0.2875)).toMatch(/^0\.2875/)
})

it('what a sensor says in its own words stays as it is, and only a word that everybody uses is translated', () => {
  const says = (id: string, v: string) => valueText({ id, type: 'text' }, v)
  expect([says('phone_ssid', 'HOME_5G'), says('phone_ssid', 'home_5g'), says('phone_ssid', 'Home'), says('phase', 'docked')]).toEqual(['HOME_5G', 'home_5g', 'Home', 'Docked'])
  expect([says('status', 'preHeating'), says('program_2', 'extra_dry')]).toEqual(['pre heating', 'extra dry'])
})

it('a small number in a unit of somebody else is not told as nothing', () => {
  const says = (unit: string, v: number) => valueText({ id: 'x', type: 'number', unit }, v)
  expect([says('mg/m³', 0.03), says('EUR', 3.47), says('kg', 72.4), says('km', 1234.56)]).toEqual(['0.03 mg/m³', '3.47 EUR', '72.4 kg', '1,234.6 km'])
  expect([says('%', 40.6), says('ppm', 612.4), says('\u03bcg/m³', 7.8), says('V', 231.4)]).toEqual(['41%', '612 ppm', '8 \u03bcg/m³', '231 V'])
})

it('panels give energy, and use none', () => {
  expect([capName({ id: 'energy' }), capName({ id: 'energy_2' }, 'solar'), capName({ id: 'power' }, 'solar')]).toEqual(['Energy used', 'Energy produced 2', 'Power'])
})

it('what a reading is called says what it is about', () => {
  const co: Capability = { id: 'gas_leak', type: 'bool', name: 'Carbon monoxide' }
  expect([capName(co), valueText(co, true), valueText(co, false), valueText({ id: 'gas_leak', type: 'bool' }, true)]).toEqual(['Carbon monoxide', 'Carbon monoxide!', 'Clear', 'Gas!'])
  expect([capName({ id: 'tank' }), capName({ id: 'tank' }, 'boiler')]).toEqual(['Water tank is full', 'Hot water left'])
  const volts: Capability = { id: 'voltage', type: 'number', unit: 'V' }
  expect([valueText(volts, 12.53), valueText(volts, 2.6), valueText(volts, 231.4)]).toEqual(['12.53 V', '2.6 V', '231 V'])
})

it('a limit is shown as it is set', () => {
  const cap = (writable: boolean): Capability => ({ id: 'power', type: 'number', unit: 'W', writable, step: 1 })
  expect([valueText(cap(true), 1504), valueText(cap(true), 1500), valueText(cap(false), 1504)]).toEqual(['1,504 W', '1.5 kW', '1.5 kW'])
  const left = (writable: boolean): Capability => ({ id: 'remaining', type: 'number', unit: 'min', writable, step: 0.1 })
  expect([valueText(left(true), 60.5), valueText(left(true), 90), valueText(left(false), 60.5)]).toEqual(['60.5 min', '1 h 30 min', '1 h 1 min'])
  expect(valueText({ id: 'duration', type: 'number', unit: 'min', writable: true }, 60.5), 'without a step of its own').toBe('60.5 min')
  const warm = (step: number): Capability => ({ id: 'target_temperature', type: 'number', unit: '°C', writable: true, step })
  expect([valueText(warm(5 / 9), 200 / 9), valueText(warm(0.25), 22.25)], 'a degree of Fahrenheit is five ninths').toEqual(['22.2°', '22.25°'])
})

it('of two rooms with one name each tells its floor', () => {
  const room = (id: string, name: string) => ({ id, type: 'bathroom', name, anchor: { x: 0, y: 0 } })
  const home = { levels: [{ name: 'Ground', rooms: [room('a', 'Bath'), room('b', 'Hall')] }, { name: 'Attic', rooms: [room('c', 'Bath')] }] } as unknown as Home
  expect(home.levels.flatMap((l) => l.rooms.map((r) => titleOf(home, l, r)))).toEqual(['Bath, Ground', 'Hall', 'Bath, Attic'])
})

it('water without a price has no cost, nor is none used one that is lacking', () => {
  const devices = { a: { price: null }, b: { price: 2 } } as unknown as Record<string, Device>
  expect([['a', 3, 0], ['a', 0, 0], ['b', 3, 0], ['a', 3, 1], ['gone', 3, 1]].map(([id, total, cost]) => unpriced({ deviceId: id as string, total: total as number, cost: cost as number }, devices))).toEqual([true, false, false, true, false])
})
