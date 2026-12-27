import { beforeAll, beforeEach, expect, onTestFinished, test, vi } from 'vitest'
import { commands, page, userEvent } from 'vitest/browser'
import { del, get, post, put, type Settings } from '../src/lib/api'
import { go } from '../src/lib/router'
import { useStore } from '../src/lib/store'
import { button, demo, dialog, hub, instead, leaving, open, OWNER } from './app'

beforeAll(demo)
beforeEach(() => page.viewport(1470, 830))

const field = (name: string | RegExp) => page.getByLabelText(name)
/** Gives a file to the hidden field behind a button. */
async function upload(at: string, files: Parameters<typeof userEvent.upload>[1]) {
  await expect.poll(() => document.querySelector(at)).not.toBeNull()
  await userEvent.upload(page.elementLocator(document.querySelector<HTMLInputElement>(at)!), files)
}
const settings = async () => (await hub()).settings as Settings

test('a section is found by what it is about', async () => {
  await open('/settings')
  await field('Find a setting').fill('zeppelin')
  await expect.element(page.getByText('No such setting')).toBeVisible()
  await field('Find a setting').fill('zigbee')
  await userEvent.keyboard('{Enter}')
  await expect.element(page.getByRole('heading', { name: 'Connections' })).toBeVisible()
  expect(location.pathname).toBe('/settings/connections')
})

test('a phone shows the list first and a section on the whole screen', async () => {
  await page.viewport(390, 844)
  await open('/settings')
  await page.getByRole('link', { name: /^Appearance/ }).click()
  await expect.element(field('Find a setting')).not.toBeInTheDocument()
  await page.getByRole('radio', { name: 'Dark' }).click()
  await expect.poll(() => document.documentElement.dataset.theme).toBe('dark')
  await page.getByRole('radio', { name: 'Light' }).click()
  await expect.poll(() => document.documentElement.dataset.theme).toBe('light')
  await page.getByRole('radio', { name: 'Auto' }).click()
  await button('All settings').click()
  await expect.element(page.getByRole('link', { name: /^Appearance/ })).toBeVisible()
})

test('a price that is being typed does not undo the one somebody else has just saved', async () => {
  await open('/settings/prices')
  await field('Price per kWh').fill('0.41')
  await put('/settings', { tariff: { ...(await settings()).tariff, feedIn: -0.05 } })
  await expect.element(field('Paid for exported kWh')).toHaveValue('-0.05')
  await button('Save').click()
  await expect.poll(async () => (await settings()).tariff).toMatchObject({ price: 0.41, feedIn: -0.05 })

  await page.getByRole('switch', { name: /^Price depends on the time/ }).click()
  await button('Add a rate').click()
  await field('Name').nth(1).fill('Evening')
  await field('Price', ).nth(-1).fill('0.6')
  // Only on some days.
  await page.getByRole('group', { name: 'Days' }).nth(1).getByRole('button', { name: 'Sun' }).click()
  await field('From').nth(1).fill('18:00')
  await field('To').nth(1).fill('21:00')
  // Off and on again by mistake: what was written is still there.
  const night = page.getByRole('switch', { name: /^Price depends on the time/ })
  await night.click()
  await expect.element(field('Name')).not.toBeInTheDocument()
  await night.click()
  await expect.element(field('Name').nth(1)).toHaveValue('Evening')
  await button('Remove this rate').first().click()
  await page.getByRole('combobox', { name: 'Currency' }).or(button(/^Currency/)).first().click()
  await dialog().getByRole('button', { name: 'CHF' }).click()
  await button('Save').click()
  await expect.poll(async () => (await settings()).tariff.zones).toEqual([{ name: 'Evening', from: '18:00', to: '21:00', price: 0.6, days: [1, 2, 3, 4, 5, 6] }])
  expect((await settings()).currency).toBe('CHF')

  // Somebody else changes the same list while a price in it is being typed.
  const { tariff } = await settings()
  await field('Price', ).nth(-1).fill('0.7')
  await put('/settings', { tariff: { ...tariff, zones: [{ ...tariff.zones[0]!, name: 'Night' }] } })
  await expect.poll(() => useStore.getState().settings?.tariff.zones[0]?.name).toBe('Night')
  await button('Save').click()
  await expect.element(page.getByText(/^Somebody else has changed the price periods meanwhile/)).toBeVisible()
  await expect.element(field('Name').last()).toHaveValue('Night')
  expect((await settings()).tariff.zones).toMatchObject([{ name: 'Night', price: 0.6 }])

  // One more change while the first one is on its way is nobody else's.
  let go: (v: undefined) => void
  const sent = new Promise<undefined>((done) => { go = done })
  instead('/settings', () => sent)
  await field('Price', ).nth(-1).fill('0.8')
  await button('Save').click()
  await field('Price', ).nth(-1).fill('0.9')
  go!(undefined)
  await expect.poll(async () => (await settings()).tariff.zones[0]?.price).toBe(0.8)
  await expect.poll(() => useStore.getState().settings?.tariff.zones[0]?.price).toBe(0.8)
  await button('Save').click()
  await expect.poll(async () => (await settings()).tariff.zones[0]?.price).toBe(0.9)

  // What was thrown away does not come back.
  await button('Remove this rate').click()
  await night.click()
  await expect.element(field('From')).toHaveValue('23:00')
  await field('Price per kWh').fill('9')
  await button('Undo').click()
  await expect.element(field('Price per kWh')).toHaveValue('0.41')
})

