import { expect, test } from 'vitest'
import type { Device, DeviceKind } from '../lib/types'
import { modeFacts } from './ModeNote'

const device = (kind: DeviceKind, state: Device['state'], online = true) => ({ id: kind + JSON.stringify(state), name: kind, kind, state, online, capabilities: [] }) as unknown as Device

test('a mode says what it shows, and tells missing devices from silent ones', () => {
  for (const mode of ['climate', 'energy', 'security'] as const) expect(modeFacts(mode, null, []).main).toBeNull()
  expect(modeFacts('climate', null, [device('climate_sensor', { temperature: 20 }, false)]).main).not.toBeNull()
  const warm = modeFacts('climate', null, [device('climate_sensor', { temperature: 20 }), device('thermostat', { temperature: 24 })])
  expect(warm.main).toContain('22')
  expect(warm.more).toMatch(/thermostat 24.*climate_sensor 20/)
  expect(modeFacts('energy', null, [device('plug', { power: 70 }), device('light', { power: 5 })]).more).toContain('plug')
  expect(modeFacts('security', null, [device('contact', { contact: true }), device('leak', { leak: true })]).bad).toBe(true)
  expect(modeFacts('security', null, [device('contact', { contact: false })]).bad).toBe(false)
})
