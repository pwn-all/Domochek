import { beforeAll, expect, onTestFinished, test, vi } from 'vitest'
import { page, userEvent } from 'vitest/browser'
import { get, post, put, type Energy } from '../src/lib/api'
import { begin, periodName } from '../src/lib/period'
import { useStore } from '../src/lib/store'
import type { Device } from '../src/lib/types'
import { button, dialog, furnish, hub, instead, open, owned } from './app'

// At night, when no sun and no battery helps, the grid pays for taking its electricity, and giving it any costs money.
beforeAll(async () => {
  await owned()
  await put('/settings', { tariff: { price: 0.3, feedIn: -0.05, zones: [{ name: 'Night', from: '00:00', to: '04:00', price: -0.4, days: [] }] } })
  await furnish()
})

const text = (at: string) => document.querySelector(at)?.textContent ?? ''
const radio = (name: string) => page.getByRole('radio', { name, exact: true })
/** What a chart tells about its columns to whoever cannot see them. */
const bars = () => [...document.querySelectorAll('.energy-main .bar')].map((x) => x.getAttribute('aria-label')!)

test('hours in which the grid pays hang below zero, in the chart, the sums and the table', async () => {
  await open('/energy/electricity')
  await radio('Day').click()
  await button('Earlier').click()
  await radio('Cost').click()
  await expect.poll(() => bars().filter((x) => /Cost -€/.test(x)).length).toBeGreaterThan(0)
  const zero = Number(document.querySelector('.energy-main svg .base')!.getAttribute('y1'))
  const below = [...document.querySelectorAll('.energy-main .bar')].filter((x) => /Cost -€/.test(x.getAttribute('aria-label')!)).flatMap((x) => [...x.querySelectorAll('g.down rect')])
  expect(below.length).toBeGreaterThan(0)
  for (const x of below) expect(Number(x.getAttribute('y'))).toBeGreaterThanOrEqual(zero)
  // The axis tells less than nothing from what is sent out.
  expect([...document.querySelectorAll('.energy-main .tick')].some((x) => /^-\d/.test(x.textContent!))).toBe(true)
  await radio('Price').click()
  await expect.poll(() => bars().filter((x) => /-€0\.40/.test(x)).length).toBeGreaterThan(2)
  await expect.element(page.getByText(/^-?€0\.\d+ \/ kWh$/).first()).toBeVisible()
  expect(text('.energy-main')).toContain('Average')
  await button('Show as table').click()
  await expect.element(page.getByRole('cell', { name: '-€0.40' }).first()).toBeVisible()
  await button('Show as chart').click()
  // The prices of now, below.
  expect(text('.columns')).toMatch(/Night, 00:00–04:00-€0\.40 \/ kWh/)
})

test('a phone where it is another day waits for the one of the hub', async () => {
  const there = await get<Energy>('/energy?range=day'), yesterday = begin('day', there.today, -1)
  let calls = 0, go: (v: undefined) => void
  const later = new Promise<undefined>((done) => { go = done })
  instead('/energy', () => (++calls === 1 ? { ...there, today: yesterday } : later))
  await open('/energy/electricity?span=day')
  await expect.poll(() => text('.stat-step')).toBe(periodName('day', yesterday))
  expect(calls).toBe(2)
  expect(document.querySelector('.energy-main'), 'the figures of the wrong day').toBeNull()
  go!(undefined)
  await expect.poll(() => text('.energy-main')).toMatch(/kWh/)
})

