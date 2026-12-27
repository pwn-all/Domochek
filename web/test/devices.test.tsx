import { beforeAll, expect, test } from 'vitest'
import { commands, page, userEvent } from 'vitest/browser'
import type { Action } from '../src/lib/api'
import { useStore } from '../src/lib/store'
import { button, demo, deviceAt, dialog, hub, instead, open } from './app'

beforeAll(demo)
/** Opens the panel of the device of this name from the list. */
async function device(name: string) {
  await open('/devices')
  await page.getByLabelText('Find a device').fill(name)
  // The one of this very name first: "Light, Office" begins with "Light" too.
  const list = page.getByRole('button', { name: new RegExp('^' + name) })
  await expect.element(list.first()).toBeVisible()
  const i = list.elements().findIndex((e) => e.querySelector('b')?.textContent === name)
  await list.nth(Math.max(0, i)).click()
  await expect.element(page.getByRole('heading', { name: new RegExp('^' + name), level: 2 }).last()).toBeVisible()
}
const known = (kind: string, cap: string) => expect.poll(async () => (await deviceAt(kind)).state[cap])

test('a light is found by its room, switched and dimmed', async () => {
  await open('/devices')
  await page.getByLabelText('Find a device').fill('office light')
  await expect.poll(() => document.querySelectorAll('.device-tile').length).toBe(1)
  const { id, state } = (await hub()).devices.find((d) => d.name === 'Light, Office')!, flip = page.getByRole('switch', { name: 'Light, Office: on or off' })
  await flip.click()
  await known(id, 'on').toBe(!state.on)
  if (state.on) await flip.click()
  await button(/^Light, Office/).click()
  await page.getByLabelText('Brightness').click({ position: { x: 2, y: 5 } })
  await known(id, 'brightness').toBeLessThan(10)
  await userEvent.keyboard('{ArrowRight}{ArrowRight}')
  await known(id, 'brightness').toBeGreaterThan(2)
  await page.getByLabelText('Colour', { exact: true }).fill('#ff0000')
  await known(id, 'color').toBe('#ff0000')
  await button(/Turn off/).click()
  await known(id, 'on').toBe(false)
  await page.getByLabelText('Find a device').fill('zeppelin')
  await expect.element(page.getByText('Nothing matches “zeppelin”')).toBeVisible()
})

test('a temperature is set with the buttons, the keys and the finger', async () => {
  await device('Thermostat')
  await expect.element(page.getByText(/^Temperature \d/).first()).toBeVisible()
  await button('More').click()
  await known('thermostat', 'target_temperature').toBe(22)
  await button('Less').click()
  const dial = page.getByRole('slider', { name: 'Target' })
  await dial.click({ position: { x: dial.element().getBoundingClientRect().width / 2, y: 10 } })
  // Straight up is the middle of the scale.
  await known('thermostat', 'target_temperature').toBe(17.5)
  await userEvent.keyboard('{ArrowUp}{ArrowUp}{ArrowDown}')
  await known('thermostat', 'target_temperature').toBe(18)
  // A finger that rests on it and then scrolls the page has set nothing.
  const box = dial.element().getBoundingClientRect(), touch = (type: string) => dial.element().dispatchEvent(new PointerEvent(type, { bubbles: true, pointerId: 1, clientX: box.right - 10, clientY: box.bottom - 10 }))
  const hold = (dial.element() as SVGElement).setPointerCapture
  ;(dial.element() as SVGElement).setPointerCapture = () => {}
  touch('pointerdown')
  await expect.poll(() => dial.element().getAttribute('aria-valuenow')).not.toBe('18')
  await new Promise((r) => setTimeout(r, 700))
  touch('pointercancel')
  await expect.poll(() => dial.element().getAttribute('aria-valuenow')).toBe('18')
  expect((await deviceAt('thermostat')).state.target_temperature).toBe(18)
  // Nor does it take back what was pressed just before.
  await button('More').click()
  touch('pointerdown')
  touch('pointercancel')
  ;(dial.element() as SVGElement).setPointerCapture = hold
  await known('thermostat', 'target_temperature').toBe(18.5)
  await page.getByRole('radio', { name: 'Off' }).click()
  await known('thermostat', 'mode').toBe('off')

  // Nobody has said yet what it is set to.
  const { id } = await deviceAt('thermostat')
  useStore.setState((s) => { const { target_temperature: _, ...state } = s.devices[id]!.state; return { devices: { ...s.devices, [id]: { ...s.devices[id]!, state } } } })
  await expect.element(dial).toHaveAttribute('aria-valuetext', '—')
  await button('More').click()
  await known('thermostat', 'target_temperature').toBe(20)
})

