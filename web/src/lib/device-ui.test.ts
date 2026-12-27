import { expect, test } from 'vitest'
import { canSwitch, co2Of, cools, counts, dangerOf, dialEnds, doing, gateAt, headline, isOn, isOpen, known, mainAction, switches, useful, within } from './device-ui'
import { valueText } from './format'
import { charging, measuresPower, powerCap, powerNow, powerOf, wholePower } from './power'
import type { Capability, Device } from './types'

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
  const dries = (state: Device['state']) => doing(device('dehumidifier', { on: true, humidity: 60, target_humidity: 50, tank: 30, ...state }))
  expect([dries({}), dries({ humidity: 45 }), dries({ tank: 100 }), dries({ power: 3 }), dries({ power: 290 })]).toEqual(['work', 'rest', 'rest', 'rest', 'work'])
})

test('a card offers what makes sense now', () => {
  const can = ['start', 'pause', 'stop'], idle = device('washer', { status: 'idle' }, can), runs = device('washer', { status: 'running', remaining: 95 }, can)
  expect([mainAction(idle)?.name, mainAction(runs)?.name]).toEqual(['start', 'pause'])
  expect([useful(idle, 'stop'), useful(runs, 'stop'), useful(runs, 'start')]).toEqual([false, true, false])
  const ovens = { ...device('stove', { status: 'idle', status_2: 'running' }, can), capabilities: ['status', 'action', 'status_2', 'action_2'].map((id) => ({ id, type: id.startsWith('a') ? 'action' as const : 'enum' as const, options: can, writable: id.startsWith('a') })) }
  expect([useful(ovens, 'stop'), useful(ovens, 'stop', 'action_2'), useful(ovens, 'start', 'action_2')], 'each of two ovens has its own buttons').toEqual([false, true, false])
  const robot = device('vacuum', { on: true }, can)
  expect([useful(robot, 'start'), useful(robot, 'stop')], 'that it is on does not tell whether it cleans').toEqual([true, true])
  expect(mainAction(robot)?.name).toBe('start')
  const radiator = { ...device('thermostat', { on: false, mode: 'heat', power: 40 }), capabilities: [{ id: 'on', type: 'bool' as const, writable: true, setting: true }, { id: 'power', type: 'number' as const, unit: 'W' }] }
  expect(doing(radiator), 'its child lock is off, and not its heating').toBe('work')
  const waits = { ...idle, state: { ...idle.state, status: 'delayed' } }
  expect([useful(waits, 'stop'), useful(waits, 'start')], 'what waits for the night can be taken back').toEqual([true, false])
  expect(headline(runs)).toBe('1 h 35 min')
  expect(mainAction(device('tv', {}))).toBeUndefined()
  const press = { id: 'empty_dustbin', type: 'action' as const, options: ['press'], writable: true }
  expect([mainAction({ ...idle, capabilities: [press, ...idle.capabilities] })?.name, mainAction({ ...idle, capabilities: [press] })?.name]).toEqual(['start', 'press'])
})

test('a gate says how far open it is and offers the way it can still go', () => {
  const gate = (state: Device['state']) => device('gate', state, ['open', 'stop', 'close'])
  expect([gate({ status: 'closed' }), gate({ status: 'open' }), gate({ status: 'opening', position: 40 })].map(gateAt)).toEqual([0, 1, 0.4])
  expect([isOpen(gate({ status: 'closed' })), isOpen(gate({ status: 'open' })), isOpen(gate({ status: 'closing' })), isOpen(gate({ status: 'opening', position: 0 }))], 'one that moves is not shut').toEqual([false, true, true, true])
  expect([useful(gate({ status: 'closed' }), 'open'), useful(gate({ status: 'closed' }), 'close'), useful(gate({ status: 'open' }), 'open')]).toEqual([true, false, false])
  expect([useful(gate({}), 'open'), useful(gate({}), 'close')], 'one that never says where it is can be sent both ways').toEqual([true, true])
})

