import { beforeAll, expect, onTestFinished, test } from 'vitest'
import { page, userEvent } from 'vitest/browser'
import { del, post, put, type Automation, type Settings } from '../src/lib/api'
import { useStore } from '../src/lib/store'
import type { Device, Level } from '../src/lib/types'
import { button, demo, deviceAt, dialog, hub, instead, open } from './app'

beforeAll(demo)
const field = (name: string | RegExp) => page.getByLabelText(name)
const rule = async (name: string) => (await hub()).automations.find((a) => a.name === name)
/** Chooses in a long list, which opens in a window of its own with a search. */
async function choose(label: RegExp, words: string) {
  await button(label).last().click()
  await dialog().getByRole('searchbox').fill(words)
  await userEvent.keyboard('{Enter}')
}
const select = (label: string, option: string) => userEvent.selectOptions(page.getByRole('combobox', { name: label, exact: true }).last(), option)

test('a rule is put together from every kind of start, condition and step', { timeout: 60_000 }, async () => {
  const olga = await post<{ id: string }>('/people', { id: '', name: 'Olga', color: 1 })
  // Sunrise and dusk need a place; without the forecast nothing leaves the house.
  await put('/settings', { location: { lat: 47, lon: 7.4, name: 'Home' }, forecast: false })
  await open('/automations')
  await button('New automation').click()
  await expect.element(button('Save')).toBeDisabled()
  await field('Name').fill('Evening')

  await button('Sun').click()
  await select('Event', 'Sunrise')
  await field('Shift, min').fill('-20')
  await button('Device').first().click()
  await post(`/devices/${(await deviceAt('thermostat')).id}/command`, { capability: 'target_temperature', value: 21.5 })
  await expect.poll(async () => (await deviceAt('thermostat')).state.target_temperature).toBe(21.5)
  await choose(/^Which: /, 'thermostat')
  await select('Reading', 'Target')
  // What it says now is what one begins with, to the half degree.
  await expect.element(field('Value, °C')).toHaveValue('21.5')
  await choose(/^Which: /, 'kitchen climate')
  await select('Reading', 'CO₂')
  await select('is', '<')
  await field('Value, ppm').fill('700')
  await field('for, min').fill('5')
  await button('Time').first().click()
  await field('At').fill('18:30')
  await button('People').first().click()
  await select('Event', 'comes home')
  await select('Who', 'Olga')

  await button('Time').last().click()
  await field('From').fill('17:00')
  await field('To').last().fill('23:30')
  await button('People').last().click()
  await select('Condition', 'Nobody is home')
  await button('Daylight').click()
  await select('Condition', 'It is light outside')
  await page.getByRole('radio', { name: 'any is true' }).click()

  await button('Control').click()
  await choose(/^What: /, 'thermostat')
  await select('Set', 'Target')
  await field('Value, °C').fill('19')
  await button('Wait').click()
  // Half a minute is typed one key after another.
  await field('Minutes').click()
  await userEvent.keyboard('{Control>}a{/Control}0.5')
  await expect.element(field('Minutes')).toHaveValue('0.5')
  await field('Minutes').fill('2')
  await button('Notify').click()
  await field('Text').fill('Good evening')
  await select('Urgent', 'Yes')
  await button('Earlier').last().click()
  await button('Save').click()

  await expect.poll(() => rule('Evening')).toBeDefined()
  const { id: climate } = (await hub()).devices.find((d) => d.name === 'Climate sensor, Kitchen')!, saved = (await rule('Evening'))!
  expect(saved.triggers).toEqual([
    { type: 'sun', rise: true, offsetMin: -20 },
    { type: 'state', deviceId: climate, cap: 'co2', op: '<', value: 700, forSec: 300 },
    { type: 'time', at: '18:30', days: [] },
    { type: 'presence', event: 'arrives', personId: olga.id },
  ])
  expect(saved.conditions).toEqual([{ type: 'time', from: '17:00', to: '23:30', days: [] }, { type: 'presence', anyone: false }, { type: 'dark', dark: false }])
  expect(saved.all).toBe(false)
  expect(saved.actions).toEqual([
    { type: 'command', target: { scope: 'device', id: (await deviceAt('thermostat')).id }, cap: 'target_temperature', value: 19 },
    { type: 'notify', text: 'Good evening', alarm: true },
    { type: 'delay', sec: 120 },
  ])
  await expect.element(page.getByText(/Sunrise −20 \/ Climate sensor, Kitchen: CO₂ < 700 ppm 5 min \/ 18:30 \/ Olga comes home → Thermostat, Hall: target 19°C?, notify: Good evening, wait 2 min/)).toBeVisible()
})