test('a lock is opened, and its history says so', async () => {
  await device('Smart lock')
  // It is shut until it says itself that it is not.
  const { id } = await deviceAt('lock')
  let refuse = () => {}
  instead(`/devices/${id}/command`, () => new Promise<Response>((r) => { refuse = () => r(Response.json({ error: 'stuck' }, { status: 502 })) }))
  await button('Unlock').click()
  await expect.element(button('Unlocking…')).toBeDisabled()
  expect(useStore.getState().devices[id]!.state.lock).toBe(true)
  refuse()
  await expect.element(button('Unlock')).toBeEnabled()
  // While it turns it is neither locked nor unlocked, and that is not the end of it.
  let turned = () => {}
  instead(`/devices/${id}/command`, () => new Promise<undefined>((r) => { turned = () => r(undefined) }))
  await button('Unlock').click()
  const say = (lock: boolean | null) => useStore.setState((s) => ({ devices: { ...s.devices, [id]: { ...s.devices[id]!, state: { ...s.devices[id]!.state, lock } } } }))
  say(null)
  await expect.element(button('Unlocking…')).toBeDisabled()
  say(true)
  turned()
  instead(`/devices/${id}/command`, () => undefined)
  await known('lock', 'lock').toBe(false)
  await button(/^Lock Unlocked|^Lock\s*Unlocked/).click()
  await expect.poll(() => document.querySelector('ol.log')?.textContent).toContain('Unlocked')
  // Over several days with the date, written as in the language of the page and not of the browser.
  await page.getByRole('radio', { name: '7 days' }).click()
  await expect.poll(() => document.querySelector('ol.log time')?.textContent).toMatch(/^\d\d\/\d\d, \d\d:\d\d$/)
  // What happens while it is open is written there as well.
  const lines = document.querySelectorAll('ol.log li').length
  await button('Lock').click()
  await expect.poll(() => document.querySelectorAll('ol.log li').length).toBeGreaterThan(lines)
  const more = document.querySelectorAll('ol.log li').length
  await button('Unlock').click()
  await known('lock', 'lock').toBe(false)
  // Also when it is again as it was when somebody began to look.
  await expect.poll(() => document.querySelectorAll('ol.log li').length).toBeGreaterThan(more)
  // What could not be asked for does not pass for the last day.
  instead(`/devices/${(await deviceAt('lock')).id}/history`, () => new Response('{}', { status: 500 }))
  await page.getByRole('radio', { name: '24 hours' }).click()
  await new Promise((r) => setTimeout(r, 300))
  expect(document.querySelector('ol.log time')?.textContent).toMatch(/^\d\d\/\d\d, /)
  await button('Lock').click()
  await known('lock', 'lock').toBe(true)
})

test('the readings of a sensor become a chart, and a table for whoever wants the numbers', async () => {
  await device('Climate sensor, Kitchen')
  await button(/^Humidity/).click()
  await expect.element(page.getByRole('img', { name: 'Climate sensor, Kitchen: Humidity' })).toBeVisible()
  await page.getByRole('radio', { name: '7 days' }).click()
  const chart = page.getByRole('img', { name: 'Climate sensor, Kitchen: Humidity' })
  await chart.hover()
  await expect.poll(() => document.querySelector('.tip')?.textContent).toMatch(/\d+%/)
  await chart.click()
  const at = document.querySelector('.tip-title')!.textContent
  await userEvent.keyboard('{ArrowLeft}')
  await expect.poll(() => document.querySelector('.tip-title')!.textContent).not.toBe(at)
  await button('Show as table').click()
  await expect.element(page.getByRole('columnheader', { name: 'Humidity' })).toBeVisible()
  expect(document.querySelectorAll('tbody tr').length).toBeGreaterThan(20)
})

test('a meter gets a price, and what it has counted gets its cost', async () => {
  await device('Water meter')
  await button('Device settings').click()
  await dialog().getByLabelText('Name').fill('Cold water')
  await dialog().getByLabelText(/^Price per m³/).fill('20')
  await dialog().getByRole('button', { name: 'Save' }).click()
  await expect.poll(async () => (await deviceAt('water_meter')).name).toBe('Cold water')
  expect((await deviceAt('water_meter')).price).toBe(20)
  await expect.element(page.getByRole('term').filter({ hasText: '30 days' })).toBeVisible()
  await expect.poll(() => document.querySelector('.tiles.two')?.textContent).toMatch(/€\d/)
})