test('a blind shows the way it can still go, and one that does not say that it moves can be stopped', () => {
  const blind = (state: Device['state']) => device('cover', state, ['open', 'stop', 'close'])
  expect([{ status: 'closed', position: 0 }, { position: 0 }, { position: 100 }, { status: 'opening', position: 30 }].map((s) => mainAction(blind(s as Device['state']))?.name)).toEqual(['open', 'open', 'close', 'stop'])
  expect([useful(blind({ status: 'closed', position: 0 }), 'close'), useful(blind({ status: 'open', position: 40 }), 'stop')]).toEqual([false, true])
})

test('a gate can be stopped at any time: many tell only that they have reached an end', () => {
  const gate = (state: Device['state']) => useful(device('gate', state, ['open', 'stop', 'close']), 'stop')
  expect([gate({ status: 'open', position: 40 }), gate({ status: 'closed', position: 0 }), gate({ status: 'open', position: 100 }), gate({ status: 'opening' })]).toEqual([true, true, true, true])
  expect(mainAction(device('gate', { status: 'closed' }, ['open', 'stop', 'close']))?.name, 'on a card there is one button').toBe('open')
  const pair = (state: Device['state']) => headline({ ...device('cover', state), capabilities: ['status', 'status_2'].map((id) => ({ id, type: 'enum' as const })) })
  expect([pair({ status: 'closed', status_2: 'closing' }), pair({ status: 'closed', status_2: 'stopped' }), pair({ status: 'closed', status_2: 'closed' })]).toEqual(['Closing', 'Stopped', 'Closed'])
})

test('a song keeps its name, and two steps of a slider do not look the same', () => {
  expect([valueText({ id: 'title', type: 'text' }, 'Home'), valueText({ id: 'mode', type: 'enum' }, 'home')]).toEqual(['Home', 'At home'])
  const volts = { id: 'number_1', type: 'number' as const, unit: 'V', step: 0.1 }
  expect([valueText({ ...volts, writable: true }, 3.2), valueText(volts, 230.4), valueText({ ...volts, writable: true, step: 1 }, 230.4)]).toEqual(['3.2 V', '230 V', '230 V'])
})

test('each of two garage doors answers for itself', () => {
  const pair = (state: Device['state'], ids = ['status', 'status_2', 'action', 'action_2']): Device =>
    ({ ...device('gate', state), capabilities: ids.map((id) => (id.startsWith('action') ? { id, type: 'action' as const, writable: true, options: ['open', 'stop', 'close'] } : { id, type: id.startsWith('position') ? 'number' as const : 'enum' as const })) })
  const second = pair({ status: 'closed', status_2: 'open' })
  expect([isOpen(second), gateAt(second), headline(second), known(second), known(pair({ status: 'closed' }))]).toEqual([true, 1, 'Open', true, false])
  expect([useful(second, 'close'), useful(second, 'close', 'action_2'), useful(second, 'open'), useful(second, 'open', 'action_2')]).toEqual([false, true, true, false])
  expect([mainAction(second), mainAction(pair({ status: 'closed', status_2: 'closing' })), mainAction(pair({ status: 'closed', status_2: 'closed' }))]).toEqual([{ cap: 'action_2', name: 'close' }, { cap: 'action_2', name: 'stop' }, { cap: 'action', name: 'open' }])
  // Only one of them knows its place, and nobody says which.
  const mixed = pair({ status: 'closed', status_2: 'open', position: 100 }, ['status', 'status_2', 'position', 'action', 'action_2'])
  expect([isOpen(mixed), useful(mixed, 'open'), useful(mixed, 'close', 'action_2')]).toEqual([true, true, true])
  const told = pair({ status: 'closed', position: 0, position_2: 100 }, ['status', 'position', 'position_2', 'action', 'action_2'])
  expect([isOpen(told), gateAt(told)], 'both know their place').toEqual([true, 1])
  const mute = pair({ status: 'closed' }, ['status', 'action', 'action_2'])
  expect([useful(mute, 'close', 'action_2'), useful(mute, 'open'), known(mute)], 'nobody knows which of them is closed').toEqual([true, true, false])
  const one = pair({ status: 'open' }, ['status', 'action', 'action_2'])
  expect([isOpen(one), gateAt(one), known(one), isOpen(mute)], 'one of them is open').toEqual([true, 1, false, false])
  const radio = pair({ status: 'closed', status_2: 'alive' }, ['status', 'status_2', 'action'])
  expect([isOpen(radio), known(radio), headline(radio)], 'its radio is no second gate').toEqual([false, true, 'Closed'])
  const left = pair({ status_2: 'open' }, ['status_2', 'action_2'])
  const said = (state: Device['state']): Device => ({ ...device('gate', state), capabilities: ['action', 'action_2', 'status_2'].map((id) => ({ id, type: id.startsWith('a') ? 'action' as const : 'enum' as const, options: ['open', 'close'], writable: id.startsWith('a') })) })
  expect([isOpen(said({ status_2: 'open' })), gateAt(said({ status_2: 'open' })), isOpen(said({ status_2: 'closed' })), headline(said({ status_2: 'odd' }))]).toEqual([true, 1, false, '—'])
  expect([isOpen(left), known(left), mainAction(left)], 'the first one was taken away').toEqual([true, true, { cap: 'action_2', name: 'close' }])
})

