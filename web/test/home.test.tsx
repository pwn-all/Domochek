import { beforeAll, beforeEach, expect, onTestFinished, test } from 'vitest'
import { page, userEvent } from 'vitest/browser'
import { post, put } from '../src/lib/api'
import { useChat } from '../src/lib/chat'
import { go } from '../src/lib/router'
import { useStore } from '../src/lib/store'
import type { Home, Level } from '../src/lib/types'
import { button, demo, deviceAt, dialog, hub, instead, open } from './app'
import { drag } from './draw'

beforeAll(demo)
beforeEach(() => page.viewport(1470, 830))

const cards = () => [...document.querySelectorAll<HTMLElement>('[data-widget]')].map((x) => x.dataset.widget!)
const widgets = () => page.getByRole('region', { name: 'Widgets' })

test('cards are added, moved and removed, and the hub keeps them for this person', { timeout: 60_000 }, async () => {
  await open('/')
  await expect.element(widgets()).toBeVisible()
  const before = cards()
  await button('Add a widget').click()
  await dialog().getByLabelText('Find a widget').fill('zeppelin')
  await expect.element(dialog().getByText('Nothing like that, or it is already added')).toBeVisible()
  await dialog().getByLabelText('Find a widget').fill('oven')
  await dialog().getByRole('button', { name: /^Oven/ }).click()
  await dialog().getByLabelText('Find a widget').fill('')
  await dialog().getByRole('button', { name: 'Locks' }).click()
  await dialog().getByRole('button', { name: 'Close' }).click()
  const oven = 'device:' + (await deviceAt('stove')).id
  await expect.poll(async () => (await hub()).widgets).toEqual([...before, oven, 'group:lock'])

  await button('Change').click()
  expect(getComputedStyle(document.querySelector('.widget-grid')!).gridAutoFlow, 'what is seen first comes first').toBe('row')
  await button('Remove Locks').click()
  const grab = page.getByRole('button', { name: /^Move Oven/ })
  grab.element().focus()
  await userEvent.keyboard('{ArrowLeft}')
  await expect.poll(async () => (await hub()).widgets?.indexOf(oven)).toBe(before.length - 1)
  // The same with the pointer, onto the first card.
  await grab.dropTo(page.elementLocator(document.querySelector<HTMLElement>(`[data-widget="${before[1]}"]`)!))
  await expect.poll(async () => (await hub()).widgets?.indexOf(oven)).toBeLessThan(before.length - 1)
  // Quickly over one card to the next: it goes where it is let go.
  await new Promise((r) => setTimeout(r, 1000))
  const middle = (el: Element) => { const r = el.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2, w: r.width } }
  const row = [...document.querySelectorAll<HTMLElement>('[data-widget]')], at = row.map(middle)
  const first = at.findIndex((a, i) => [1, 2].every((k) => at[i + k] && Math.abs(at[i + k]!.y - a.y) < 2 && Math.abs(at[i + k]!.w - a.w) < 2))
  expect(first).toBeGreaterThan(-1)
  const [carried, , last] = row.slice(first).map((c) => c.dataset.widget!), ids = (await hub()).widgets!, to = ids.indexOf(last!)
  row[first]!.scrollIntoView({ block: 'center', behavior: 'instant' })
  await drag(middle(row[first]!.querySelector('.grab')!), middle(row[first + 2]!))
  await expect.poll(async () => (await hub()).widgets!.indexOf(carried!)).toBe(to)
  await button('Done').click()
  await expect.element(button('Remove Locks')).not.toBeInTheDocument()
  // The card of an automation that rests is away for a while and not for good.
  const show = (await hub()).automations.find((a) => a.id === 'alarm-show')!
  await post('/automations', { ...show, enabled: false, base: show })
  await expect.poll(cards).not.toContain('run:alarm-show')
  await button('Add a widget').click()
  await dialog().getByRole('button', { name: 'Locks' }).click()
  await expect.poll(async () => (await hub()).widgets).toEqual(expect.arrayContaining(['run:alarm-show', 'group:lock']))
  await post('/automations', { ...show, base: { ...show, enabled: false } })
  await expect.poll(cards).toContain('run:alarm-show')
})

