import { expect, test } from 'vitest'
import type { Device, DeviceKind, Home } from '../lib/types'
import { modeFacts } from './ModeNote'

const device = (kind: DeviceKind, state: Device['state'], online = true) => ({ id: kind + JSON.stringify(state), name: kind, kind, state, online, capabilities: [] }) as unknown as Device

test('a mode says what it shows, and tells missing devices from silent ones', () => {
  for (const mode of ['climate', 'energy', 'security'] as const) expect(modeFacts(mode, null, []).main).toBeNull()
  expect(modeFacts('climate', null, [device('climate_sensor', { temperature: 20 }, false)]).main).not.toBeNull()
  const warm = modeFacts('climate', null, [device('climate_sensor', { temperature: 20 }), device('thermostat', { temperature: 24 })])
  expect(warm.main).toContain('22')
  expect(warm.more).toMatch(/thermostat 24.*climate_sensor 20/)
  // Two thermometers of one room are told apart.
  const pose = { x: 1, y: 1, height: 1 }, both = [device('climate_sensor', { temperature: 19 }), device('thermostat', { temperature: 24 })]
  const home = { levels: [{ id: 'l', walls: [], openings: [], items: [], rooms: [{ id: 'r', name: 'Salon' }], placements: both.map((d) => ({ id: d.id, deviceId: d.id, kind: d.kind, roomId: 'r', anchor: { type: 'point', ...pose } })) }] } as unknown as Home
  expect(modeFacts('climate', home, both).more).toMatch(/Salon, thermostat 24.*Salon, climate_sensor 19/)
  expect(modeFacts('energy', null, [device('plug', { power: 70 }), device('light', { power: 5 })]).more).toContain('plug')
  const measures = (d: Device, id: string, unit: string) => ({ ...d, capabilities: [{ id, type: 'number' as const, unit }] })
  const sun = measures(device('solar', { power: 650 }), 'power', 'W'), grid = (power: number) => measures(device('meter', { power }), 'power', 'W')
  expect([modeFacts('energy', null, [sun]).main, modeFacts('energy', null, [measures(device('meter', { energy: 3 }), 'energy', 'kWh')]).main]).toEqual(['650\u00a0W from the sun', 'The meter counts'])
  expect([modeFacts('energy', null, [{ ...sun, online: false }, grid(-1500)]).main, modeFacts('energy', null, [{ ...sun, online: false }, grid(300)]).main], 'what is sold comes from somewhere').toEqual(['The devices do not answer', '300\u00a0W now'])
  expect(modeFacts('security', null, [device('contact', { contact: true }), device('leak', { leak: true })]).bad).toBe(true)
  expect(modeFacts('security', null, [device('contact', { contact: false })]).bad).toBe(false)
  expect(modeFacts('security', null, [device('contact', { contact: false }), device('lock', { lock: false }, false)]).main, 'nobody knows about the lock').toBe('Not responding: 1')
  expect(modeFacts('security', null, [device('lock', { battery: 80 })]).main, 'it only speaks of its battery').toBe('Not responding: 1')
  expect(modeFacts('security', null, [device('valve', { on: true, leak: true })]).bad, 'whatever has found the leak').toBe(true)
  expect(modeFacts('security', null, [device('contact', { contact: false }), device('motion', { occupancy: true })]).main).toBe('Movement: motion')
  expect(modeFacts('security', null, [device('camera', {}), device('smoke', { smoke: false }, false)]), 'a camera says nothing about the detector').toMatchObject({ main: 'Not responding: 1', more: 'cameras: 1' })
})