test('a day that costs nothing has its chart, and an hour without a purchase has no price', async () => {
  const there = await get<Energy>('/energy?range=day')
  // Two hours were used, the second one only from the roof. Right after midnight there is only one yet.
  const [first, second] = there.buckets
  const buckets = [first!, second ?? { ...first!, t: first!.t + 3_600_000 }].map((b, i) => ({ ...b, consumption: 1, paid: i ? 0 : 1, cost: 0, income: 0, own: 0, solar: 0, saved: 0, sent: 0, sold: 0 }))
  instead('/energy', () => ({ ...there, buckets }))
  await open('/energy/electricity?span=day')
  await radio('Cost').click()
  await expect.poll(() => bars()[0]).toMatch(/: Cost €0/)
  const ticks = () => [...document.querySelectorAll('.energy-main .tick[text-anchor="end"]')].map((x) => x.textContent!).filter(Boolean)
  expect(new Set(ticks()).size, 'no number twice').toBe(ticks().length)
  await radio('Price').click()
  await expect.poll(() => bars().slice(0, 2).map((x) => x.replace(/^.*Average /, ''))).toEqual(['price €0.00', 'price —'])

  // Water without a price costs nobody knows how much.
  const { devices } = useStore.getState(), tap = there.volumes.find((v) => v.cap === 'water')!
  instead('/energy', () => ({ ...there, buckets, volumes: [{ ...tap, buckets: [0.2, 0], costs: [0, 0], total: 0.2, cost: 0 }] }))
  useStore.setState({ devices: { ...devices, [tap.deviceId]: { ...devices[tap.deviceId]!, price: undefined } } })
  await open('/energy/water?span=day')
  await radio('Cost').click()
  await expect.poll(() => bars().slice(0, 2).map((x) => x.replace(/^.*Cost /, ''))).toEqual(['—', '€0.00'])
  // Of two meters one has a price.
  instead('/energy', () => ({ ...there, buckets, volumes: [{ ...tap, buckets: [0.2, 0], costs: [9, 0], total: 0.2, cost: 9 }, { ...tap, deviceId: 'hot', buckets: [0.5, 0], costs: [2, 0], total: 0.5, cost: 2 }] }))
  useStore.setState({ devices: { ...devices, [tap.deviceId]: { ...devices[tap.deviceId]!, name: 'Cold', price: undefined }, hot: { ...devices[tap.deviceId]!, id: 'hot', name: 'Hot', price: 4 } } })
  await open('/energy/water?span=day')
  await expect.element(page.getByText('Without Cold: no price is entered there.')).toBeVisible()
  // Nor does it count what that one cost while it still had a price.
  await radio('Cost').click()
  await expect.poll(() => bars()[0]).toMatch(/Cost €2\.00/)
  await open('/energy')
  await expect.element(page.getByText('Without Cold: no price is entered there.')).toBeVisible()
  expect(document.querySelector('.page-in')!.textContent).not.toContain('11.00')
  useStore.setState({ devices })
})

test('the figures of one month never stand under the name of another', async () => {
  await open('/energy/electricity?span=month')
  await expect.poll(() => text('.energy-main')).toMatch(/kWh/)
  let away = true
  instead('/energy', () => { if (away) throw new TypeError('Failed to fetch'); return undefined })
  await button('Earlier').click()
  await expect.element(page.getByText('No numbers for this period')).toBeVisible()
  expect(document.querySelector('.energy-main')).toBeNull()
  away = false
  await button('Try again').click()
  await expect.poll(() => text('.energy-main')).toMatch(/kWh/)
})

test('what nobody has seen going into the grid is not said to have gone there', async () => {
  const there = await get<Energy>('/energy?range=day'), sun = { solar: 3, own: 0.4, sent: 1.1 }
  instead('/energy', () => ({ ...there, total: { ...there.total, ...sun } }))
  await open('/energy/solar?span=day')
  await expect.poll(() => text('.figure-list')).toMatch(/To the grid1\.1/)
})