test('a television that is on may be told to play', () => {
  const tv = (state: Device['state']) => device('tv', state, ['play', 'pause'])
  expect([useful(tv({ on: true }), 'play'), useful(tv({ on: true, status: 'playing' }), 'play'), useful(tv({ on: false }), 'pause'), useful(tv({ status: 'on' }), 'play')]).toEqual([true, false, false, true])
})

test('a heat pump works while its compressor does, and a valve is open, not on', () => {
  const way = (state: Device['state']) => cools(device('heat_pump', state))
  expect([way({ mode: 'auto', supply_temperature: 12, return_temperature: 16 }), way({ mode: 'cool', supply_temperature: 52, return_temperature: 46 }), way({ mode: 'cool' }), way({ mode: 'auto' })], 'the water says it better than the mode').toEqual([true, false, true, false])
  const pump = (state: Device['state']) => doing(device('heat_pump', { mode: 'heat', ...state }))
  expect([pump({ compressor: true }), pump({ compressor: false }), pump({ power: 1400 }), pump({ power: 12 })]).toEqual(['work', 'rest', 'work', 'rest'])
  const on = { id: 'on', type: 'bool' as const }
  expect([valueText(on, true, 'valve'), valueText(on, false, 'valve'), valueText(on, true, 'plug'), valueText({ ...on, id: 'on_2' }, true, 'valve')].join()).toBe('Open,Closed,On,Open')
})

test('a lock that knows its battery and not its bolt is not known to be shut', () => {
  const jammed = { ...device('lock', { battery: 80, lock: null }), capabilities: [{ id: 'lock', type: 'bool' as const }, { id: 'battery', type: 'number' as const }] }
  expect([known(jammed), headline({ ...jammed, state: { battery: 80 } }), known({ ...jammed, state: { lock: true } }), known(device('gate', { status: 'unknown' }))]).toEqual([false, '—', true, false])
})

test('a camera and a blind say what is going on, whichever reading tells it', () => {
  const eye = (state: Device['state']) => ({ ...device('camera', state), capabilities: ['motion', 'occupancy'].map((id) => ({ id, type: 'bool' as const })) })
  expect([headline(eye({ motion: false, occupancy: true })), headline(eye({ motion: false, occupancy: false }))]).toEqual(['Motion', 'Quiet'])
  const blind = (state: Device['state']) => headline({ ...device('cover', state), capabilities: Object.keys(state).map((id) => ({ id, type: id.startsWith('position') ? 'number' as const : 'enum' as const, ...(id.startsWith('position') && { unit: '%' }) })) })
  expect([blind({ status: 'closed', status_2: 'open' }), blind({ status: 'closed', status_2: 'closed' })]).toEqual(['Open', 'Closed'])
  expect([blind({ position: 40, status: 'open' }), blind({ position: 0, status: 'stopped' }), blind({ position: 0, status: 'closed' })]).toEqual([blind({ position: 40 }), blind({ position: 0 }), blind({ position: 0 })])
})