test('a place that is found late changes nothing in the section that is open by then', async () => {
  const where: PositionCallback[] = [], real = navigator.geolocation.getCurrentPosition
  navigator.geolocation.getCurrentPosition = (done) => void where.push(done)
  onTestFinished(() => { navigator.geolocation.getCurrentPosition = real })
  await open('/settings/place')
  await button('Use my position').click()
  go('/settings/prices')
  await field('Price per kWh').fill('0.77')
  where[0]!({ coords: { latitude: 1, longitude: 2 } } as GeolocationPosition)
  await new Promise((r) => setTimeout(r, 50))
  await expect.element(field('Price per kWh')).toHaveValue('0.77')
})

test('a browser that may not tell the position says so', async () => {
  const real = navigator.geolocation.getCurrentPosition
  navigator.geolocation.getCurrentPosition = (_, fails) => fails!({ code: 1, PERMISSION_DENIED: 1 } as GeolocationPositionError)
  onTestFinished(() => { navigator.geolocation.getCurrentPosition = real })
  await open('/settings/place')
  await button('Use my position').click()
  await expect.element(page.getByText(/^This browser may not tell the position/)).toBeVisible()
})

test('the place is found by its name and gives the forecast', async () => {
  instead('/geocode', () => ({ results: [{ name: 'Bern', admin1: 'Bern', country: 'Switzerland', latitude: 46.948123, longitude: 7.44744 }] }))
  await open('/settings/place')
  await field('Town or city').fill('Bern')
  await button('Find').click()
  await button('Bern Bern, Switzerland').click()
  await expect.element(page.getByText('Set to Bern')).toBeVisible()
  // Without the forecast nothing leaves the house.
  await page.getByRole('switch', { name: /^Weather forecast/ }).click()
  await button('Save').click()
  await expect.poll(async () => (await settings()).location).toEqual({ lat: 46.9481, lon: 7.4474, name: 'Bern' })
  expect((await settings()).forecast).toBe(false)
  instead('/geocode', () => ({}))
  await field('Town or city').fill('Nowhere')
  await button('Find').click()
  await expect.element(page.getByText('Nothing found')).toBeVisible()
})

test('connections warn about passwords that everybody can read, and changing them asks who it is', async () => {
  await open('/settings/connections')
  await page.getByRole('switch', { name: 'MQTT broker' }).click()
  await field('Address').first().fill('broker.lan')
  await field('Password').fill('secret')
  await expect.element(page.getByText('Without encryption everybody in the network can read this password.')).toBeVisible()
  await page.getByRole('switch', { name: /^Encrypted \(TLS\)/ }).click()
  await expect.element(field('Port')).toHaveValue('8883')
  await page.getByRole('switch', { name: /^Encrypted \(TLS\)/ }).click()
  await expect.element(field('Port')).toHaveValue('1883')
  // Nothing listens there.
  await field('Address').first().fill('127.0.0.1')
  await field('Port').fill('1')
  await field('User name').fill('hub')
  await field('Discovery prefix').fill('homes')
  await page.getByRole('switch', { name: 'Home Assistant' }).click()
  await field('Long-lived access token').fill('abc')
  await expect.element(page.getByText('Without https:// everybody in the network can read this token.')).toBeVisible()
  await page.getByRole('switch', { name: 'Home Assistant' }).click()
  await button('Save').click()
  await expect.poll(async () => (await settings()).mqtt).toMatchObject({ host: '127.0.0.1', port: 1, username: 'hub', prefix: 'homes', tls: false })
  expect((await settings()).homeassistant).toBeNull()
  // The switch is touched by mistake, and back.
  for (const on of ['false', 'true']) {
    await page.getByRole('switch', { name: 'MQTT broker' }).click()
    await expect.element(page.getByRole('switch', { name: 'MQTT broker' })).toHaveAttribute('aria-checked', on)
  }
  await expect.element(field('User name')).toHaveValue('hub')
  await expect.element(button('Save')).not.toBeInTheDocument()
  // Another page gives the broker another user while a field of it is open here.
  await field('Discovery prefix').fill('house')
  await put('/settings', { mqtt: { ...(await settings()).mqtt!, username: 'tablet' } })
  await expect.element(field('User name')).toHaveValue('tablet')
  await button('Save').click()
  await expect.poll(async () => (await settings()).mqtt).toMatchObject({ username: 'tablet', prefix: 'house', port: 1 })
  // Or switches it off in the middle of it.
  await field('Discovery prefix').fill('flat')
  await put('/settings', { mqtt: null })
  await expect.poll(() => useStore.getState().settings!.mqtt).toBeNull()
  await expect.element(field('Discovery prefix')).toHaveValue('flat')
  // The hub has forgotten the password by then.
  await field('Password').fill('secret')
  await button('Save').click()
  await expect.poll(async () => (await settings()).mqtt).toMatchObject({ host: '127.0.0.1', username: 'tablet', prefix: 'flat', port: 1 })

  // Ten minutes after signing in the hub is not sure any more who sits there.
  let sure = false
  instead('/settings', () => (sure ? undefined : new Response('{"error":"confirm"}', { status: 428, headers: { 'content-type': 'application/json' } })))
  instead('/confirm', (body) => { sure = body!.includes(OWNER.password); return undefined })
  await field('go2rtc address').fill('http://127.0.0.1:2')
  await button('Save').click()
  await dialog().getByLabelText('Password').fill('not my password')
  await button('Continue').click()
  await expect.element(dialog().getByRole('alert')).toBeVisible()
  await dialog().getByLabelText('Password').fill(OWNER.password)
  await userEvent.keyboard('{Enter}')
  await expect.poll(async () => (await settings()).go2rtcUrl).toBe('http://127.0.0.1:2')
})