test('a year opens its months, and a period is stepped through and downloaded', async () => {
  await open('/energy/solar')
  await radio('5 years').click()
  // What the grid takes for the sun of this house is less than nothing. In a winter month there is none.
  await expect.poll(() => text('.figure-list')).toMatch(/Earned by export-€/)
  await page.getByRole('button', { name: /^Open 20\d\d/ }).first().click()
  await expect.element(radio('Year')).toBeChecked()
  await page.getByRole('button', { name: /^Open \w+ 20\d\d/ }).first().click()
  await expect.element(radio('Month')).toBeChecked()
  expect(location.search).toMatch(/^\?span=month/)
  await expect.poll(() => text('.figure-list')).toMatch(/To the grid/)
  await button('Download CSV').click()
  const files = [...document.querySelectorAll<HTMLAnchorElement>('.stat-files a')].map((x) => x.getAttribute('href')!)
  expect(files.length).toBeGreaterThan(0)
  const csv = await (await fetch(files[0]!)).text()
  expect(csv.trim().split('\n').length).toBeGreaterThan(2)
  await dialog().getByRole('button', { name: 'Close' }).click()
  await open('/energy/water')
  await radio('Month').click()
  await expect.poll(() => text('.energy-main')).toMatch(/Used[\d.,]+\s?(L|m³)/)
})

test('the summary shows where electricity comes from, who used it and what it cost', async () => {
  await open('/energy')
  for (const range of ['7 days', '30 days', 'Year', 'Today']) {
    await radio(range).click()
    await expect.poll(() => text('.figure-list')).toMatch(/Cost-?€/)
  }
  await expect.element(page.getByRole('region', { name: 'Right now' })).toBeVisible()
  let away = true
  instead('/energy', () => { if (away) throw new TypeError('Failed to fetch'); return undefined })
  await radio('Year').click()
  await expect.element(page.getByText('No numbers for this period')).toBeVisible()
  expect(document.querySelector('.energy-main'), 'the figures of today').toBeNull()
  away = false
  await button('Try again').click()
  await expect.poll(() => text('.figure-list')).toMatch(/Cost-?€/)
  await radio('Today').click()
  await expect.poll(() => document.querySelector<HTMLElement>('.energy-main')?.style.opacity).toBe('1')
  await radio('Rooms').click()
  await expect.element(page.getByRole('listitem').filter({ hasText: /^Kitchen[\d.]+ k?Wh/ }).first()).toBeVisible()
  await button('Show as table').first().click()
  await expect.element(page.getByRole('columnheader').nth(1)).toBeVisible()

  // Nothing is left out, neither the thirteenth device nor one that has no room.
  const e = await get<Energy>('/energy?range=day'), { devices, home } = useStore.getState()
  instead('/energy', () => ({ ...e, hasMeter: false, devices: Object.keys(devices).slice(0, 14).map((deviceId) => ({ deviceId, kwh: 1, cost: 0.3 })) }))
  await open('/energy')
  await expect.poll(() => [...document.querySelectorAll('.users li')].map((x) => x.textContent).at(-1)).toMatch(/^3 more3(\.0+)? kWh/)
  expect(document.querySelectorAll('.users li').length).toBe(12)
  useStore.setState({ home: { ...home!, levels: home!.levels.map((l) => ({ ...l, placements: [] })) } })
  await radio('Rooms').click()
  await expect.poll(() => text('.users')).toMatch(/^Without a room14/)
  useStore.setState({ home })
})

test('what was used yesterday does not stand under today while the hub is away', async () => {
  vi.useFakeTimers({ toFake: ['Date', 'setInterval', 'clearInterval'], now: Date.now() })
  onTestFinished(() => { vi.useRealTimers(); useStore.setState({ link: 'live' }) })
  await open('/energy')
  await expect.poll(() => text('.figure-list')).toMatch(/Cost/)
  useStore.setState({ link: 'offline' })
  vi.advanceTimersByTime(60_000)
  expect(text('.figure-list')).toMatch(/Cost/)
  vi.setSystemTime(Date.now() + 86_400_000)
  vi.advanceTimersByTime(60_000)
  await expect.poll(() => text('.figure-list')).toBe('')
})