test('a rule says which reading is meant by yes', async () => {
  const pump = (await hub()).devices.find((d) => d.capabilities.some((c) => c.id === 'compressor'))!
  await post('/automations', { id: 'pump', name: 'Pump', enabled: true, triggers: [{ type: 'state', deviceId: pump.id, cap: 'compressor', op: '==', value: true, forSec: 0 }], conditions: [], all: true, actions: [{ type: 'notify', text: 'It runs', alarm: false }] })
  await open('/automations')
  await expect.element(page.getByText(new RegExp(`${pump.name}: compressor yes`, 'i'))).toBeVisible()
})

test('the halls of two floors are told apart, and a limit is what the meter says now', async () => {
  const { home } = await hub(), [below, above] = home!.home!.levels as [Level, Level]
  const target = { scope: 'room' as const, id: above.rooms[0]!.id, kind: 'light' as const }
  await post('/automations', { id: 'hall', name: 'Halls', enabled: true, triggers: [], conditions: [], all: true, actions: [{ type: 'command', target, cap: 'on', value: true }] })
  await open('/automations')
  const was = useStore.getState(), meter = Object.values(was.devices).find((d) => d.kind === 'water_meter')!
  const named = (l: Level) => ({ ...l, rooms: l.rooms.map((r, i) => (i ? r : { ...r, name: 'Hall' })) })
  useStore.setState({ home: { ...was.home!, levels: [named(below), named(above)] }, devices: { ...was.devices, [meter.id]: { ...meter, state: { ...meter.state, water: 123.451 } } } })
  await expect.element(page.getByText(new RegExp(`\\(Hall, ${above.name}\\)`))).toBeVisible()
  await button('New automation').click()
  await button('Device').first().click()
  await choose(/^Which: /, meter.name)
  await expect.element(field(/^Value/)).toHaveValue('123.451')
  useStore.setState({ home: was.home, devices: was.devices })
})

test('blinds that only go all the way are opened or closed, and a player is asked for a word it says', async () => {
  const add = (id: string, name: string, kind: string, c: object, state: object) => ({ id, name, kind, adapter: 'test', online: true, lastSeen: null, state, capabilities: [c] }) as never
  await open('/automations')
  const { devices } = useStore.getState()
  onTestFinished(() => useStore.setState({ devices }))
  useStore.setState({ devices: {
    awning: add('awning', 'Awning', 'cover', { id: 'position', type: 'number', unit: '%', writable: true, min: 0, max: 100 }, { position: 60 }),
    blind: add('blind', 'Blind', 'cover', { id: 'position', type: 'number', unit: '%', writable: true, min: 0, max: 100, step: 100 }, { position: 0 }),
    wash: add('wash', 'Washer', 'washer', { id: 'status', type: 'text' }, { status: 'running' }),
    tv: add('tv', 'TV set', 'tv', { id: 'status', type: 'text' }, { status: 'paused' }),
  } })
  await button('New automation').click()
  await button('Control').click()
  await select('What', 'Awning')
  await field(/^Value/).fill('60')
  await select('What', 'Blind')
  const way = page.getByRole('combobox', { name: 'Value' })
  expect((way.element() as HTMLSelectElement).value, 'half-way is nothing it knows').toBe('close')
  await select('Value', 'Open')
  await button('Device').first().click()
  await select('Which', 'TV set')
  const value = page.getByRole('combobox', { name: 'Value' }).first().element() as HTMLSelectElement
  expect([value.value, [...value.options].find((o) => o.value === 'playing')?.text]).toEqual(['paused', 'Playing'])
  // What a washing machine says is chosen from what it has said, by the name it has here, and is sent as it is.
  instead('/devices/wash/history', () => ({ points: [], changes: ['done', 'running', 'open', 'Open'].map((v, t) => ({ t, value: v })) }))
  await select('Which', 'Washer')
  const word = page.getByRole('combobox', { name: 'Value' }).first()
  await userEvent.selectOptions(word, 'Finished (done)')
  expect((word.element() as HTMLSelectElement).value).toBe('done')
  expect([...(word.element() as HTMLSelectElement).options].map((o) => o.text), 'what looks the same is told apart').toEqual(expect.arrayContaining(['Open (open)', 'Open (Open)']))
  await userEvent.selectOptions(word, 'Another word…')
  await field(/^Value/).nth(1).fill('rinse_hold')
  await expect.element(page.getByText(/^Exactly as the device says it/)).toBeVisible()
  expect([...(word.element() as HTMLSelectElement).options].map((o) => o.value), 'half a word is no choice').not.toContain('rinse_hold')
  // One that has said nothing yet is only typed.
  instead('/devices/wash/history', () => ({ points: [], changes: [] }))
  useStore.setState(({ devices }) => ({ devices: { ...devices, wash: { ...devices.wash!, state: { ...devices.wash!.state, status: null } } } }))
  await select('Which', 'TV set')
  await select('Which', 'Washer')
  await userEvent.type(page.getByRole('textbox', { name: /^Value/ }), 'soaking')
  await expect.element(page.getByRole('textbox', { name: /^Value/ })).toHaveValue('soaking')
})