test('another type is chosen from a list with a search, and the plan follows', async () => {
  await device('Smart plug, Office')
  const { id } = (await hub()).devices.find((d) => d.name === 'Smart plug, Office')!
  await button('Device settings').click()
  await dialog().getByRole('button', { name: /^Type/ }).click()
  await dialog().getByRole('searchbox').fill('speaker')
  await userEvent.keyboard('{Enter}')
  await page.getByRole('button', { name: 'Save' }).click()
  await expect.poll(async () => (await deviceAt(id)).kind).toBe('media')
  await expect.poll(async () => (await hub()).home.home!.levels.flatMap((l) => l.placements).find((p) => p.deviceId === id)?.kind).toBe('media')
})

const speaksTo = (actions: Action[], id: string) => actions.some((x) => x.type === 'command' && x.target.scope === 'device' && x.target.id === id)
test('a virtual valve is replaced by another one, and the shows go on with it', async () => {
  const { id } = await deviceAt('valve'), before = (await hub()).automations.filter((a) => speaksTo(a.actions, id)).map((a) => a.id)
  expect(before.sort()).toEqual(['alarm-show', 'device-show', 'leak-stop'])
  await device('Water valve')
  await button('Replace device').click()
  await button(/^Virtual device/).click()
  await button('Water valve Virtual device').click()
  await expect.element(page.getByText('The name, the place, the automations and the history stay.')).toBeVisible()
  await button('Replace').click()
  await expect.element(page.getByText('Water valve, Garage: the new device is connected')).toBeVisible()
  const left = await hub()
  expect(left.automations.filter((a) => speaksTo(a.actions, id)).map((a) => a.id).sort()).toEqual(before)
  expect(left.devices.find((d) => d.id === id)?.name).toBe('Water valve, Garage')
})

test('a real wallbox takes the place of the virtual one, first of all by its address', async () => {
  const address = await commands.wallbox()
  await device('EV charger')
  const { id } = await deviceAt('ev_charger')
  await button('Replace device').click()
  await page.getByLabelText(/^Find a brand/).fill('go-e')
  await button(/^go-e/).click()
  // Nothing of the kind announces itself here.
  await button('Enter the address').click()
  await page.getByLabelText('IP address or hostname').fill('127.0.0.1:1')
  await button('Connect').click()
  await expect.element(page.getByRole('status').getByText(/does not answer|did not answer|no answer/i)).toBeVisible()
  await page.getByLabelText('IP address or hostname').fill(address)
  await button('Connect').click()
  // A single device behind the address needs no choosing.
  await expect.element(page.getByText(/The history of the virtual device was made up/)).toBeVisible()
  await button('Replace').click()
  await expect.poll(async () => (await deviceAt(id)).adapter).toBe('goe')
  // No show speaks to a real one.
  await expect.poll(async () => (await hub()).automations.filter((a) => speaksTo(a.actions, id))).toEqual([])
  await expect.element(page.getByText('Current limit')).toBeVisible()
  await button(/Turn on/).click()
  await known(id, 'on').toBe(true)
})

test('a setting that can only be read is shown and not offered', async () => {
  const { id } = await deviceAt('washer')
  await open('/?visit=' + id)
  await expect.element(button('Take off the plan')).toBeVisible()
  const { devices } = useStore.getState(), d = devices[id]!
  useStore.setState({ devices: { ...devices, [id]: { ...d, state: { ...d.state, child_lock: true }, capabilities: [...d.capabilities.filter((c) => !c.setting), { id: 'child_lock', type: 'bool', setting: true, writable: false }] } } })
  await page.getByText('Fine tuning').click()
  await expect.poll(() => document.querySelector('.fine .row')?.textContent).toMatch(/^Child lock(On|Yes)$/)
  expect(document.querySelectorAll('.fine :is(button, input)').length).toBe(0)
  useStore.setState({ devices })
})