test('the card of the home does not show yesterday under today either', async () => {
  vi.useFakeTimers({ toFake: ['Date', 'setInterval', 'clearInterval'], now: Date.now() })
  onTestFinished(() => { vi.useRealTimers(); useStore.setState({ link: 'live' }) })
  await open('/')
  const used = () => document.querySelector('.deep.pill .w-text b')?.textContent
  await expect.poll(used).toMatch(/\d/)
  useStore.setState({ link: 'offline' })
  vi.setSystemTime(Date.now() + 86_400_000)
  vi.advanceTimersByTime(60_000)
  await expect.poll(used).toBe('—')
})

test('the climate page tells the weather of the station and compares the rooms', async () => {
  await open('/climate')
  await expect.element(page.getByRole('heading', { name: 'Outside' })).toBeVisible()
  // A list this long opens with a search.
  await page.getByRole('button', { name: /^Reading: / }).click()
  await dialog().getByRole('searchbox').fill('humid')
  await dialog().getByRole('button', { name: 'Humidity' }).click()
  await expect.element(page.getByRole('img', { name: 'Humidity', exact: true })).toBeVisible()
  await page.getByRole('radiogroup', { name: 'Rooms compared' }).getByRole('radio', { name: '7 days' }).click()
  await expect.element(page.getByRole('img', { name: 'Rooms compared' })).toBeVisible()
  const { id } = (await hub()).devices.find((d) => d.name === 'Climate sensor, Kitchen')!
  // A sensor with an empty battery leaves the room to the thermostat, which has gone on measuring.
  const { home, devices } = useStore.getState(), asked: string[] = []
  instead('/devices/stat/history', () => (asked.push('stat'), { points: [] }))
  useStore.setState({
    home: { ...home!, levels: home!.levels.map((l) => ({ ...l, placements: l.placements.flatMap((p) => (p.deviceId === id ? [p, { ...p, id: 'stat', deviceId: 'stat', kind: 'thermostat' as const }] : [p])) })) },
    // Only three rooms are compared: the others have no sensors here.
    devices: { ...Object.fromEntries(Object.entries(devices).filter(([, d]) => d.state.temperature === undefined)), [id]: { ...devices[id]!, online: false }, stat: { ...devices[id]!, id: 'stat', kind: 'thermostat' } },
  })
  await expect.poll(() => asked).toContain('stat')
  useStore.setState({ home, devices })
  // Set up anew it may not name its temperature any more, and the last reading is still there.
  useStore.setState((s) => ({ devices: { ...s.devices, [id]: { ...s.devices[id]!, capabilities: s.devices[id]!.capabilities.filter((c) => c.id !== 'temperature') } } }))
  await expect.poll(() => text('.rooms')).toMatch(/Kitchen\s*[\d.]+\s?°/)
  const station = (await hub()).devices.find((d) => d.kind === 'weather')!.id
  expect(text('.columns')).not.toMatch(/do not answer/)
  useStore.setState((s) => ({ devices: { ...s.devices, [station]: { ...s.devices[station]!, online: false } } }))
  await expect.poll(() => text('.columns')).toMatch(/do not answer right now/)
})