test('a page that cannot be shown leaves the way to the others', async () => {
  await open('/automations')
  await expect.element(button(/^Leak stop/)).toBeVisible()
  const { automations } = useStore.getState()
  useStore.setState({ automations: [null as unknown as Automation] })
  await expect.element(page.getByText('This screen has stopped working')).toBeVisible()
  useStore.setState({ automations })
  await page.getByRole('navigation').getByText('Devices').click()
  await expect.element(page.getByRole('heading', { name: 'Devices', level: 1 })).toBeVisible()
  await expect.element(page.getByText('This screen has stopped working')).not.toBeInTheDocument()
})

test('a step for another device starts with a value that device can take', async () => {
  await open('/automations')
  await button('New automation').click()
  await field('Name').fill('Cosy')
  await button('Control').click()
  await choose(/^What: /, 'kitchen light')
  await select('Set', 'Brightness')
  // What no lamp can do ends at what it can.
  await field('Value, %').fill('400')
  await field('Name').click()
  await expect.element(field('Value, %')).toHaveValue('100')
  await field('Value, %').fill('40')
  // The same reading of another lamp keeps the value…
  await choose(/^What: /, 'office light')
  await expect.element(field('Value, %')).toHaveValue('40')
  // …to the nearest one that lamp can do…
  const kitchen = Object.values(useStore.getState().devices).find((d) => d.kind === 'light' && /kitchen/i.test(d.name))!
  useStore.setState((s) => ({ devices: { ...s.devices, [kitchen.id]: { ...kitchen, capabilities: kitchen.capabilities.map((c) => (c.id === 'brightness' ? { ...c, min: 0, step: 25 } : c)) } } }))
  await choose(/^What: /, 'kitchen light')
  await expect.element(field('Value, %')).toHaveValue('50')
  // …and what the next device does not have starts anew.
  await choose(/^What: /, 'robot vacuum')
  await button('Save').click()
  await expect.poll(() => rule('Cosy')).toBeDefined()
  const { capabilities } = await deviceAt('vacuum'), [step] = (await rule('Cosy'))!.actions
  const cap = step?.type === 'command' ? capabilities.find((c) => c.id === step.cap && c.writable) : undefined
  expect(cap?.options).toContain(step?.type === 'command' && step.value)

  // Another device has taken the place of the one the rule was made for, and can do less.
  const { id } = await deviceAt('valve')
  await post('/automations', { id: '', name: 'Lost', enabled: true, conditions: [], all: true, triggers: [], actions: [{ type: 'command', target: { scope: 'device', id }, cap: 'brightness', value: 40 }] } satisfies Automation)
  await open('/automations')
  await button(/^Lost/).click()
  await expect.element(field('Value')).not.toBeInTheDocument()
  await select('Set', 'On')
  await button('Save').click()
  await expect.poll(async () => (await rule('Lost'))?.actions[0]).toMatchObject({ cap: 'on', value: true })
})