test('cards arranged on another screen appear here too', async () => {
  await open('/')
  const was = (await hub()).widgets
  await put('/widgets', ['weather', 'people'])
  await expect.poll(() => useStore.getState().widgets).toEqual(['weather', 'people'])
  await put('/widgets', was ?? [])
})

test('a card switches all lamps, and says who is not answering instead of guessing', async () => {
  await open('/')
  const lamps = async () => (await hub()).devices.filter((d) => d.kind === 'light').map((d) => d.state.on)
  const all = widgets().getByRole('switch', { name: 'Lamps: all on or off' })
  await expect.element(all).toBeVisible()
  if (all.element().getAttribute('aria-checked') === 'false') await all.click()
  await all.click()
  await expect.poll(lamps).not.toContain(true)
  await expect.element(widgets().getByRole('button', { name: /^Lamps: \d, all off/ })).toBeVisible()
  await all.click()
  await expect.poll(lamps).not.toContain(false)

  // A switch for two lamps is off when both are.
  const lamp = await deviceAt('light'), sent: string[] = [], was = useStore.getState().devices
  useStore.setState((s) => ({ devices: { [lamp.id]: { ...s.devices[lamp.id]!, capabilities: [...lamp.capabilities, { id: 'on_2', type: 'bool', writable: true }], state: { ...lamp.state, on: false, on_2: true } } } }))
  instead(`/devices/${lamp.id}/command`, (body) => { sent.push(body!); return { ok: true } })
  await expect.element(all).toBeChecked()
  await all.click()
  await expect.poll(() => sent).toEqual([JSON.stringify({ capability: 'on_2', value: false })])
  await expect.element(all).not.toBeChecked()
  useStore.setState({ devices: was })

  const door = widgets().getByRole('button', { name: /^Doors and windows/ })
  await expect.element(door).toHaveAccessibleName(/all closed$/)
  const { id } = await deviceAt('contact')
  useStore.setState((s) => ({ devices: { ...s.devices, [id]: { ...s.devices[id]!, online: false } } }))
  await expect.element(door).toHaveAccessibleName(/Not responding$/)
})