test('with a place and the forecast the coming days appear', async () => {
  const from = Math.floor(Date.now() / 86_400_000) * 86_400, days = Array.from({ length: 8 }, (_, i) => from + i * 86_400), hours = Array.from({ length: 48 }, (_, i) => from + i * 3600)
  const of = (v: number) => hours.map(() => v)
  const weather = {
    utc_offset_seconds: 3600, current: { temperature_2m: 11.4, relative_humidity_2m: 61, weather_code: 61, wind_speed_10m: 4, wind_direction_10m: 90 },
    hourly: { time: hours, temperature_2m: of(11), relative_humidity_2m: of(61), precipitation: of(0.2), wind_speed_10m: of(4), uv_index: of(1), surface_pressure: of(1010) },
    daily: { time: days, weather_code: days.map((_, i) => [0, 1, 3, 45, 61, 71, 95, 80][i]!), temperature_2m_max: days.map((_, i) => 10 + i), temperature_2m_min: days.map((_, i) => i), precipitation_sum: days.map((_, i) => i) },
  }
  instead('/weather', () => weather)
  instead('/geocode', () => ({ results: [{ name: 'Bern', latitude: 46.95, longitude: 7.45 }] }))
  // The hub would ask for the real weather.
  instead('/settings', (body) => { useStore.setState((s) => ({ settings: { ...s.settings!, ...JSON.parse(body!) } })); return useStore.getState().settings })
  await open('/climate')
  await button('Set the place').click()
  await page.getByLabelText('Town or city').fill('Bern')
  await button('Find').click()
  await button('Bern').click()
  await expect.element(page.getByRole('heading', { name: 'Next days' })).toBeVisible()
  await expect.poll(() => document.querySelectorAll('.forecast li').length).toBe(7)
  expect(text('.weather-now')).toMatch(/11\.4°/)
  await userEvent.selectOptions(page.getByRole('combobox', { name: 'Reading' }), 'Rain')
  await expect.element(page.getByRole('img', { name: 'Rain', exact: true })).toBeVisible()
  await expect.element(page.getByRole('link', { name: 'Open-Meteo.com' }).first()).toBeVisible()
  // The hub has lost its forecast and cannot get another one: what the page still knows is not the weather now.
  let gone = true
  instead('/weather', () => (gone ? new Response('{"error":"the weather service cannot be reached"}', { status: 502 }) : weather))
  const again = async () => { useStore.setState({ link: 'offline' }); await new Promise((r) => setTimeout(r)); useStore.setState({ link: 'live' }) }
  await again()
  await expect.poll(() => text('.weather-now')).not.toMatch(/11\.4°.*61%/s)
  gone = false
  await again()
  await expect.poll(() => text('.weather-now')).toMatch(/11\.4°/)
  // A hub that was not heard has said nothing about it.
  let calls = 0
  instead('/weather', () => { calls++; throw new TypeError('Failed to fetch') })
  await again()
  await expect.poll(() => calls).toBeGreaterThan(0)
  await new Promise((r) => setTimeout(r, 50))
  expect(text('.weather-now')).toMatch(/11\.4°/)
  // A rain gauge does not know how warm it is, and the thermometer beside it has a history even while it is silent.
  const gauge: Device = { id: 'gauge', name: 'Rain gauge', kind: 'weather', adapter: 'mqtt', online: true, lastSeen: null, capabilities: [{ id: 'rain', type: 'number', unit: 'mm/h' }], state: { rain: 0 } }
  const silent: Device = { ...gauge, id: 'silent', name: 'Thermometer outside', online: false, capabilities: [{ id: 'temperature', type: 'number', unit: '°C' }], state: { temperature: 3 } }
  const asked: string[] = []
  for (const id of ['gauge', 'silent']) instead(`/devices/${id}/history`, () => { asked.push(id); return { points: [] } })
  useStore.setState((s) => ({ devices: { ...s.devices, gauge, silent } }))
  await expect.poll(() => text('.weather-now')).toMatch(/11\.4°.*61%/s)
  await userEvent.selectOptions(page.getByRole('combobox', { name: 'Reading' }), 'Temperature')
  await expect.poll(() => asked).toContain('silent')
})