test('every channel counts: a second door, a second outlet, a second leak', () => {
  const two = (kind: Device['kind'], id: string, a: Device['state'][string] | undefined, b: Device['state'][string] | undefined, more: Partial<Capability> = {}): Device =>
    ({ ...device(kind, { ...(a !== undefined && { [id]: a }), ...(b !== undefined && { [`${id}_2`]: b }) }), capabilities: [id, `${id}_2`].map((id) => ({ id, type: typeof a === 'number' ? 'number' : 'bool', ...more })) })
  const doors = two('contact', 'contact', false, true)
  const half = two('contact', 'contact', false, undefined)
  expect([isOpen(doors), headline(doors), known(doors), known(half), headline(half)]).toEqual([true, 'Open', true, false, '—'])
  const eye = { ...device('motion', { motion: false, occupancy: true }), capabilities: ['motion', 'occupancy'].map((id) => ({ id, type: 'bool' as const })) }
  expect([headline(eye), headline({ ...eye, state: { motion: false, occupancy: false } })], 'somebody sits there quietly').toEqual(['Motion', 'Quiet'])
  const locks = two('lock', 'lock', true, false)
  expect([isOpen(locks), headline(locks), headline(two('lock', 'lock', true, true))]).toEqual([true, 'Unlocked', 'Locked'])
  expect([dangerOf(two('leak', 'leak', false, true)), headline(two('climate_sensor', 'co2', 500, 1500, { unit: 'ppm' }))]).toEqual(['leak', '1,500 ppm'])
  const relay = two('switch', 'on', false, true, { writable: true })
  expect(canSwitch({ ...relay, capabilities: relay.capabilities.slice(1) })?.id, 'the first one was taken away').toBe('on_2')
  expect([isOn(relay), switches(relay).length, isOn(two('switch', 'on', false, true, { setting: true }))]).toEqual([true, 2, false])
})

test('a total does not count twice what goes through its outlets', () => {
  const strip = (names: string[]): Device =>
    ({ ...device('plug', Object.fromEntries(names.map((_, i) => [i ? `power_${i + 1}` : 'power', [100, 200, 300][i]!]))), capabilities: names.map((name, i) => ({ id: i ? `power_${i + 1}` : 'power', type: 'number', unit: 'W', name })) })
  const apparent = { ...strip(['Active power', 'Apparent power', 'Limit']) }
  expect(powerOf({ ...apparent, capabilities: apparent.capabilities.map((c, i) => ({ ...c, ...(i === 1 ? { unit: 'VA' } : i === 2 ? { setting: true } : { unit: 'W' }) })) }), 'only watts').toBe(100)
  expect([powerOf(strip(['Outlet 1 power', 'Outlet 2 power', 'Total power'])), powerOf(strip(['Outlet 1 power', 'Outlet 2 power'])), powerOf(strip(['Total power', 'Total power 2']))]).toEqual([300, 300, 300])
  expect(headline(strip(['Outlet 1 power', 'Outlet 2 power']))).toBe('300 W')
  const sun = { ...strip(['Power']), kind: 'solar' as const }, setting = { ...strip(['Limit']), capabilities: [{ id: 'power', type: 'number' as const, setting: true }] }
  expect([powerNow([sun]).house, powerNow([sun, strip(['Power'])]).house], 'nobody measures the house').toEqual([null, 100])
  const main = { ...sun, id: 'm', kind: 'meter' as const, online: false }
  expect([powerNow([main, strip(['Power'])]).house, powerNow([{ ...main, capabilities: [] }, strip(['Power'])]).house], 'a socket is not the whole house').toEqual([null, 100])
  const first = { ...strip(['Power']), id: 'a', kind: 'meter' as const }
  expect([powerNow([first, main]).house, powerNow([first]).house, powerNow([first, { ...main, online: true, state: { energy: 4 }, capabilities: [{ id: 'energy', type: 'number', unit: 'kWh' }] }]).house], 'one of two main meters is silent, or only counts').toEqual([null, 100, null])
  const limit = { ...strip(['Power limit', 'Active power']), kind: 'ev_charger' as const, state: { power: 7200, power_2: 0 } }, charger = { ...limit, capabilities: limit.capabilities.map((c, i) => ({ ...c, writable: !i })) }
  expect([powerOf(charger), charging(charger), measuresPower({ ...charger, capabilities: charger.capabilities.slice(0, 1) })], 'what may be drawn is not what is drawn').toEqual([0, false, false])
  const matter = (state: Device['state']) => charging({ ...device('ev_charger', state) })
  expect([matter({ on: true, status: 'idle' }), matter({ on: true, status: 'charging' }), matter({ on: true })], 'that it may is not that it does').toEqual([false, true, true])
  const two = (state: Device['state']): Device => ({ ...device('switch', state), capabilities: ['on', 'on_2'].map((id) => ({ id, type: 'bool', writable: true })) })
  expect([headline(two({ on: false })), headline(two({ on: false, on_2: false })), headline(two({ on: false, on_2: true }))]).toEqual(['—', 'Off', 'On'])
  expect([measuresPower(sun), measuresPower({ ...sun, capabilities: [{ id: 'energy_2', type: 'number', unit: 'kWh' }] }), measuresPower(setting)]).toEqual([true, true, false])
})