test('a card tells only what is known now, of every channel', async () => {
  await open('/')
  const was = useStore.getState(), of = (kind: string) => Object.values(was.devices).find((d) => d.kind === kind)!
  const plug = of('plug'), heat = { ...of('thermostat'), online: false }, camera = { ...of('camera'), online: false, state: { motion: true } }, air = Object.values(was.devices).find((d) => 'co2' in d.state)!
  const strip = (state: typeof plug.state) => ({ ...plug, capabilities: ['on', 'on_2'].map((id) => ({ id, type: 'bool' as const, writable: true })), state })
  const show = (d: typeof plug) => useStore.setState({ devices: { [d.id]: d, [heat.id]: heat, [camera.id]: camera, [air.id]: { ...air, capabilities: [...air.capabilities, { id: 'co2_2', type: 'number', unit: 'ppm' }], state: { co2: 650, co2_2: 1900 } } } })
  useStore.setState({ widgets: ['group:plug', 'device:' + heat.id, 'device:' + camera.id, 'air'] })
  for (const [state, says] of [[{ on: true, on_2: false }, '1 on'], [{ on: true, on_2: true }, 'all on'], [{ on: false, on_2: false }, 'all off'], [{}, 'Not responding']] as const) {
    show(strip(state))
    await expect.element(widgets().getByRole('button', { name: new RegExp(`^Sockets: 1, ${says}$`) })).toBeVisible()
  }
  // One that cannot be switched here says nothing of itself: nobody knows that both are off.
  const screens = [true, false].map((writable) => ({ ...plug, id: `tv ${writable}`, kind: 'tv' as const, capabilities: [{ id: 'on', type: 'bool' as const, writable }], state: Object.fromEntries(writable ? [['on', false]] : []) }))
  useStore.setState({ widgets: ['group:tv'], devices: Object.fromEntries(screens.map((d) => [d.id, d])) })
  await expect.element(widgets().getByRole('button', { name: /: 2, Not responding$/ })).toBeVisible()
  const blind = of('cover')
  useStore.setState({ widgets: ['group:cover'] })
  for (const [state, says] of [[{ position: 40 }, '1 open'], [{ position: 0 }, 'all closed'], [{ position: null }, 'Not responding']] as const) {
    useStore.setState({ devices: { [blind.id]: { ...blind, state } } })
    await expect.element(widgets().getByRole('button', { name: new RegExp(`: 1, ${says}$`) })).toBeVisible()
  }
  show(strip({}))
  useStore.setState({ widgets: ['device:' + plug.id] })
  for (const [state, says] of [[{ on: false, on_2: true }, 'On'], [{ on: false, on_2: null }, 'Not responding|—'], [{ on: false, on_2: false }, 'Off']] as const) {
    show(strip(state))
    await expect.poll(() => document.querySelector('.widgets')?.textContent).toMatch(new RegExp(says))
  }
  show(strip({}))
  useStore.setState({ widgets: ['device:' + heat.id, 'device:' + camera.id, 'air'] })
  await expect.element(widgets().getByRole('button', { name: `${heat.name}: Not responding` })).toBeVisible()
  await expect.element(widgets().getByRole('slider')).not.toBeInTheDocument()
  expect(document.querySelector('.w-tag'), 'it saw somebody before it went away').toBeNull()
  await expect.element(widgets().getByRole('button', { name: /^CO₂ in the air: 1,?900 ppm, / })).toBeVisible()
  useStore.setState({ devices: was.devices, widgets: was.widgets })
})

test('everything that can stand beside the house has a card', async () => {
  const { id } = await post<{ id: string }>('/people', { id: '', name: 'Olga', color: 1 })
  await post(`/people/${id}/presence`, { home: true })
  await open('/')
  const list = ['people', 'weather', 'air', 'water', 'gas', 'usage', 'group:camera', 'group:lock', 'group:motion', 'group:climate_sensor', 'group:ac', 'group:gate', 'room:' + (await hub()).home.home!.levels[0]!.rooms[0]!.id, 'device:' + (await deviceAt('weather')).id, 'device:' + (await deviceAt('coffee_machine')).id, 'device:' + (await hub()).devices.find((d) => d.name === 'Camera 1')!.id, 'device:' + (await deviceAt('plug')).id]
  useStore.setState({ widgets: list })
  for (const name of ['At home: Olga', 'Locks: 1, all locked', /^Motion: \d, /, /^Climate: 2, [\d.]+° on average/, /^Gates: \d, /, /^CO₂ in the air: \d+ ppm, /, /^Water today: \d+ L/, /^Outside: /, 'Camera 1', /^Cameras: 3, /])
    await expect.element(widgets().getByRole('button', { name }).first()).toBeVisible()
  await widgets().getByRole('button', { name: /^Coffee machine.*: Start|Coffee machine, Kitchen: start/i }).click()
  await expect.poll(async () => (await deviceAt('coffee_machine')).state.status).toBe('running')
  await widgets().getByRole('button', { name: /^Coffee machine, Kitchen: (?!stop)/i }).first().click()
  await expect.element(page.getByRole('heading', { name: /^Coffee machine/, level: 2 })).toBeVisible()
  await button('Close').click()
  await widgets().getByRole('switch', { name: 'Living room: all on or off' }).click()
  await widgets().getByRole('button', { name: 'Living room', exact: true }).click()
  await expect.element(page.getByRole('heading', { name: 'Living room' })).toBeVisible()
})

test('all at work shows the inside of the house', async () => {
  await open('/')
  useStore.setState({ widgets: ['run:device-show'] })
  await button('Run now: All at work').click()
  await expect.element(button('Lift the floors apart')).toHaveAttribute('aria-pressed', 'true')
  await expect.poll(async () => (await deviceAt('washer')).state.status).toBe('running')
})