test('a visitor whom a camera has seen is found, looked at and turned to the next one', async () => {
  const cameras = (await hub()).devices.filter((d) => d.kind === 'camera')
  await open('/security')
  for (const d of cameras) await post(`/devices/${d.id}/command`, { capability: 'person', value: true })
  await expect.poll(() => document.querySelectorAll('.seen').length, { timeout: 25_000 }).toBeGreaterThanOrEqual(3)
  await page.getByRole('button', { name: /^Show: Person, Camera/ }).first().click()
  const viewer = document.querySelector<HTMLDialogElement>('dialog.full-camera')!, first = viewer.getAttribute('aria-label')
  await button('Next').click()
  await expect.poll(() => viewer.getAttribute('aria-label')).not.toBe(first)
  viewer.focus()
  await userEvent.keyboard('{ArrowLeft}')
  await expect.poll(() => viewer.getAttribute('aria-label')).toBe(first)
  if (radio('Photo').query()) {
    await radio('Photo').click()
    await expect.poll(() => viewer.querySelector('.shot img')).not.toBeNull()
  }
  await dialog().getByRole('button', { name: 'Close' }).click()
  await expect.poll(() => document.querySelector('dialog.full-camera')).toBeNull()
  // Without the hub nobody is shown who was here on another day.
  instead('/footage', () => new Response('{}', { status: 500 }))
  const { seen } = useStore.getState()
  useStore.setState({ seen: Array.from({ length: 20 }, (_, i) => ({ ...seen[0]!, id: 1e6 + i, told: Date.now() })) })
  await page.getByLabelText('Day', { exact: true }).fill('2020-02-02')
  await expect.element(page.getByText('Nothing found')).toBeVisible()
  expect(document.querySelectorAll('.seen-grid .seen').length).toBe(0)
  // While the search is taken back the few that fitted still stand there, and the field with them.
  await page.getByLabelText('Day', { exact: true }).fill('')
  expect(document.querySelector('.seen-find')).not.toBeNull()
  useStore.setState({ seen })
})

test('a message opens before its video is there, and shows it when it comes', async () => {
  instead('/footage', () => [])
  instead('/notifications', () => [{ id: 1, t: Date.now(), level: 'info', title: 'Seen', body: '', read: true, footage: 987654, deviceId: null }])
  await open('/')
  await button('Notifications').click()
  await button('Show what the camera saw').click()
  await expect.poll(() => text('.full-gone')).toBe('The recording is being made…')
  useStore.setState((s) => ({ seen: [{ id: 987654, deviceId: 'x', t: Date.now(), label: 'person', photo: false, clip: true, at: 0, told: 0 }, ...s.seen] }))
  await expect.poll(() => document.querySelector('dialog.full-camera video')).not.toBeNull()
  await dialog().getByRole('button', { name: 'Close' }).click()
  // There are newer ones: this one has been removed.
  useStore.setState((s) => ({ seen: s.seen.filter((f) => f.id !== 987654) }))
  instead('/footage', () => [{ id: 987655, deviceId: 'x', t: Date.now(), label: 'person', photo: true, clip: true }])
  await button('Show what the camera saw').click()
  await expect.poll(() => text('.full-gone')).toBe('This recording is gone')
  // What was told while the connection was away is asked for when it is back.
  instead('/footage', () => [{ id: 987654, deviceId: 'x', t: Date.now(), label: 'person', photo: false, clip: true, at: 0 }])
  useStore.setState({ link: 'offline' })
  await expect.element(page.getByText('No connection to the hub.', { exact: false })).toBeInTheDocument()
  useStore.setState({ link: 'live' })
  await expect.poll(() => document.querySelector('dialog.full-camera video')).not.toBeNull()
  await dialog().getByRole('button', { name: 'Close' }).click()
  // Of a visit that had only its photo then, the video is there now.
  const photo = { id: 987654, deviceId: 'x', t: Date.now(), label: 'person' as const, photo: true, clip: false, at: 0 }
  instead('/footage', () => [photo])
  useStore.setState((s) => ({ seen: s.seen.filter((f) => f.id !== 987654) }))
  await button('Show what the camera saw').click()
  await expect.poll(() => document.querySelector('dialog.full-camera img')).not.toBeNull()
  useStore.setState({ link: 'offline' })
  instead('/footage', () => [{ ...photo, clip: true }])
  await expect.element(page.getByText('No connection to the hub.', { exact: false })).toBeInTheDocument()
  useStore.setState({ link: 'live' })
  await expect.poll(() => document.querySelector('dialog.full-camera video')).not.toBeNull()
})