test('a maker is connected, given another address and disconnected', async () => {
  const address = await commands.wallbox()
  await open('/settings/connections')
  await button(/^Connect a maker/).click()
  await field('Find a brand').fill('go-e')
  await userEvent.keyboard('{Enter}')
  await field('IP address or hostname').fill(address)
  await button('Connect').click()
  await expect.element(page.getByText('Works', { exact: true })).toBeVisible()
  const card = page.elementLocator(document.querySelector<HTMLElement>('.source[data-on=true] footer')!)
  await card.getByRole('button', { name: 'Change' }).click()
  await expect.element(field('IP address or hostname')).toHaveValue(address)
  await button('Connect').click()
  await expect.element(dialog()).not.toBeInTheDocument()
  await button('Disconnect').click()
  await expect.element(page.getByText(/^The hub forgets the access to/)).toBeVisible()
  await dialog().getByRole('button', { name: 'Disconnect' }).click()
  await expect.element(page.getByText('Works', { exact: true })).not.toBeInTheDocument()
})

test('an account is agreed to on the page of its maker, with a code or by the way back', { timeout: 60_000 }, async () => {
  const connect = async (brand: string) => {
    await open('/settings/connections')
    await button(/^Connect a maker/).click()
    await field('Find a brand').fill(brand)
    await userEvent.keyboard('{Enter}')
    for (const x of document.querySelectorAll<HTMLInputElement>('dialog input[required]')) if (!x.value) await page.elementLocator(x).fill('mine')
    await button('Connect').click()
    await expect.element(page.getByRole('link', { name: 'Open the page' })).toHaveAttribute('href', 'https://maker.invalid/agree')
  }
  let tries = 0
  const heard: string[] = [], asked = { id: 'one', url: 'https://maker.invalid/agree' }
  instead('/makers/homeconnect', () => ({ ...asked, code: 'KLM-42' }))
  instead('/makers/homeconnect/one', () => (++tries === 1 ? new Response('{"error":"the code has expired"}', { status: 400, headers: { 'content-type': 'application/json' } }) : { id: 'one' }))
  await connect('Bosch')
  await expect.element(dialog().getByText('KLM-42')).toBeVisible()
  // The page asks by itself. A code that is too old leads back to where a new one is asked for.
  await expect.element(page.getByText(/code has expired/i)).toBeVisible()
  await button('Connect').click()
  await expect.element(page.getByText('Connected', { exact: true }).first()).toBeVisible()
  await expect.element(dialog()).not.toBeInTheDocument()

  instead('/makers/myuplink', () => asked)
  instead('/makers/myuplink/one', (body) => { heard.push((JSON.parse(body!) as { code: string }).code); return { id: 'one' } })
  await connect('myUplink')
  await field('Or paste the address you ended up at').fill('https://hub.invalid/agreed?code=7')
  await button('Go on').click()
  await expect.element(dialog()).not.toBeInTheDocument()
  await connect('myUplink')
  const other = new BroadcastChannel('agreed')
  // Again and again: the page may show the link a moment before it listens.
  await expect.poll(() => { other.postMessage('https://hub.invalid/agreed?code=8'); return document.querySelector('dialog') }).toBeNull()
  expect([...new Set(heard)]).toEqual(['https://hub.invalid/agreed?code=7', 'https://hub.invalid/agreed?code=8'])

  // The page the maker sends people to tells the one that waits.
  const told = new Promise<string>((done) => { other.onmessage = (e: MessageEvent<string>) => done(e.data) })
  await open('/agreed?code=9')
  expect(await told).toBe(location.origin + '/agreed?code=9')
  await expect.element(page.getByRole('heading', { name: 'Now go back to the hub' })).toBeVisible()
  other.close()
})

