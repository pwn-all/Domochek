import { expect, test } from 'vitest'
import { doing, gateAt, headline, isOpen, mainAction, useful } from './device-ui'
import { valueText } from './format'
import type { Device } from './types'

const device = (kind: Device['kind'], state: Device['state'], options: string[] = [], online = true): Device =>
  ({ id: 'x', name: 'x', kind, adapter: 'demo', online, lastSeen: null, state, capabilities: [{ id: 'action', type: 'action', writable: true, options }, { id: 'status', type: 'enum' }, { id: 'remaining', type: 'number', unit: 'min' }] })

test('the words of different makers mean the same few things', () => {
  const says = (status: string) => doing(device('washer', { status }))
  expect(['running', 'RUN', 'washing', 'rinsing', 'spinning', 'in_use', 'cleaning', 'returning', 'heating'].map(says)).toEqual(Array(9).fill('work'))
  expect(['idle', 'docked', 'power_off', 'not_running', 'standby', 'ready', 'delayed_start', 'none'].map(says)).toEqual(Array(8).fill('rest'))
  expect(['end', 'finished', 'program_ended', 'done'].map(says)).toEqual(Array(4).fill('done'))
  expect([says('paused'), says('error'), says('fluff'), doing(device('washer', { status: 'running' }, [], false))]).toEqual(['pause', 'fault', undefined, 'rest'])
})

test('without a status the power, the mode or the temperature tells', () => {
  expect(doing(device('heater', { on: true, power: 0 }))).toBe('rest')
  expect(doing(device('heater', { on: true, temperature: 19, target_temperature: 22 }))).toBe('work')
  expect(doing(device('ac', { mode: 'cool' }))).toBe('work')
  expect(doing(device('ac', { mode: 'off' }))).toBe('rest')
  expect(doing(device('washer', { power: 400 }))).toBe('work')
  expect(doing(device('washer', {}))).toBeUndefined()
})

test('a card offers what makes sense now', () => {
  const can = ['start', 'pause', 'stop'], idle = device('washer', { status: 'idle' }, can), runs = device('washer', { status: 'running', remaining: 95 }, can)
  expect([mainAction(idle)?.name, mainAction(runs)?.name]).toEqual(['start', 'pause'])
  expect([useful(idle, 'stop'), useful(runs, 'stop'), useful(runs, 'start')]).toEqual([false, true, false])
  expect(headline(runs)).toBe('1 h 35 min')
  expect(mainAction(device('tv', {}))).toBeUndefined()
})

test('a gate says how far open it is and offers the way it can still go', () => {
  const gate = (state: Device['state']) => device('gate', state, ['open', 'stop', 'close'])
  expect([gate({ status: 'closed' }), gate({ status: 'open' }), gate({ status: 'opening', position: 40 })].map(gateAt)).toEqual([0, 1, 0.4])
  expect([isOpen(gate({ status: 'closed' })), isOpen(gate({ status: 'open' }))]).toEqual([false, true])
  expect([useful(gate({ status: 'closed' }), 'open'), useful(gate({ status: 'closed' }), 'close'), useful(gate({ status: 'open' }), 'open')]).toEqual([true, false, false])
})

test('a heat pump works while its compressor does, and a valve is open, not on', () => {
  const pump = (state: Device['state']) => doing(device('heat_pump', { mode: 'heat', ...state }))
  expect([pump({ compressor: true }), pump({ compressor: false }), pump({ power: 1400 }), pump({ power: 12 })]).toEqual(['work', 'rest', 'work', 'rest'])
  const on = { id: 'on', type: 'bool' as const }
  expect([valueText(on, true, 'valve'), valueText(on, false, 'valve'), valueText(on, true, 'plug')].join()).toBe('Open,Closed,On')
})