test('what has been counted stays, also when nothing counts any more', async () => {
  const { devices } = useStore.getState()
  await open('/energy')
  await expect.element(page.getByText('Where the energy came from', { exact: false }).first()).toBeVisible()
  useStore.setState({ devices: Object.fromEntries(Object.entries(devices).filter(([, d]) => d.kind === 'lock')) })
  await expect.element(page.getByText('Used', { exact: true })).toBeVisible()
  expect(document.querySelector('.empty')).toBeNull()
  await open('/energy/electricity')
  await expect.element(page.getByText('Used', { exact: true })).toBeVisible()
  useStore.setState({ devices })
})

test('a camera without live video goes on with stills, and nothing stays connected', async () => {
  // Some browsers do not have it at all.
  vi.stubGlobal('RTCPeerConnection', undefined)
  await open('/security')
  await button('Watch Camera 1').click()
  await expect.poll(() => text('dialog.full-camera header')).toMatch(/Snapshots/)
  await dialog().getByRole('button', { name: 'Close' }).click()
  vi.unstubAllGlobals()
  const close = vi.spyOn(RTCPeerConnection.prototype, 'close')
  await open('/security')
  await button('Watch Camera 1').click()
  await expect.poll(() => text('dialog.full-camera header'), { timeout: 15_000 }).toMatch(/Snapshots/)
  expect(close).toHaveBeenCalled()
  close.mockRestore()
  const still = page.getByRole('dialog').getByRole('img', { name: 'Picture from Camera 1' })
  await expect.element(still).toBeVisible()
  // An hour later the old picture is not what is there now.
  const late: ((_: undefined) => void)[] = []
  instead(`/devices/${(await hub()).devices.find((d) => d.name === 'Camera 1')!.id}/snapshot`, () => new Promise((r) => { late.push(r) }))
  await new Promise((r) => setTimeout(r, 1200))
  const now = vi.spyOn(Date, 'now').mockReturnValue(Date.now() + 3_600_000)
  document.dispatchEvent(new Event('visibilitychange'))
  await expect.element(still).not.toBeInTheDocument()
  now.mockRestore()
  late.forEach((go) => go(undefined))
  await expect.element(still).toBeVisible()
  await dialog().getByRole('button', { name: 'Close' }).click()

  // Once the live picture runs, nobody gives up on it any more.
  const id = (await hub()).devices.find((d) => d.name === 'Camera 1')!.id
  instead(`/devices/${id}/webrtc`, () => new Promise(() => {}))
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
  const link = vi.spyOn(RTCPeerConnection.prototype, 'addTransceiver')
  await button('Watch Camera 1').click()
  await expect.poll(() => document.querySelector('dialog.full-camera video')).not.toBeNull()
  const video = document.querySelector('dialog.full-camera video')!
  video.dispatchEvent(new Event('playing'))
  expect(text('dialog.full-camera header'), 'sound alone').not.toMatch(/Live/)
  Object.defineProperty(video, 'videoWidth', { value: 640 })
  video.dispatchEvent(new Event('timeupdate'))
  vi.advanceTimersByTime(60_000)
  vi.useRealTimers()
  await expect.poll(() => text('dialog.full-camera header')).toMatch(/Live/)
  // The camera is unplugged: what stands still is not live.
  const track = { kind: 'video', onended: () => {} }
  ;(link.mock.contexts.at(-1) as RTCPeerConnection).ontrack!({ track, streams: [] } as unknown as RTCTrackEvent)
  track.onended()
  link.mockRestore()
  await expect.poll(() => text('dialog.full-camera header')).toMatch(/Snapshots/)
  await dialog().getByRole('button', { name: 'Close' }).click()

  // A door that does not answer is not known to be closed.
  const door = (await hub()).devices.find((d) => d.kind === 'contact')!.id
  await expect.element(page.getByText(/^Everything is closed/)).toBeVisible()
  useStore.setState((s) => ({ devices: { ...s.devices, [door]: { ...s.devices[door]!, online: false } } }))
  await expect.element(page.getByText('Nothing open is known of, but 1 do not answer')).toBeVisible()
  await page.getByRole('button', { name: /^Gate or garage door.*: Open$/ }).first().click()
  await expect.element(page.getByText(/^Open now: \d/)).toBeVisible()
})