test('what is wished is no reading, and the total stands for its parts', () => {
  const roof = { ...device('solar', {}), capabilities: ['West power', 'Total power'].map((name, i) => ({ id: i ? 'power_2' : 'power', type: 'number' as const, unit: 'W', name })) }
  expect(powerCap(roof)?.id).toBe('power_2')
  const strings = { ...roof, capabilities: roof.capabilities.map((c, i) => ({ ...c, name: `String ${i + 1} power` })) }
  expect([wholePower(roof)?.id, wholePower(strings)]).toEqual(['power_2', undefined])
  expect(wholePower({ ...strings, capabilities: strings.capabilities.map((c, i) => ({ ...c, unit: i ? 'VA' : 'W' })) })?.id, 'apparent power is no second part').toBe('power')
  expect(headline({ ...device('thermostat', { target_temperature: 24 }), capabilities: [{ id: 'target_temperature', type: 'number', unit: '°C', writable: true }] })).toBe('—')
})

test('a button called “On” switches nothing, and a wish is not in the air', () => {
  const gas = (over: Partial<Capability>) => counts({ ...device('meter', {}), capabilities: [{ id: 'gas', type: 'number', ...over }] })
  expect([gas({}), gas({ unit: 'm³' }), gas({ unit: 'kWh' }), gas({ unit: 'm³', setting: true })], 'as the hub counts').toEqual(['gas', 'gas', undefined, undefined])
  const ends = (over: Partial<Capability>) => Object.values(dialEnds(device('boiler', { target_temperature: 55 }), { id: 'target_temperature', type: 'number', unit: '°C', ...over }))
  expect(ends({ min: 43.3, max: 60 })).toEqual([43.5, 60, 0.5])
  // 110 to 140 °F, and a fridge from 2 to 8 °C, that is 36 to 46 °F.
  const inF = (min: number, max: number) => ends({ min, max, step: 5 / 9 }).slice(0, 2).map((c) => +(c * 1.8 + 32).toFixed(6))
  expect([inF(43.3, 60), inF(2, 8), inF(3.9, 4.4)]).toEqual([[110, 140], [36, 46], [39, 40]])
  expect([1.9, 3, 8.1].map((v) => within({ id: 'x', type: 'number', min: 2, max: 8 }, v))).toEqual([2, 3, 8])
  const remote: Device = { ...device('other', {}), capabilities: [{ id: 'on', type: 'action', options: ['press'], writable: true }] }
  expect(canSwitch(remote)).toBeUndefined()
  const air = { ...device('climate_sensor', { co2: 650, co2_2: 1500 }), adapter: 'mqtt', capabilities: ['co2', 'co2_2'].map((id, i) => ({ id, type: 'number' as const, unit: 'ppm', writable: !!i })) }
  expect([co2Of(air), dangerOf(air), co2Of({ ...air, adapter: 'demo' })]).toEqual([650, null, 1500])
  // Half of it has not said anything: that is no quiet, but one that sees somebody has said enough.
  const eye = (state: Device['state']) => ({ ...device('motion', state), capabilities: ['motion', 'occupancy'].map((id) => ({ id, type: 'bool' as const })) })
  expect([{ motion: false }, { motion: true }, { motion: false, occupancy: false }].map((s) => known(eye(s as Device['state'])))).toEqual([false, true, true])
})