test('several devices are only offered what each of them understands', async () => {
  const heater = (id: string, options: string[], min: number, max: number) => ({ id, name: `Heater ${id}`, kind: 'heater', adapter: 'test', online: true, lastSeen: null, state: {}, capabilities: [{ id: 'mode', type: 'enum', writable: true, options }, { id: 'target_temperature', type: 'number', unit: '°C', writable: true, min, max }] }) as never
  await open('/automations')
  const { devices } = useStore.getState()
  useStore.setState({ devices: { a: heater('a', ['eco', 'comfort'], 5, 25), b: heater('b', ['comfort', 'boost'], 10, 30) } })
  await button('New automation').click()
  await button('Control').click()
  await select('What', 'Heater (all in the house)')
  await select('Set', 'Mode')
  expect([...(page.getByRole('combobox', { name: 'Value' }).element() as HTMLSelectElement).options].map((o) => o.text)).toEqual(['Comfort'])
  await select('Set', 'Target')
  await expect.element(field('Value, °C')).toHaveValue('10')
  // Two degrees at a time, counted from where those of that one begin.
  const slow = (id: string, min: number, step: number): Device => { const d: Device = heater(id, ['eco'], min, 30); return { ...d, capabilities: d.capabilities.map((c) => (c.type === 'number' ? { ...c, step } : c)) } }
  useStore.setState({ devices: { a: slow('a', 16, 2), b: slow('b', 17, 1) } })
  await field('Value, °C').fill('10')
  await userEvent.tab()
  await expect.element(field('Value, °C')).toHaveValue('18')
  // Two that have nothing in common are not offered together.
  const only = (id: string, option: string) => ({ ...(heater(id, [option], 5, 25) as Device), capabilities: [{ id: 'mode', type: 'enum', writable: true, options: [option] }] }) as Device
  useStore.setState({ devices: { a: only('a', 'eco'), b: only('b', 'boost') } })
  await button('Control').click()
  const offered = () => [...(page.getByRole('combobox', { name: 'What' }).elements().at(-1) as HTMLSelectElement).options].map((o) => o.text)
  await expect.poll(offered).toEqual(['Heater a', 'Heater b'])
  useStore.setState({ devices })
})

test('a group of blinds is only sent to places that every drive of them can take', async () => {
  const place = (id: string, min: number, step: number) => ({ id, type: 'number', unit: '%', writable: true, min, max: 100, step })
  const pair = { id: 'pair', name: 'Pair', kind: 'cover', adapter: 'test', online: true, lastSeen: null, state: {}, capabilities: [place('position', 0, 1), place('position_2', 0, 100)] } as never
  await open('/automations')
  const { devices } = useStore.getState()
  useStore.setState({ devices: { pair, one: { ...(pair as Device), id: 'one', name: 'One', capabilities: [place('position', 0, 1)] } as Device } })
  await button('New automation').click()
  await button('Control').click()
  await select('What', 'Blinds (all in the house)')
  const values = () => [...((page.getByRole('combobox', { name: /^Value/ }).elements()[0] as HTMLSelectElement | undefined)?.options ?? [])].map((o) => o.text)
  await expect.poll(values).toEqual(['Open', 'Close'])
  await select('What', 'One')
  await expect.element(field('Value, %')).toBeVisible()
  // One that knows only buttons cannot follow the others half-way.
  const way = { id: 'action', type: 'action', writable: true, options: ['open', 'stop', 'close'] }
  const one = useStore.getState().devices.one!
  useStore.setState({ devices: { one, plain: { ...one, id: 'plain', name: 'Plain', capabilities: [way] } as Device } })
  await select('What', 'Blinds (all in the house)')
  await select('Set', 'Position')
  await expect.poll(values).toEqual(['Open', 'Close'])
  // And one that can only be closed is never told to open.
  const only = (id: string, ...options: string[]) => ({ ...one, id, name: id, capabilities: [{ ...way, options }] }) as Device
  useStore.setState({ devices: { one, shut: only('shut', 'close', 'stop') } })
  await expect.poll(values).toEqual(['Close'])
  useStore.setState({ devices: { one, lift: only('lift', 'open') } })
  await expect.poll(values).toContain('Open')
  expect(values()).not.toContain('Close')
  // The buttons of the second drive count as well, and a place stands for those that a button lacks.
  const both = { ...one, id: 'both', name: 'Both', capabilities: [way, { ...way, id: 'action_2', options: ['close', 'stop'] }] } as Device
  useStore.setState({ devices: { both, one: { ...one, capabilities: [...one.capabilities, { ...way, options: ['stop'] }] } as Device } })
  await select('Set', 'What to do')
  await expect.poll(() => values().sort()).toEqual(['Close', 'Stop'])
  useStore.setState({ devices })
})