test('the view tells about warmth, power and safety', async () => {
  await open('/')
  await page.getByRole('radio', { name: 'Climate' }).click()
  await expect.element(page.getByText(/^Inside \d.* on average/)).toBeVisible()
  await page.getByRole('radio', { name: 'Energy' }).click()
  await expect.element(page.getByText(/^most of it: /)).toBeVisible()
  await page.getByRole('radio', { name: 'Security' }).click()
  await expect.element(page.getByText(/^cameras: 3/)).toBeVisible()
  await page.getByRole('radio', { name: 'House' }).click()
  await page.getByRole('radio', { name: 'First floor' }).click()
  await expect.element(button('Lift the floors apart')).not.toBeInTheDocument()
  await page.getByRole('radio', { name: 'Whole house' }).click()
  await expect.element(button('Lift the floors apart')).toBeVisible()
})

/** Taps the middle of the picture. */
const picture = () => page.getByRole('img', { name: /^3D model/ })
const tapHouse = () => picture().click()

const spots = async () => (await hub()).home.home!.levels.flatMap((l) => l.placements)
const title = () => document.querySelector('.panel h2')?.textContent ?? ''
/** Starts to add a device to the ground floor and taps until something under the finger takes it. */
async function placeInside() {
  await open('/')
  await button('Add a device').click()
  await page.getByRole('radio', { name: 'Inside' }).click()
  await expect.element(page.getByText('Tap a wall, the floor or furniture')).toBeVisible()
  await expect.poll(async () => { if (!title()) await tapHouse(); return title() }, { timeout: 20_000 }).toBe('What is it?')
}
/** Taps the place that has no device yet, as soon as the camera rests, until this is what opens. */
const tapEmpty = (name: string) => {
  let before = ''
  return expect.poll(async () => {
    if (title() === name) return name
    if (title()) await button('Close').click()
    const at = document.querySelector('.mh-marker.is-unbound')?.getBoundingClientRect(), all = picture().element().getBoundingClientRect()
    const now = at && at.x > all.x ? `${Math.round(at.x)} ${Math.round(at.y)}` : ''
    if (now && now === before) await picture().click({ position: { x: at!.x + at!.width / 2 - all.x, y: at!.y + at!.height / 2 - all.y } })
    before = now
    return title()
  }, { timeout: 20_000, interval: 250 }).toBe(name)
}

const change = async (levels: (all: Level[]) => Level[]) => {
  const { rev, home } = (await hub()).home as { rev: number; home: Home }
  await put('/home', { rev, home: { ...home, levels: levels(home.levels) } })
  await expect.poll(() => useStore.getState().rev).toBeGreaterThan(rev)
}
/** A place for a leak sensor in the house, tapped again. Until the test ends there is nothing else in it that a finger could hit. */
async function emptyPlace(also?: () => Promise<void>) {
  const { levels } = (await hub()).home.home!
  await change((all) => all.map((l) => ({ ...l, placements: [], items: [] })))
  onTestFinished(() => change(() => levels))
  await placeInside()
  await also?.()
  await page.getByLabelText('Search types').fill('leak')
  await page.getByRole('listitem').getByRole('button', { name: 'Leak sensor', exact: true }).click()
  await button('Connect later').click()
  await expect.poll(spots).toMatchObject([{ kind: 'leak', deviceId: null }])
  // Wherever that tap has put it, it is moved to the open floor, where no wall hides it.
  const { anchor } = levels.flatMap((l) => l.placements).find((p) => p.kind === 'vacuum')!
  await change((all) => all.map((l) => ({ ...l, placements: l.placements.map((p) => ({ ...p, roomId: null, anchor })) })))
  await open('/')
  await page.getByRole('radio', { name: levels.find((l) => l.placements.some((p) => p.kind === 'vacuum'))!.name }).click()
  await tapEmpty('Leak sensor')
  await button('Connect a device').click()
}