test('a device leaves the plan, comes back to another place and is removed for good', async () => {
  const placed = async (id: string) => (await hub()).home.home!.levels.flatMap((l) => l.placements).some((p) => p.deviceId === id)
  const { id } = await deviceAt('feeder')
  await open('/?visit=' + id)
  await button('Take off the plan').click()
  await expect.poll(() => placed(id)).toBe(false)
  await device('Pet feeder')
  await button('Put on the plan').click()
  await expect.element(page.getByText(/^Tap a wall/)).toBeVisible()
  await open('/devices')
  await page.getByLabelText('Find a device').fill('feeder')
  await expect.element(page.getByRole('heading', { name: 'Not on the plan' })).toBeVisible()
  await button(/^Pet feeder/).click()
  await button('Device settings').click()
  await dialog().getByRole('button', { name: 'Remove device' }).click()
  await expect.element(page.getByText('“Pet feeder, Kitchen” and its history will be deleted from the hub.')).toBeVisible()
  await dialog().getByRole('button', { name: 'Remove device' }).click()
  await expect.poll(async () => (await hub()).devices.some((d) => d.id === id)).toBe(false)

  // From its place on the plan it goes together with that place, and a page that has it open does not stay empty.
  const lock = (await deviceAt('lock')).id
  await device('Smart lock')
  await button('Device settings').click()
  await dialog().getByRole('button', { name: 'Remove device' }).click()
  await dialog().getByRole('button', { name: 'Remove device' }).click()
  await expect.poll(() => placed(lock)).toBe(false)
})

test('the menu of the other mouse button turns no thermostat', async () => {
  const { name, id } = await deviceAt('thermostat'), sent: unknown[] = []
  await device(name)
  instead(`/devices/${id}/command`, (body) => { sent.push(body); return { ok: true } })
  const dial = document.querySelector('.dial svg')!, { left, bottom } = dial.getBoundingClientRect()
  dial.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 2, pointerId: 1, clientX: left + 4, clientY: bottom - 8 }))
  await new Promise((r) => setTimeout(r, 400))
  expect(sent).toEqual([])
})

test('a card for one kind lists that kind only', async () => {
  const kinds = (kind: string) => Object.values(useStore.getState().devices).filter((d) => d.kind === kind).map((d) => d.name).sort()
  await open('/devices?kind=leak')
  const shown = () => [...document.querySelectorAll('.device-tile b')].map((b) => b.textContent!).sort()
  await expect.poll(shown).toEqual(kinds('leak'))
  expect(kinds('gas_leak').length).toBeGreaterThan(0)
  await page.getByRole('link', { name: 'Devices' }).first().click()
  await expect.poll(() => shown().length).toBe(Object.keys(useStore.getState().devices).length)
})

test('a blind that takes only “open” and “closed” can be sent both ways before it has said anything', async () => {
  const { id, name } = await deviceAt('cover'), sent: unknown[] = []
  await device(name)
  useStore.setState((s) => ({ devices: { ...s.devices, [id]: { ...s.devices[id]!, state: {}, capabilities: [{ id: 'position', type: 'number', unit: '%', min: 0, max: 100, step: 100, writable: true }] } } }))
  instead(`/devices/${id}/command`, (body) => { sent.push(JSON.parse(body!).value); return { ok: true } })
  const ways = page.getByRole('group', { name: 'Position' })
  await ways.getByRole('button', { name: 'Close' }).click()
  await ways.getByRole('button', { name: 'Open' }).click()
  await expect.poll(() => sent).toEqual([0, 100])
})

test('a blind that has not said where it is can be sent both ways, and each of two is named', async () => {
  const { id, name } = await deviceAt('cover'), sent: unknown[] = [], way = (id: string) => ({ id, type: 'number' as const, unit: '%', min: 0, max: 100, step: 1, writable: true })
  await device(name)
  useStore.setState((s) => ({ devices: { ...s.devices, [id]: { ...s.devices[id]!, state: {}, capabilities: [way('position'), way('position_2')] } } }))
  instead(`/devices/${id}/command`, (body) => { sent.push(JSON.parse(body!)); return { ok: true } })
  await expect.poll(() => [...document.querySelectorAll('.run-row')].map((r) => r.previousElementSibling?.textContent)).toEqual(['Position', 'Position 2'])
  await page.getByRole('group', { name: 'Position 2' }).getByRole('button', { name: 'Close' }).click()
  await page.getByRole('group', { name: 'Position', exact: true }).getByRole('button', { name: 'Open' }).click()
  await expect.poll(() => sent).toEqual([{ capability: 'position_2', value: 0 }, { capability: 'position', value: 100 }])
})