test('a fan is only sent to a speed that it has', async () => {
  const fan = { id: 'fan', name: 'Ceiling fan', kind: 'fan', adapter: 'test', online: true, lastSeen: null, state: { speed: 66 }, capabilities: [{ id: 'speed', type: 'number', unit: '%', writable: true, min: 0, max: 100, step: 33.3333333 }] } as never
  await open('/automations')
  const { devices } = useStore.getState()
  onTestFinished(() => useStore.setState({ devices }))
  useStore.setState({ devices: { fan } })
  await button('New automation').click()
  await button('Control').click()
  await select('What', 'Ceiling fan')
  await field(/^Value/).fill('20')
  await userEvent.tab()
  await expect.element(field(/^Value/)).toHaveValue('33.33')
  // Whole degrees of Fahrenheit, although the limits come rounded.
  const warm = { ...(fan as Device), id: 'warm', name: 'Heating', kind: 'thermostat', state: { target_temperature: 20 }, capabilities: [{ id: 'target_temperature', type: 'number', unit: '°C', writable: true, min: 7.2, max: 35, step: 5 / 9 }] } as Device
  useStore.setState({ devices: { fan, warm } })
  await select('What', 'Heating')
  await field(/^Value/).fill('21')
  await userEvent.tab()
  await expect.element(field(/^Value/)).toHaveValue('21.11')
  // 60 °F, which the device calls 15.6 °C: 15.56 would be too little for it.
  useStore.setState({ devices: { fan, warm: { ...warm, capabilities: [{ ...warm.capabilities[0]!, min: 15.6 }] } } })
  await field(/^Value/).fill('10')
  await userEvent.tab()
  await expect.element(field(/^Value/)).toHaveValue('15.6')
  useStore.setState({ devices: { fan } })
  // What it is compared with may lie in between.
  await button('Device').first().click()
  await field(/^Value/).first().fill('20')
  await userEvent.tab()
  await expect.element(field(/^Value/).first()).toHaveValue('20')
})

test('a time is told in the unit of those it is sent to', async () => {
  const { home } = await hub(), rooms = home!.home!.levels[0]!.rooms.slice(0, 2)
  const rain = (id: string, unit?: string) => ({ id, name: id, kind: 'sprinkler', adapter: 'test', online: true, lastSeen: null, state: {}, capabilities: [{ id: 'duration', name: 'Duration', type: 'number', writable: true, min: 0, max: 60, ...(unit && { unit }) }] }) as never
  const target = { scope: 'room' as const, id: rooms[1]!.id, kind: 'sprinkler' as const }
  await post('/automations', { id: 'rain', name: 'Rain', enabled: true, triggers: [], conditions: [], all: true, actions: [{ type: 'command', target, cap: 'duration', value: 30 }] })
  await open('/automations')
  const was = useStore.getState(), spot = was.home!.levels[0]!.placements[0]!
  onTestFinished(async () => { useStore.setState({ home: was.home, devices: was.devices }); await del('/automations/rain') })
  const at = (deviceId: string, room: number) => ({ ...spot, id: deviceId, deviceId, kind: 'sprinkler' as const, roomId: rooms[room]!.id })
  const levels = was.home!.levels.map((l, i) => (i ? l : { ...l, placements: [at('a', 0), at('b', 1), at('c', 1)] }))
  useStore.setState({ home: { ...was.home!, levels }, devices: { a: rain('a', 's'), b: rain('b'), c: rain('c', 'min') } })
  await expect.element(page.getByText(/duration 30 min/i)).toBeVisible()
  // One of them has not said what it counts in, and the others do not agree.
  useStore.setState({ devices: { a: rain('a'), b: rain('b', 's'), c: rain('c', 'min') } })
  await button('New automation').click()
  await button('Control').click()
  const offered = () => [...(page.getByRole('combobox', { name: 'What' }).elements()[0] as HTMLSelectElement).options].map((o) => o.text)
  await expect.poll(() => offered().map((o) => o.slice(0, 1)).join('')).toBe('abc')
})