test('a place on the house waits for its device and gets it', { timeout: 60_000 }, async () => {
  await emptyPlace(async () => {
    await page.getByLabelText('Search types').fill('zzz')
    await expect.element(page.getByText(/^No such type/)).toBeVisible()
  })
  await page.getByLabelText(/^Find a brand/).fill('zeppelin')
  await expect.element(page.getByText(/^This brand is not on the list/)).toBeVisible()
  await page.getByLabelText(/^Find a brand/).fill('')
  await button(/^Virtual device/).click()
  await button('Leak sensor Virtual device').click()
  await page.getByLabelText('Name on the hub').fill('Under the sink')
  // A tablet is turned meanwhile.
  await page.viewport(800, 1100)
  await expect.poll(() => document.querySelector('.home[data-split]')).toBeNull()
  await page.viewport(1470, 830)
  await expect.element(page.getByLabelText('Name on the hub')).toHaveValue('Under the sink')
  await button('Connect').click()
  await expect.element(page.getByText('Under the sink · on the plan')).toBeVisible()
  const { id } = (await hub()).devices.find((d) => d.name === 'Under the sink')!
  await expect.poll(spots).toMatchObject([{ deviceId: id }])
  await expect.element(page.getByRole('heading', { name: /^Under the sink/ })).toBeVisible()

  await button('Take off the plan').click()
  await expect.poll(spots).toEqual([])
})

test('what turns out to be a smoke detector hangs where those hang', { timeout: 60_000 }, async () => {
  const { levels } = (await hub()).home.home!
  await change((all) => all.map((l) => ({ ...l, placements: [], items: [] })))
  onTestFinished(() => change(() => levels))
  await placeInside()
  await page.getByRole('listitem').getByRole('button', { name: 'Other device', exact: true }).click()
  await button(/^Virtual device/).click()
  await button('Smoke detector Virtual device').click()
  await button('Connect').click()
  await expect.poll(spots).toMatchObject([{ kind: 'smoke' }])
  const { deviceId, anchor: { height } } = (await spots())[0]!
  expect(height).toBeGreaterThan(1.5)
  // So it does when the dot was on the plan before, and the device is one that is there already.
  const at = levels.find((l) => l.placements.some((p) => p.kind === 'vacuum'))!, { anchor } = at.placements.find((p) => p.kind === 'vacuum')!
  await change((all) => all.map((l) => ({ ...l, placements: l.id === at.id ? [{ id: 'dot', kind: 'other', deviceId: null, roomId: null, rot: 0, anchor }] : [] })))
  await open('/')
  await page.getByRole('radio', { name: at.name }).click()
  await tapEmpty('Other device')
  const { name } = (await hub()).devices.find((d) => d.id === deviceId)!
  await dialog().getByRole('searchbox').or(page.getByRole('searchbox')).first().fill(name)
  await page.getByRole('button', { name, exact: true }).click()
  await expect.poll(spots).toMatchObject([{ id: 'dot', kind: 'smoke', deviceId, anchor: { height } }])
})

test('a place that somebody else has filled meanwhile keeps the device it got', { timeout: 60_000 }, async () => {
  await emptyPlace()
  const deviceId = (await deviceAt('leak')).id
  await change((all) => all.map((l) => ({ ...l, placements: l.placements.map((p) => ({ ...p, deviceId })) })))
  await expect.element(page.getByText('Somebody else has just changed this place')).toBeVisible()
  await expect.element(page.getByLabelText(/^Find a brand/)).not.toBeInTheDocument()
  expect(await spots()).toMatchObject([{ deviceId }])
})

test('a floor that somebody else has just taken away takes no device', async () => {
  await placeInside()
  await page.getByRole('listitem').getByRole('button', { name: 'Smoke detector' }).click()
  await expect.element(page.getByLabelText(/^Find a brand/)).toBeVisible()
  const { rev, home } = (await hub()).home as { rev: number; home: Home }
  const levels = home.levels.filter((l) => l.elevation > 0)
  const { rev: next } = await put<{ rev: number }>('/home', { rev, home: { ...home, levels } })
  await expect.element(page.getByText('Somebody else has just changed this place')).toBeVisible()
  await expect.poll(title).toBe('')
  await put('/home', { rev: next, home })
  await expect.poll(() => useStore.getState().home?.levels.length).toBe(home.levels.length)
})