test('a person gets a phone that says who is home, at an address every phone can open', async () => {
  await open('/security')
  await button('Add a person').click()
  await dialog().getByLabelText('Name').fill('Olga')
  await button('Next').click()
  await button('Link a phone').click()
  // Without a name in public only plain http is accepted by every phone.
  await expect.poll(() => document.querySelector<HTMLInputElement>('input[readonly]')?.value).toMatch(/^http:\/\/domochek-test\.local:\d+\/api\/here\/\w+$/)
  const { status } = useStore.getState()
  useStore.setState({ status: { ...status!, publicName: 'home.example.org' } })
  await expect.poll(() => document.querySelector<HTMLInputElement>('input[readonly]')?.value).toMatch(/^https:\/\/home\.example\.org:\d+\/api\/here\//)
  useStore.setState({ status })
  const { pathname } = new URL(document.querySelector<HTMLInputElement>('input[readonly]')!.value)
  // The hub knows the key without a session, but only believes a phone in the home network, which this machine is not.
  expect(await (await fetch(pathname, { credentials: 'omit' })).text()).toMatch(/home network/)
  expect((await fetch('/api/here/other', { credentials: 'omit' })).status).toBe(404)
  await dialog().getByRole('button', { name: 'Copy the address' }).click()
  // On another screen it is unlinked and linked again: the old address is worth nothing now.
  const { id } = (await hub()).people[0]!
  await del(`/people/${id}/phone`)
  await expect.poll(() => document.querySelector('input[readonly]')).toBeNull()
  const { key } = await post<{ key: string }>(`/people/${id}/phone`)
  await expect.poll(() => document.querySelector<HTMLInputElement>('input[readonly]')?.value).toContain(key)
  await dialog().getByRole('button', { name: 'Unlink the phone' }).click()
  await dialog().getByRole('button', { name: 'Unlink the phone' }).click()
  await expect.poll(async () => (await hub()).people[0]?.phone).toBeNull()
  await dialog().getByLabelText('Name').fill('Olga B.')
  await button('Save').click()

  // Nobody knows where they are, so either can be said.
  const where = page.getByRole('radiogroup', { name: /Olga B\./ })
  await expect.element(where.getByRole('radio', { name: 'Away' })).toBeVisible()
  await where.getByRole('radio', { name: 'Home' }).click()
  await expect.poll(async () => (await hub()).people[0]?.home).toBe(true)
  await page.getByRole('switch', { name: /Olga B\./ }).click()
  await expect.poll(async () => (await hub()).people[0]?.home).toBe(false)
  await expect.element(page.getByText('Olga B. left')).toBeVisible()
  await button(/^Olga B\./).click()
  await button('Remove').click()
  await dialog().getByRole('button', { name: 'Remove' }).click()
  await expect.poll(async () => (await hub()).people).toEqual([])
})

test('a guard gets in with an account that sees the cameras and nothing else', { timeout: 60_000 }, async () => {
  const to = leaving()
  await open('/settings/family')
  await button('Add an account').click()
  await dialog().getByLabelText('Name').fill('Viktor')
  await dialog().getByLabelText('Password').fill('watches the doors')
  await dialog().getByRole('radio', { name: /^Guard/ }).click()
  await button('Save').click()
  await expect.element(page.getByText('Viktor', { exact: true })).toBeVisible()
  await button('Sign out').click()
  await expect.poll(() => to).toEqual(['/'])
  await open('/')
  await field('Name').fill('Viktor')
  await field('Password').fill('something else')
  await button('Sign in').click()
  await expect.element(page.getByRole('alert')).toBeVisible()
  await field('Password').fill('watches the doors')
  // The hub goes away right after it has let them in.
  let away = true
  instead('/status', () => { if (away) throw new TypeError('Failed to fetch'); return undefined })
  await button('Sign in').click()
  await expect.element(page.getByRole('alert')).toHaveTextContent('The hub cannot be reached')
  away = false
  await button('Sign in').click()
  await expect.element(page.getByRole('heading', { name: 'Security' })).toBeVisible()
  await expect.poll(() => [...document.querySelectorAll('nav a')].map((a) => a.getAttribute('href'))).toEqual(['/security', '/settings'])
  await open('/automations')
  await expect.element(page.getByRole('heading', { name: 'Security' })).toBeVisible()
  await expect(post('/automations/alarm-show/run')).rejects.toThrow()

  await open('/settings/family')
  await button('Sign out').click()
  await field('Name').fill(OWNER.name)
  await field('Password').fill(OWNER.password)
  await button('Sign in').click()
  await expect.poll(() => useStore.getState().user?.admin).toBe(true)
  await open('/settings/family')
  await button('Remove Viktor').click()
  await dialog().getByRole('button', { name: 'Confirm' }).click()
  await expect.element(button('Remove Viktor')).not.toBeInTheDocument()
})

test('a program gets a key once, however often Enter is pressed', async () => {
  await open('/settings/mcp')
  await expect.element(page.getByText('No program can get in yet.')).toBeVisible()
  await button('New key').click()
  await field('What is it for?').fill('Notebook')
  await dialog().getByRole('radio', { name: /^Look States/ }).click()
  field('What is it for?').element().focus()
  await userEvent.keyboard('{Enter}{Enter}{Enter}')
  await expect.element(page.getByText(/^The key is shown only now/)).toBeVisible()
  const key = document.querySelector('dialog code')!.textContent!
  expect(document.querySelector('dialog')!.textContent).toContain(`Bearer ${key}`)
  await dialog().getByRole('button', { name: 'Copy: Key' }).click()
  await button('Done').click()
  await expect.element(page.getByText(/^Look · Anna · not used yet/)).toBeVisible()
  expect(document.querySelectorAll('.set-main .set-user').length).toBe(1)
  await button('Remove: Notebook').click()
  await dialog().getByRole('button', { name: 'Remove' }).click()
  await expect.element(page.getByText('No program can get in yet.')).toBeVisible()
})

test('a plugin is installed from a file, allowed, set up and removed', async () => {
  await open('/settings/plugins')
  await upload('input[type=file]', new File(['no zip'], 'broken.zip', { type: 'application/zip' }))
  await expect.poll(() => document.querySelector('.toasts')!.textContent).not.toBe('')
  const zip = Uint8Array.from(atob(await commands.pluginFile()), (c) => c.charCodeAt(0))
  await upload('input[type=file]', new File([zip], 'wled.zip', { type: 'application/zip' }))
  await expect.element(dialog().getByRole('heading', { name: /asks for$/ })).toBeVisible()
  await button('Allow and switch on').click()
  const flip = page.getByRole('switch', { name: 'WLED' })
  await expect.element(flip).toBeChecked()
  await button('Set up').click()
  // What was typed stays when it could not be saved.
  let refused = 0
  instead('/plugins/wled/settings', () => (refused++ ? undefined : Response.json({ error: 'The plugin stopped responding. Check its settings and try again.' }, { status: 502 })))
  await dialog().getByLabelText('Poll every 1–300 seconds').fill('30')
  await dialog().getByRole('button', { name: 'Save' }).click()
  await expect.element(page.getByText(/^The plugin stopped responding/).first()).toBeVisible()
  await expect.element(dialog().getByLabelText('Poll every 1–300 seconds')).toHaveValue('30')
  await dialog().getByLabelText('Poll every 1–300 seconds').fill('60')
  await dialog().getByRole('button', { name: 'Save' }).click()
  await expect.element(dialog()).not.toBeInTheDocument()
  await flip.click()
  await expect.element(flip).not.toBeChecked()
  await expect.element(page.getByRole('region', { name: 'Plugins' }).getByText('Off', { exact: true })).toBeVisible()
  await button('Remove').click()
  await dialog().getByRole('button', { name: 'Remove' }).click()
  await expect.element(flip).not.toBeInTheDocument()
})

test('a plugin that comes from somebody else says so before it is switched on', async () => {
  instead('/plugins', (_, method) => method === 'POST' ? { id: 'wled', name: 'WLED', version: '9.0', description: '', author: 'Somebody', permissions: [], settings: [], enabled: false, status: 'off', error: 'This version comes from another author. Look through it before you switch it on.' } : undefined)
  await open('/settings/plugins')
  await upload('input[type=file]', new File(['any'], 'wled.zip', { type: 'application/zip' }))
  await expect.element(dialog().getByRole('alert').filter({ hasText: 'This version comes from another author.' })).toBeVisible()
  await expect.element(dialog().getByRole('button', { name: 'Allow and switch on' })).toBeVisible()
})

test('a certificate for a public name is asked for, waited for and given up', async () => {
  let now: object = { address: '192.168.1.5', home: true, step: null }, sent: unknown
  instead('/certificate', (body, method) => {
    if (method === 'PUT') sent = JSON.parse(body!), now = { ...now, step: 'proof', name: 'myhouse.duckdns.org', dns: 'duckdns' }
    if (method === 'DELETE') now = { address: '192.168.1.5', home: true, step: null }
    return now
  })
  await open('/settings/security')
  await expect.element(page.getByText(/^Everybody can look up this name and the hub's address at home \(192\.168\.1\.5\)/)).toBeVisible()
  await expect.element(button('Get the certificate')).toBeDisabled()
  await field('Name').fill('myhouse.duckdns.org')
  await field('Token').fill('t0ken')
  await page.getByRole('switch', { name: /^I accept the terms/ }).click()
  await button('Get the certificate').click()
  expect(sent).toEqual({ dns: 'duckdns', name: 'myhouse.duckdns.org', token: 't0ken', terms: true })
  await expect.element(page.getByText(/^Proving that the name is yours/)).toBeVisible()
  now = { ...now, step: null, error: 'The service does not know this name' }
  await expect.element(page.getByText('Leave it empty to use the one the hub knows')).toBeVisible()
  await button('Try again').click()
  now = { ...now, step: null, error: undefined, until: Date.now() + 80 * 86_400_000, found: false }
  await expect.element(page.getByText(/^Your router hides this name/)).toBeVisible()
  await expect.element(page.getByRole('link', { name: 'Open', exact: true })).toHaveAttribute('href', expect.stringMatching(/^https:\/\/myhouse\.duckdns\.org:\d+\/$/))
  await button('Remove').click()
  await dialog().getByRole('button', { name: 'Confirm' }).click()
  await expect.element(button('Get the certificate')).toBeVisible()
})

test('faces are recognised by the cameras that are chosen, and only with consent', async () => {
  const { id } = await post<{ id: string }>('/people', { id: '', name: 'Olga', color: 2 })
  await put('/settings', { presence: { ...(await settings()).presence, enabled: false } })
  let faces = (await settings()).faces, state: object = { status: 'downloading' }
  // The hub would fetch its models from the internet.
  instead('/settings', (body) => { faces = (JSON.parse(body!) as Settings).faces; useStore.setState((s) => ({ settings: { ...s.settings!, faces } })); return useStore.getState().settings })
  instead('/faces', () => state)
  let photos = 0
  instead(`/people/${id}/faces`, (_, method) => {
    photos = method === 'DELETE' ? 0 : photos + 1
    useStore.setState((s) => ({ people: s.people.map((p) => ({ ...p, faces: photos })) }))
    return {}
  })
  await open('/security')
  await page.getByRole('switch', { name: /^Recognise faces on cameras/ }).click()
  await expect.element(page.getByText(/^Downloading and preparing/)).toBeVisible()
  state = { status: 'failed', error: 'No room on the disk' }
  await expect.element(page.getByText('No room on the disk')).toBeVisible()
  state = { status: 'ready' }
  await expect.element(page.getByText(/^Nobody can be recognised yet/)).toBeVisible()
  const role = page.getByRole('combobox', { name: 'Camera 1' })
  await userEvent.selectOptions(role, 'People coming in')
  expect(Object.values(faces.cameras)).toEqual(['in'])
  await expect.element(page.getByText(/^Nothing notices departures yet/)).toBeVisible()
  await userEvent.selectOptions(role, 'Does not look for faces')
  expect(faces.cameras).toEqual({})
  // Two choices one right after the other, while the hub is slow. The last one it refuses.
  const others = [...document.querySelectorAll('select')].filter((s) => [...s.options].some((o) => o.text === 'People leaving')).slice(0, 2)
  let refuses = false
  instead('/settings', async (body) => { await new Promise((r) => setTimeout(r, 200)); if (refuses) return new Response('{}', { status: 500 }); faces = (JSON.parse(body!) as Settings).faces; return {} })
  for (const s of others) await userEvent.selectOptions(s, 'People leaving')
  await expect.poll(() => Object.values(faces.cameras)).toEqual(['out', 'out'])
  refuses = true
  await userEvent.selectOptions(others[0]!, 'People coming in')
  await expect.poll(() => others.map((s) => s.value)).toEqual(['out', 'out'])

  await button(/^Olga/).click()
  await expect.element(button('Add photos')).toBeDisabled()
  await dialog().getByRole('switch', { name: 'Olga agrees to be recognised by this hub' }).click()
  const picture = Object.assign(document.createElement('canvas'), { width: 3200, height: 2400 })
  picture.getContext('2d')!.fillRect(0, 0, 9, 9)
  const png = await new Promise<Blob | null>((done) => picture.toBlob(done))
  await upload('dialog input[type=file]', [new File([png!], 'one.png', { type: 'image/png' }), new File(['not a picture'], 'two.png', { type: 'image/png' })])
  await expect.element(page.getByText('Photos added: 2')).toBeVisible()
  await expect.element(page.getByText('2 of 10 photos')).toBeVisible()
  await button('Delete the face').click()
  await expect.element(page.getByText(/^No photos yet/)).toBeVisible()
})

test('the assistant is switched on, and languages for the voice come and go', async () => {
  const pack = { id: 'en', name: 'Small', languages: ['en'], size: 40_000_000, licence: 'MIT', source: 'https://example.org', sha256: 'abcdef0123456789', state: 'none', got: 0 }
  let list: object[] = [pack]
  instead('/speech/packs', () => list)
  instead('/speech/packs/en', (_, method) => { list = [method === 'DELETE' ? pack : { ...pack, state: 'loading', got: 10_000_000 }]; return {} })
  await open('/settings/assistant')
  const on = page.getByRole('switch', { name: /^Talk to the house/ })
  await on.click()
  await expect.poll(async () => (await settings()).assistant).toBe(true)
  await button('Download').click()
  await expect.element(page.getByText('Downloading: 25%')).toBeVisible()
  await button('Remove: English').click()
  await button('Download').click()
  list = [{ ...pack, state: 'failed', error: 'The file is not what it should be' }]
  await expect.element(page.getByText('The file is not what it should be')).toBeVisible()
  await button('Download').click()
  list = [{ ...pack, state: 'ready' }]
  await expect.element(page.getByText(/Checked against SHA-256 abcdef012345/)).toBeVisible()
  await button('Remove: English').click()
  await dialog().getByRole('button', { name: 'Remove' }).click()
  await expect.element(button('Download')).toBeVisible()
  await button('Open the chat').click()
  await expect.element(page.getByLabelText('Write what to do')).toBeVisible()
  await button('Close').first().click()
})

test('the app is offered for installing, also when the browser said so on another page', async () => {
  await open('/devices')
  const prompt = vi.fn(() => Promise.resolve())
  window.dispatchEvent(Object.assign(new Event('beforeinstallprompt'), { prompt }))
  await open('/settings/app')
  await expect.element(page.getByText(/^This connection is secure/)).toBeVisible()
  await button('Install').click()
  expect(prompt).toHaveBeenCalledOnce()
  // It can be asked only once.
  await expect.element(button('Install')).not.toBeInTheDocument()

  vi.stubGlobal('isSecureContext', false)
  await open('/settings/app')
  await expect.element(page.getByRole('link', { name: 'Download the certificate' })).toHaveAttribute('href', '/ca.crt')
  const { status } = useStore.getState()
  useStore.setState({ status: { ...status!, publicName: 'home.example.org' } })
  await expect.element(page.getByRole('link', { name: 'home.example.org' })).toHaveAttribute('href', expect.stringMatching(/^https:\/\/home\.example\.org:/))
  useStore.setState({ status })
  vi.unstubAllGlobals()
})

test('measurements are kept as long as wished, and only a real backup is taken back', async () => {
  await open('/settings/data')
  const to = leaving()
  await button('Download').click()
  await expect.poll(() => to).toEqual(['/api/backup'])
  await field('Keep measurements for').fill('90')
  await button('Save').click()
  await expect.poll(async () => (await settings()).historyDays).toBe(90)
  await upload('input[type=file]', new File(['no database'], 'old.db'))
  await expect.element(page.getByText(/^The hub will restart with the data from “old\.db”/)).toBeVisible()
  await dialog().getByRole('button', { name: 'Restore from a backup' }).click()
  await expect.poll(() => document.querySelector('.toasts')!.textContent).toMatch(/backup/i)
  expect((await settings()).historyDays).toBe(90)
  // Taken, and the hub is away for longer than it was thought to be.
  let asked = 0
  instead('/restore', () => ({ ok: true }))
  instead('/status', () => (++asked < 3 ? Promise.reject(new TypeError('Failed to fetch')) : undefined))
  await upload('input[type=file]', new File(['a database'], 'new.db'))
  await dialog().getByRole('button', { name: 'Restore from a backup' }).click()
  await expect.poll(() => to, { timeout: 15_000 }).toEqual(['/api/backup', '/'])
  expect(asked).toBe(3)
})

test('a newer version is looked for, told about and installed from here', async () => {
  const version = (await get<{ version: string }>('/status')).version
  const known = { current: version, latest: '', newer: false, at: 0, how: 'here', step: '' }
  let asked = 0
  instead('/updates', (_, method) => (method === 'POST' && Object.assign(known, { latest: known.latest || version, at: Date.now() }), known))
  instead('/updates/install', () => (asked++, known.step = 'running', { ok: true }))
  await open('/settings/updates')
  await expect.element(page.getByText('Not checked yet')).toBeVisible()
  await button('Check now').click()
  await expect.element(page.getByText(/^The latest version\. Checked/)).toBeVisible()
  await expect.element(button('Update')).not.toBeInTheDocument()
  // Nothing goes out by itself until it is allowed.
  expect((await settings()).updates).toBe(false)
  await page.getByRole('switch', { name: /^Check once a day/ }).click()
  await expect.poll(async () => (await settings()).updates).toBe(true)
  await page.getByRole('switch', { name: /^Check once a day/ }).click()
  await expect.poll(async () => (await settings()).updates).toBe(false)

  Object.assign(known, { latest: '999.0.0', newer: true })
  await button('Check now').click()
  await expect.element(page.getByText('Version 999.0.0')).toBeVisible()
  await button('Update').click()
  await dialog().getByRole('button', { name: 'Update' }).click()
  await expect.element(page.getByText(/^The update is being installed/)).toBeVisible()
  expect(asked).toBe(1)
  known.step = 'failed'
  await expect.element(page.getByRole('alert').filter({ hasText: 'The update did not work' })).toBeVisible()
  // A hub on Android cannot do it alone.
  known.how = 'android'
  await button('Check now').click()
  await expect.element(page.getByRole('link', { name: 'Download' })).toHaveAttribute('href', 'https://github.com/pwn-all/Domochek/releases/latest')
})

test('the plan is renamed here, and starting over is asked about', async () => {
  await open('/settings/plan')
  await field('Name of the home').fill('Home by the lake')
  await userEvent.keyboard('{Enter}')
  await expect.poll(async () => (await hub()).home.home!.name).toBe('Home by the lake')
  await field('Name of the home').fill(' ')
  await userEvent.keyboard('{Enter}')
  await expect.element(field('Name of the home')).toHaveValue('Home by the lake')
  await button('Start over').click()
  await expect.element(page.getByText(/^The current plan will be replaced/)).toBeVisible()
  await dialog().getByRole('button', { name: 'Cancel' }).click()
  await expect.element(dialog()).not.toBeInTheDocument()
})

test('the journal tells who did what, and is read page by page', async () => {
  const { id } = (await hub()).people[0]!
  for (let i = 0; i < 101; i++) await post(`/people/${id}/presence`, { home: i % 2 === 0 })
  await open('/settings/security')
  const rows = () => document.querySelectorAll('.journal li').length
  await expect.poll(rows).toBe(100)
  await button('Older entries').click()
  await expect.poll(rows).toBeGreaterThan(110)
  await field('Find in the journal').fill('added an account')
  await expect.poll(rows).toBe(1)
  expect(document.querySelector('.journal li')!.textContent).toMatch(/Added an account.*Viktor.*Anna/)
  await field('Find in the journal').fill('electricity prices')
  await expect.element(page.getByText('Nothing found')).toBeVisible()
  await field('Find in the journal').fill('changed the settings prices')
  await expect.poll(rows).toBeGreaterThan(0)
})

test('the whole house changes its language at once', async () => {
  await open('/settings/look')
  await page.getByRole('radio', { name: 'Русский' }).click()
  await expect.element(page.getByRole('heading', { name: 'Внешний вид' })).toBeVisible()
  await expect.poll(async () => (await settings()).lang).toBe('ru')
  await open('/devices')
  await expect.element(page.getByLabelText('Найти устройство')).toBeVisible()
  await open('/settings/look')
  await page.getByRole('radio', { name: 'English' }).click()
  await expect.element(page.getByRole('heading', { name: 'Appearance' })).toBeVisible()
})

test('another device is signed out, and a new password signs everybody out', async () => {
  leaving()
  await fetch('/api/login', { method: 'POST', credentials: 'omit', headers: { 'content-type': 'application/json' }, body: JSON.stringify(OWNER) })
  await open('/settings/family')
  const other = page.getByRole('button', { name: /^Sign out: / }).first()
  await expect.element(other).toBeVisible()
  const before = page.getByRole('button', { name: /^Sign out: / }).all().length
  await other.click()
  await expect.poll(() => page.getByRole('button', { name: /^Sign out: / }).all().length).toBe(before - 1)
  await button('Change').click()
  await field('Current password').fill(OWNER.password)
  await field('New password').fill('another one for this machine')
  await dialog().getByRole('button', { name: 'Save' }).click()
  await expect.element(page.getByRole('heading', { name: 'Welcome home' })).toBeVisible()
  await field('Name').fill(OWNER.name)
  await field('Password').fill('another one for this machine')
  await button('Sign in').click()
  await expect.element(page.getByText('Signed in as Anna')).toBeVisible()
})