test('the first command is one that a device here can take', async () => {
  const { devices } = useStore.getState(), only = (...kinds: string[]) => useStore.setState({ devices: Object.fromEntries(Object.entries(devices).filter(([, d]) => kinds.includes(d.kind))) })
  await open('/automations')
  only('lock')
  await button('New automation').click()
  await button('Control').click()
  await expect.poll(() => (dialog().getByLabelText('What').element() as HTMLSelectElement).selectedOptions[0]!.text).toBe(Object.values(devices).find((d) => d.kind === 'lock')!.name)
  await dialog().getByRole('button', { name: 'Close' }).click()
  only('contact')
  await button('New automation').click()
  await expect.element(button('Control')).not.toBeInTheDocument()
  useStore.setState({ devices })
})

test('a rule runs at a tap, rests, and tells when it has run', async () => {
  await post('/automations', { id: '', name: 'Lamp', enabled: true, conditions: [], all: true, triggers: [{ type: 'time', at: '04:00', days: [1, 2] }], actions: [{ type: 'command', target: { scope: 'device', id: (await hub()).devices.find((d) => d.name === 'Light, Office')!.id }, cap: 'on', value: true }] } satisfies Automation)
  for (const name of ['Two', 'Three', 'Four']) await post('/automations', { id: '', name, enabled: true, conditions: [], all: true, triggers: [], actions: [{ type: 'delay', sec: 60 }] } satisfies Automation)
  await open('/automations')
  await field('Find an automation').fill('zeppelin')
  await expect.element(page.getByText('Nothing found')).toBeVisible()
  await field('Find an automation').fill('lamp 04:00')
  await expect.element(page.getByText('04:00 (Mon, Tue) → Light, Office: on')).toBeVisible()
  await page.getByRole('listitem').filter({ hasText: '04:00' }).getByRole('button', { name: 'Run now' }).click()
  await expect.element(page.getByText('Done: Lamp')).toBeVisible()
  await expect.poll(async () => (await hub()).devices.find((d) => d.name === 'Light, Office')!.state.on).toBe(true)
  await page.getByRole('switch', { name: 'Lamp: enabled' }).click()
  await expect.poll(async () => (await rule('Lamp'))?.enabled).toBe(false)
  await open('/automations')
  // Without a trigger it is only run by hand, but it has to be switched on again for that.
  const two = (await rule('Two'))!
  await post('/automations', { ...two, enabled: false, base: two })
  await page.getByRole('switch', { name: 'Two: enabled' }).click()
  await expect.element(page.getByRole('switch', { name: 'Two: enabled' })).not.toBeInTheDocument()
  expect((await rule('Two'))?.enabled).toBe(true)
  await expect.element(page.getByRole('listitem').filter({ hasText: /\d\d:\d\d\s*Lamp$/ })).toBeVisible()
})

test('days are chosen one by one, and all of them are every day', async () => {
  await open('/automations')
  await button(/^Lamp/).click()
  await button('Mon').click()
  await button('Sat').click()
  await button('Save').click()
  await expect.poll(async () => (await rule('Lamp'))?.triggers).toEqual([{ type: 'time', at: '04:00', days: [2, 6] }])
  await button(/^Lamp/).click()
  for (const day of ['Mon', 'Wed', 'Thu', 'Fri', 'Sun']) await page.getByRole('group', { name: 'Days' }).getByRole('button', { name: day }).click()
  await button('Save').click()
  await expect.poll(async () => (await rule('Lamp'))?.triggers).toEqual([{ type: 'time', at: '04:00', days: [] }])
})

test('what somebody else has changed meanwhile is not written over', async () => {
  await open('/automations')
  await button(/^Lamp/).click()
  await field('Name').fill('My lamp')
  const theirs = (await rule('Lamp'))!
  await post('/automations', { ...theirs, name: 'Their lamp', base: theirs })
  await button('Save').click()
  await expect.poll(() => document.querySelector('.toasts')!.textContent).not.toBe('')
  expect((await hub()).automations.map((a) => a.name)).toContain('Their lamp')
  expect(await rule('My lamp')).toBeUndefined()
  await dialog().getByRole('button', { name: 'Close' }).click()

  await button(/^Their lamp/).click()
  await dialog().getByRole('button', { name: 'Remove this step' }).first().click()
  await dialog().getByRole('button', { name: 'Delete' }).click()
  await expect.element(page.getByText('“Their lamp” will be deleted.')).toBeVisible()
  await dialog().getByRole('button', { name: 'Delete' }).click()
  await expect.poll(() => rule('Their lamp')).toBeUndefined()
})