test('the house on the screen hears what the chat and a tapped message ask for', async () => {
  await open('/')
  await expect.element(widgets()).toBeVisible()
  go('/?place=')
  await expect.element(page.getByRole('radiogroup', { name: 'Where' }).or(button('Cancel')).first()).toBeVisible()
  expect(location.search).toBe('')
  // Beside the menu of an upright tablet the whole house has room.
  await page.viewport(800, 1100)
  await expect.poll(() => document.querySelector('.home[data-full] .home-card')?.getBoundingClientRect().right).toBe(800)
  await page.viewport(1470, 830)
  await button('Cancel').click()
  go('/?notices')
  await expect.element(dialog()).toBeVisible()
  await dialog().getByRole('button', { name: 'Close' }).click()
  // A message about a device leads to it, also from under the conversation.
  const lamp = Object.values(useStore.getState().devices).find((d) => d.kind === 'light')!
  useChat.setState({ open: true })
  go('/?visit=' + lamp.id)
  await expect.poll(() => useChat.getState().open).toBe(false)
})

test('furniture is turned where it stands', async () => {
  await open('/')
  await page.getByRole('radio', { name: 'First floor' }).click()
  await button('Move things').click()
  await expect.element(page.getByText(/^Drag furniture and devices/)).toBeVisible()
  const items = async () => (await hub()).home.home!.levels.flatMap((l) => l.items.map((i) => [i.id, i.rot])), before = await items()
  await expect.poll(async () => {
    for (const at of [0.5, 0.4, 0.6, 0.45, 0.55]) {
      const box = picture().element().getBoundingClientRect()
      if (!button('Turn right').query()) await picture().click({ position: { x: box.width * at, y: box.height * 0.5 } })
    }
    return !!button('Turn right').query()
  }, { timeout: 25_000 }).toBe(true)
  await button('Turn right').click()
  await expect.poll(async () => (await items()).filter(([id, rot]) => before.find(([x]) => x === id)?.[1] !== rot).length).toBe(1)
  await button('Turn left').click()
  await expect.poll(items).toEqual(before)
  await button('Done').click()
  await expect.element(button('Move things')).toBeVisible()
})

test('messages are found, lead to their device and are marked as read', async () => {
  await open('/')
  const { id } = await post<{ id: string }>('/automations', { id: '', name: 'Notes', enabled: true, triggers: [], conditions: [], all: true, actions: ['one', 'two', 'three', 'four', 'five', 'six', 'seven', 'eight'].map((text) => ({ type: 'notify', text: 'Note ' + text, alarm: false })) })
  await post(`/automations/${id}/run`)
  void post('/automations/alarm-show/run')
  await expect.poll(() => useStore.getState().unread, { timeout: 20_000 }).toBeGreaterThan(8)
  await button('Notifications').click()
  await dialog().getByLabelText('What happened, where, which day').fill('zeppelin')
  await expect.element(dialog().getByText('Nothing found')).toBeVisible()
  await dialog().getByLabelText('What happened, where, which day').fill('note seven')
  await expect.poll(() => document.querySelectorAll('.notices li').length).toBe(1)
  await dialog().getByLabelText('What happened, where, which day').fill('')
  // Read on the phone they are read on the tablet too.
  await post('/notifications/read')
  await expect.poll(() => useStore.getState().unread).toBe(0)
  useStore.setState({ unread: 1 })
  await button('Mark all as read').click()
  await expect.element(button('Mark all as read')).not.toBeInTheDocument()
  const about = document.querySelector<HTMLElement>('.notice-go')!
  about.click()
  await expect.poll(title).not.toBe('')
  expect(about.textContent).toContain(title().slice(0, 4))

  // The hub did not answer when they were counted: the list knows it.
  instead('/notifications', () => [{ id: 1, t: Date.now(), level: 'info', title: 'Fresh', body: '', read: false, footage: null, deviceId: null }])
  await button('Notifications').click()
  await expect.element(button('Mark all as read')).toBeVisible()
  expect(useStore.getState().unread).toBe(1)
  await dialog().getByRole('button', { name: 'Close' }).click()
  // A photo that is gone does not take the way to the video with it.
  instead('/notifications', () => [{ id: 1, t: Date.now(), level: 'info', title: 'Seen', body: '', read: true, footage: 987654, deviceId: null }])
  await button('Notifications').click()
  await expect.poll(() => document.querySelector('.seen-mini svg')).not.toBeNull()
})