test('a slider that nobody knows the place of says so, and takes also the place it shows', async () => {
  const { id, name } = await deviceAt('light'), sent: unknown[] = []
  await device(name)
  instead(`/devices/${id}/command`, (body) => { sent.push(JSON.parse(body!).value); return { ok: true } })
  useStore.setState((s) => ({ devices: { ...s.devices, [id]: { ...s.devices[id]!, state: { on: true } } } }))
  const knob = page.getByLabelText('Brightness').element() as HTMLInputElement
  await expect.poll(() => knob.closest('label')!.querySelector('output')!.textContent).toBe('—')
  for (const end of ['pointercancel', 'pointerup']) {
    knob.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }))
    knob.dispatchEvent(new PointerEvent(end, { bubbles: true }))
  }
  await expect.poll(() => sent).toEqual([Number(knob.min)])
})

test('the last step of a slider goes to the end of the device, and a button without a name says what it does', async () => {
  const { id, name } = await deviceAt('light'), sent: unknown[] = []
  await device(name)
  instead(`/devices/${id}/command`, (body) => { sent.push(JSON.parse(body!).value); return { ok: true } })
  const lamp = useStore.getState().devices[id]!
  const capabilities = [{ id: 'color_temp', type: 'number', unit: 'K', writable: true, min: 2000, max: 6536 }, { id: 'action', type: 'action', writable: true, options: ['press'] }] as never
  useStore.setState((s) => ({ devices: { ...s.devices, [id]: { ...s.devices[id]!, capabilities, state: { color_temp: 3000 } } } }))
  await button('Press').click()
  const knob = page.getByRole('slider').first().element() as HTMLInputElement
  knob.focus()
  await userEvent.keyboard('{End}')
  await expect.poll(() => sent).toEqual(['press', 6536])
  useStore.setState((s) => ({ devices: { ...s.devices, [id]: lamp } }))
})

test('a knob stays under the finger, and an order goes out once', async () => {
  const { id } = await deviceAt('light'), { name } = await deviceAt(id), sent: unknown[] = []
  await device(name)
  await expect.element(page.getByLabelText('Brightness')).toBeVisible()
  // The lamp says something else all the time.
  instead(`/devices/${id}/command`, (body) => { sent.push(JSON.parse(body!).value); return { ok: true } })
  const knob = page.getByLabelText('Brightness').element() as HTMLInputElement
  const to = (v: number) => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(knob, String(v))
    knob.dispatchEvent(new Event('input', { bubbles: true }))
  }
  knob.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }))
  to(37)
  await expect.poll(() => sent).toEqual([37])
  const says = (brightness: number) => useStore.setState((s) => ({ devices: { ...s.devices, [id]: { ...s.devices[id]!, state: { ...s.devices[id]!.state, brightness } } } }))
  says(80)
  await expect.element(page.getByLabelText('Brightness')).toHaveValue('37')
  knob.dispatchEvent(new PointerEvent('pointerup', { bubbles: true }))
  // Let go it shows what the lamp says again.
  says(64)
  await expect.element(page.getByLabelText('Brightness')).toHaveValue('64')
  knob.dispatchEvent(new FocusEvent('focusout', { bubbles: true }))
  expect(sent).toEqual([37])
})

test('selecting text past the edge of a dialog leaves it open, a click beside it closes it', async () => {
  await device((await deviceAt('light')).name)
  await button('Device settings').click()
  const box = document.querySelector<HTMLDialogElement>('dialog[open]')!, down = (at: Element) => at.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }))
  down(box.querySelector('input')!)
  box.click()
  await expect.element(dialog()).toBeVisible()
  down(box)
  box.click()
  await expect.element(dialog()).not.toBeInTheDocument()
})

test('a text the device refuses does not stay in its field', async () => {
  await device('Climate sensor, Kitchen')
  const { id } = (await hub()).devices.find((d) => d.name === 'Climate sensor, Kitchen')!
  instead(`/devices/${id}/command`, () => Response.json({ error: 'no' }, { status: 502 }))
  useStore.setState((s) => ({ devices: { ...s.devices, [id]: { ...s.devices[id]!, state: { ...s.devices[id]!.state, label: 'Kitchen' }, capabilities: [...s.devices[id]!.capabilities, { id: 'label', type: 'text', name: 'Label', writable: true }] } } }))
  const field = page.getByRole('textbox', { name: 'Label' })
  await field.fill('Pantry')
  await userEvent.keyboard('{Tab}')
  await expect.element(field).toHaveValue('Kitchen')
  // Whoever has only looked into it writes nothing.
  await field.click()
  useStore.setState((s) => ({ devices: { ...s.devices, [id]: { ...s.devices[id]!, state: { ...s.devices[id]!.state, label: 'Hall' } } } }))
  await expect.element(field).toHaveValue('Hall')
})