test('examples are made of the devices that are here, also of a sensor that knows presence instead of movement', async () => {
  const { id } = await deviceAt('motion')
  await open('/automations')
  useStore.setState((s) => ({ devices: { ...s.devices, [id]: { ...s.devices[id]!, capabilities: s.devices[id]!.capabilities.map((c) => (c.id === 'motion' ? { ...c, id: 'occupancy' } : c)) } } }))
  // They are offered while there are only a few rules.
  useStore.setState({ automations: [] })
  await button(/^Light on movement/).click()
  await button('Save').click()
  await expect.poll(async () => (await rule('Light on movement'))?.triggers).toMatchObject([{ deviceId: id, cap: 'occupancy', value: true }])
  expect((await rule('Light on movement'))!.conditions).toMatchObject([{ type: useStore.getState().settings?.location ? 'dark' : 'time' }])
  // Without a place nobody knows when it gets dark, so the clock tells.
  const { settings } = useStore.getState()
  useStore.setState({ automations: [], settings: { ...settings!, location: null } })
  await button(/^Light on movement/).click()
  await field('Name').fill('Light by the clock')
  await button('Save').click()
  await expect.poll(async () => (await rule('Light by the clock'))?.conditions).toMatchObject([{ type: 'time', from: '20:00', to: '07:00' }])
  useStore.setState({ settings })
  for (const name of ['Lights off when all leave', 'Warn about an open door at night', 'Charge the car from the sun']) {
    useStore.setState({ automations: [] })
    await button(new RegExp('^' + name)).click()
    await button('Save').click()
    await expect.poll(() => rule(name)).toBeDefined()
  }
  // Panels that only count what they have made cannot start anything.
  const { devices } = useStore.getState(), none = Object.values(devices).filter((d) => d.kind !== 'meter')
  for (const cap of ['energy', 'power']) {
    useStore.setState({ automations: [], devices: Object.fromEntries(none.map((d) => [d.id, d.kind === 'solar' ? { ...d, capabilities: [{ id: cap, type: 'number' }] } : d])) })
    if (cap === 'power') await expect.element(button(/^Charge the car from the sun/)).toBeVisible()
    else await expect.element(button(/^Charge the car from the sun/)).not.toBeInTheDocument()
  }
  useStore.setState({ devices })
  // What goes out may be from a battery: then the inverter has to agree, and only one of them can.
  const twin = none.find((d) => d.kind === 'solar')!, all = useStore.getState().devices
  for (const [kinds, conditions] of [[[], 2], [['battery'], 0]] as const) {
    useStore.setState({ automations: [], devices: Object.fromEntries(Object.entries(all).filter(([, d]) => !(kinds as readonly string[]).includes(d.kind))) })
    await button(/^Charge the car from the sun/).click()
    await field('Name').fill(`Sun ${conditions}`)
    await button('Save').click()
    await expect.poll(async () => (await rule(`Sun ${conditions}`))?.conditions).toHaveLength(conditions)
  }
  for (const second of [twin, all[(await deviceAt('battery')).id]!, all[(await deviceAt('meter')).id]!]) {
    useStore.setState({ automations: [], devices: { ...all, second: { ...second, id: 'second' } } })
    await expect.element(button(/^Charge the car from the sun/)).not.toBeInTheDocument()
  }
  useStore.setState({ devices })
  // A main meter knows whether there is anything left for the car.
  expect(await rule('Charge the car from the sun')).toMatchObject({ triggers: [{ deviceId: (await deviceAt('meter')).id, op: '<', value: -1500 }] })
})

test('a rule that needs the sun asks for the place right there', async () => {
  await put('/settings', { location: null })
  await expect.poll(() => useStore.getState().settings?.location).toBeNull()
  await open('/automations')
  await button('New automation').click()
  await button('Sun').click()
  await expect.element(page.getByText(/^To know when the sun rises and sets/)).toBeVisible()
  await expect.element(field('Town or city')).toBeVisible()
  expect(((await hub()).settings as Settings).location).toBeNull()
})