test('a phone shows the house as cards that the finger moves', { timeout: 60_000 }, async () => {
  await page.viewport(390, 844)
  await open('/')
  const name = () => document.querySelector('.home-card .card-face h2')!.textContent, chosen = () => document.querySelector('.home-pills [aria-checked=true]')!.textContent
  await expect.element(page.getByRole('radio', { name: 'Whole house' })).toBeChecked()
  const swipe = (from: number, to: number) => picture().dropTo(picture(), { sourcePosition: { x: from, y: 250 }, targetPosition: { x: to, y: 250 }, steps: 8 })
  await swipe(300, 60)
  await expect.poll(chosen).toBe('Living room')
  await expect.poll(name).toBe('Living room')
  await swipe(60, 300)
  await expect.poll(chosen).toBe('Whole house')
  // A room that is tapped is the one that is entered.
  const floor = document.querySelector('.home-card canvas')!.getBoundingClientRect()
  // On a slow computer the picture is still on its way when it is tapped first.
  await expect.poll(async () => {
    if (!button('Back to the cards').query()) await picture().click({ position: { x: floor.width / 2, y: floor.height / 2 } })
    return !!button('Back to the cards').query()
  }, { timeout: 30_000, interval: 1000 }).toBe(true)
  await button('Back to the cards').click()
  // At the first card there is nothing before.
  await swipe(60, 300)
  expect(chosen()).toBe('Whole house')

  await page.getByRole('radio', { name: 'Kitchen' }).click()
  await expect.poll(name).toBe('Kitchen')
  const { id, state } = (await hub()).devices.find((d) => d.name === 'Light, Kitchen')!
  await button(state.on ? 'Turn the lights off' : 'Turn the lights on').click()
  await expect.poll(async () => (await deviceAt(id)).state.on).toBe(!state.on)
  await button('Next: Hall').click()
  await expect.poll(name).toBe('Hall')
  await button('Open the 3D view').click()
  await button('Back to the cards').click()
  await expect.poll(name).toBe('Hall')
  // Somebody else has pulled the hall down: the whole house comes back, with its cards.
  const home = useStore.getState().home!
  useStore.setState({ home: { ...home, levels: home.levels.map((l) => ({ ...l, rooms: l.rooms.filter((r) => r.name !== 'Hall') })) } })
  await expect.poll(chosen).toBe('Whole house')
  await expect.element(widgets()).toBeInTheDocument()
  useStore.setState({ home })
})

test('a phone opens a device in a sheet that is pushed down again', async () => {
  await page.viewport(390, 844)
  const { id } = await deviceAt('thermostat')
  await open('/?visit=' + id)
  await expect.poll(title).toMatch(/^Thermostat/)
  const head = page.elementLocator(document.querySelector<HTMLElement>('.panel.sheet header')!)
  await head.dropTo(page.elementLocator(document.body), { sourcePosition: { x: 120, y: 12 }, targetPosition: { x: 120, y: 830 }, steps: 6 })
  await expect.poll(title).toBe('')
  // It came from the cards and goes back to them, to the room of the device.
  await expect.element(page.getByRole('radio', { name: 'Hall' })).toBeChecked()
})