test('a limit that can be set is not what the device draws', () => {
  const box: Device = { ...device('plug', { power: 3680, power_2: 40 }), capabilities: [{ id: 'power', type: 'number', unit: 'W', writable: true }, { id: 'power_2', type: 'number', unit: 'W' }] }
  expect([powerCap(box)?.id, headline(box), doing({ ...box, state: { power: 3680, power_2: 0 } })]).toEqual(['power_2', '40 W', 'rest'])
})

test('a dial goes as far as its device stands', () => {
  const target: Capability = { id: 'target_temperature', type: 'number', unit: '°C', writable: true }
  const ends = (kind: Device['kind'], state: Device['state'], more: Partial<Capability> = {}) => dialEnds(device(kind, state), { ...target, ...more })
  expect(ends('heat_pump', { target_temperature: 52, water_temperature: 48 })).toEqual({ min: 30, max: 65, step: 0.5 })
  expect(ends('thermostat', { target_temperature: 21 })).toEqual({ min: 5, max: 30, step: 0.5 })
  expect(ends('heat_pump', { target_temperature: 35 }), 'the water of the heating, without its own reading').toMatchObject({ min: 5, max: 35 })
  expect(ends('boiler', { target_temperature: 70 }, { min: 40, step: 1 })).toEqual({ min: 40, max: 70, step: 1 })
})

test('what a meter tells for both directions', () => {
  const meter = (kind: Device['kind'], state: Device['state']): Device => ({ ...device(kind, state), capabilities: Object.keys(state).map((id) => ({ id, type: 'number', unit: id.startsWith('energy') ? 'kWh' : 'W' })) })
  const grid = meter('meter', { power: 0, power_export: 1500 }), sun = meter('solar', { power: 2000 })
  expect([powerOf(grid), powerNow([grid, sun]).house, powerOf(meter('solar', { power: 2000, power_export: 1500 }))]).toEqual([-1500, 500, 2000])
  expect([powerOf(meter('meter', { power: null, power_export: 0 })), powerOf(meter('meter', { power: null, power_export: 700 })), powerNow([meter('meter', { power: null, power_export: 0 }), sun]).house], 'what is bought is not known').toEqual([null, -700, null])
  expect([powerOf(meter('meter', { energy: 40, power_export: 0 })), powerOf(meter('meter', { energy: 40, power_export: 700 })), powerOf(meter('meter', { power_export: 0 }))], 'it counts what is bought and tells only the watts that are sold').toEqual([null, -700, 0])
  const half = (sold: number) => { const { power: _, ...state } = meter('meter', { power: 0, power_export: sold }).state; return { ...meter('meter', { power: 0, power_export: sold }), state } }
  expect([headline(half(700)), headline(half(0))]).toEqual([`${headline(meter('meter', { power: -700 }))}`, '—'])
  expect(wholePower(grid), 'the history of one direction is not the whole').toBeUndefined()
  // "Total" is what is bought here. One that goes below zero has what is sold in it already.
  const named = (d: Device): Device => ({ ...d, capabilities: d.capabilities.map((c, i) => ({ ...c, name: i ? 'Export power' : 'Total power' })) })
  expect([powerOf(named(grid)), wholePower(named(grid)), powerOf(named(meter('meter', { power: -1500, power_export: 1500 })))]).toEqual([-1500, undefined, -1500])
  expect(powerNow([meter('meter', { energy: 40 }), meter('plug', { power: 60 })]).house, 'its meter only counts').toBeNull()
})
