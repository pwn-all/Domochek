import { beforeAll, expect, onTestFinished, test } from 'vitest'
import { commands, page, userEvent } from 'vitest/browser'
import { put, request } from '../src/lib/api'
import { setLang } from '../src/i18n'
import { saveWidgets, useStore } from '../src/lib/store'
import { button, demo, hub, instead, leaving, open } from './app'

beforeAll(demo)
const live = () => expect.poll(() => useStore.getState().link, { timeout: 20_000 })

test('the last known state stays while the hub is away, and what was missed is asked for afterwards', { timeout: 60_000 }, async () => {
  let asked = 0
  instead('/footage', () => { asked++; return undefined })
  await open('/security')
  await expect.poll(() => asked).toBeGreaterThan(0)
  const before = asked
  await commands.cutHub()
  await expect.element(page.getByText('No connection to the hub. Showing the last known state.')).toBeVisible()
  await expect.element(page.getByRole('heading', { name: 'Doors, windows and sensors' })).toBeVisible()
  await commands.wakeHub()
  // Whoever comes back to the page does not wait for the next try.
  document.dispatchEvent(new Event('visibilitychange'))
  await live().toBe('live')
  await expect.element(page.getByText('No connection to the hub. Showing the last known state.')).not.toBeInTheDocument()
  await expect.poll(() => asked).toBeGreaterThan(before)
})

test('a connection that has died without a word is made anew', async () => {
  await open('/devices')
  const real = window.WebSocket, now = Date.now
  onTestFinished(() => { window.WebSocket = real; Date.now = now })
  let made = 0
  window.WebSocket = class extends real { constructor(url: string) { super(url); made++ } } as never
  document.dispatchEvent(new Event('visibilitychange'))
  expect(made, 'somebody has just spoken').toBe(0)
  // The phone was asleep.
  Date.now = () => now() + 61_000
  document.dispatchEvent(new Event('visibilitychange'))
  Date.now = now
  await expect.poll(() => [made, useStore.getState().link]).toEqual([1, 'live'])
})

test('a hub that answers but has no live connection says so instead of loading for ever', { timeout: 100_000 }, async () => {
  await open('/devices')
  const real = window.WebSocket
  onTestFinished(() => { window.WebSocket = real })
  await commands.cutHub()
  await expect.poll(() => useStore.getState().link).toBe('offline')
  window.WebSocket = class { readyState = 3; onclose?: () => void; constructor() { setTimeout(() => this.onclose?.()) } close() {} } as never
  useStore.setState({ link: 'connecting' })
  await commands.wakeHub()
  await expect.element(page.getByRole('heading', { name: 'The hub cannot be reached' }), { timeout: 40_000 }).toBeVisible()
  // Whoever tried in vain need not try again once it is back.
  let gone = true
  instead('/status', () => { if (gone) throw new TypeError('Failed to fetch'); return undefined })
  await button('Try again').click()
  gone = false
  window.WebSocket = real
  await expect.poll(() => useStore.getState().link, { timeout: 40_000 }).toBe('live')
  await expect.element(page.getByRole('heading', { name: 'The hub cannot be reached' })).not.toBeInTheDocument()
})

test('a browser whose storage is full still speaks the language of the hub', async () => {
  await open('/devices')
  const real = Storage.prototype.setItem
  onTestFinished(() => { Storage.prototype.setItem = real; void setLang('en') })
  Storage.prototype.setItem = () => { throw new DOMException('full', 'QuotaExceededError') }
  void setLang('ru')
  await expect.element(page.getByRole('heading', { name: 'Устройства', level: 1 })).toBeVisible()
})

test('an earlier answer does not take back who has come home since', async () => {
  await open('/devices')
  const { people } = useStore.getState(), tom = { id: 'tom', name: 'Tom', home: true, since: null } as never, row = (t: number) => ({ personId: 'tom', t, home: true, source: 'manual' })
  onTestFinished(() => useStore.setState({ people }))
  useStore.setState({ people: [tom] })
  let first: ((_: unknown) => void) | undefined
  instead('/presence', () => (first ? [row(2_000_000), row(1_000_000)] : new Promise((r) => { first = r })))
  await open('/security')
  await expect.poll(() => !!first).toBe(true)
  useStore.setState({ people: [tom] })
  const rows = () => document.querySelectorAll('.log li').length
  await expect.poll(rows).toBe(2)
  first!([row(1_000_000)])
  await new Promise((r) => setTimeout(r, 300))
  expect(rows()).toBe(2)
})

test('a lamp that could not be told springs back', async () => {
  await open('/devices')
  const flip = page.getByRole('switch', { name: 'Light, Kitchen: on or off' }), was = useStore.getState().devices[(await hub()).devices.find((d) => d.name === 'Light, Kitchen')!.id]!.state.on
  await expect.element(flip).toBeVisible()
  await commands.cutHub()
  await flip.click()
  await expect.poll(() => document.querySelector('.toasts')!.textContent).not.toBe('')
  await expect.element(flip).toHaveAttribute('aria-checked', String(was))
  await commands.wakeHub()
  document.dispatchEvent(new Event('visibilitychange'))
  await live().toBe('live')
})

/** Two people give the home a name at the same moment; the other one is a little faster. */
async function both(mine: string, theirs: string) {
  await open('/settings/plan')
  const { rev, home } = useStore.getState(), field = page.getByLabelText('Name of the home')
  await field.fill(mine)
  await userEvent.keyboard('{Enter}')
  await put('/home', { rev, home: { ...home!, name: theirs } })
  await expect.element(page.getByRole('heading', { name: 'The plan was changed by someone else' })).toBeVisible()
  return field
}
const name = () => expect.poll(async () => (await hub()).home.home!.name)

test('cards that are being arranged are not put back by a new connection', { timeout: 60_000 }, async () => {
  const { widgets } = await hub()
  let done: ((_: unknown) => void) | undefined
  await open('/')
  instead('/widgets', () => (done ? undefined : new Promise((r) => { done = r })))
  const saved = saveWidgets(['weather'])
  await commands.cutHub()
  await expect.poll(() => useStore.getState().link).toBe('offline')
  await commands.wakeHub()
  document.dispatchEvent(new Event('visibilitychange'))
  await live().toBe('live')
  expect(useStore.getState().widgets).toEqual(['weather'])
  done!({ ok: true })
  await saved
  // Another screen arranges them while this one is still saving: that came last.
  done = undefined
  const late = saveWidgets(['energy'])
  await expect.poll(() => !!done).toBe(true)
  await put('/widgets', ['people'])
  await expect.poll(async () => (await hub()).widgets).toEqual(['people'])
  expect(useStore.getState().widgets).toEqual(['energy'])
  done!({ ok: true })
  await late
  await expect.poll(() => useStore.getState().widgets).toEqual(['people'])
  // Our own comes back when the next card is carried already.
  instead('/widgets', () => ({ ok: true }))
  await saveWidgets(['weather'])
  useStore.setState({ widgets: ['energy'] })
  instead('/widgets', () => undefined)
  await put('/widgets', ['weather'])
  await expect.poll(async () => (await hub()).widgets).toEqual(['weather'])
  expect(useStore.getState().widgets).toEqual(['energy'])
  await put('/widgets', ['people'])
  await expect.poll(() => useStore.getState().widgets).toEqual(['people'])
  // What was changed while the hub could not be reached is told to it afterwards.
  await commands.cutHub()
  await expect.poll(() => useStore.getState().link).toBe('offline')
  await saveWidgets(['energy', 'weather'])
  await commands.wakeHub()
  document.dispatchEvent(new Event('visibilitychange'))
  await live().toBe('live')
  await expect.poll(async () => (await hub()).widgets).toEqual(['energy', 'weather'])
  expect(useStore.getState().widgets).toEqual(['energy', 'weather'])
  // Also when the new connection was there before the old one had given up.
  let fail: ((e: unknown) => void) | undefined
  instead('/widgets', () => (fail ? undefined : new Promise((_, no) => { fail = no })))
  const slow = saveWidgets(['people'])
  await expect.poll(() => !!fail).toBe(true)
  await commands.cutHub()
  await expect.poll(() => useStore.getState().link).toBe('offline')
  await commands.wakeHub()
  document.dispatchEvent(new Event('visibilitychange'))
  await live().toBe('live')
  fail!(new TypeError('Failed to fetch'))
  await slow
  await expect.poll(async () => (await hub()).widgets).toEqual(['people'])
  await saveWidgets(['energy', 'weather'])
  // But not for somebody else who has signed in here meanwhile.
  await commands.cutHub()
  await expect.poll(() => useStore.getState().link).toBe('offline')
  await saveWidgets(['weather'])
  useStore.setState((s) => ({ user: { ...s.user!, id: 'before' } }))
  await commands.wakeHub()
  document.dispatchEvent(new Event('visibilitychange'))
  await live().toBe('live')
  expect(useStore.getState().widgets).toEqual(['energy', 'weather'])
  await saveWidgets(widgets ?? [])
})

test('of two plans the person chooses the one that stays', async () => {
  await both('By the lake', 'By the wood')
  // Escape twice closes a dialog, whatever the page says to it.
  const asks = () => document.querySelector('dialog')!
  asks().close()
  await expect.poll(() => asks().open).toBe(true)
  // Without the hub nobody can choose, and nobody can draw over the plan that waits.
  useStore.setState({ link: 'offline' })
  await expect.element(button('Keep my version')).toBeDisabled()
  useStore.setState({ link: 'live' })
  await button('Keep my version').click()
  await name().toBe('By the lake')
  const field = await both('On the hill', 'On the plain')
  // Until then the hub keeps what it has.
  await name().toBe('On the plain')
  await button('Take theirs').click()
  await expect.element(field).toHaveValue('On the plain')
  await name().toBe('On the plain')
})

test('a hub that was updated asks for a fresh page, and one that cannot be reached for another try', { timeout: 60_000 }, async () => {
  const to = leaving()
  await open('/devices')
  useStore.setState({ outdated: true })
  await button('Reload').click()
  await expect.poll(() => to.length).toBe(1)
  useStore.setState({ outdated: false })

  let gone = true
  instead('/status', () => { if (gone) throw new TypeError('Failed to fetch'); return undefined })
  await open('/devices')
  await expect.element(page.getByRole('heading', { name: 'The hub cannot be reached' })).toBeVisible()
  gone = false
  await button('Try again').click()
  await expect.element(page.getByRole('heading', { name: 'Devices' })).toBeVisible()

  // Only HTTPS from now on: the page is asked for anew, and the hub sends it there.
  to.length = 0
  instead('/status', () => Response.json({ error: 'open the hub over HTTPS' }, { status: 426 }))
  await commands.cutHub()
  await expect.poll(() => to.length, { timeout: 10_000 }).toBe(1)
  await commands.wakeHub()

  // So it is when only an order is refused: the readings go on for a page that is open already.
  to.length = 0
  instead('/confirm', () => Response.json({ error: 'open the hub over HTTPS' }, { status: 426 }))
  await expect(request('GET', '/confirm')).rejects.toThrow()
  expect(to).toHaveLength(1)
})

test('on a phone the last sections are behind one more button', async () => {
  await page.viewport(390, 844)
  await open('/devices')
  await button('More').click()
  await page.getByRole('link', { name: 'Automations' }).click()
  expect(location.pathname).toBe('/automations')
  await expect.element(page.getByRole('heading', { name: 'Automations', level: 1 })).toBeVisible()
  await expect.element(page.getByRole('dialog')).not.toBeInTheDocument()
  // Also when one is there already.
  await button('More').click()
  await page.getByRole('dialog').getByRole('link', { name: 'Automations' }).click()
  await expect.element(page.getByRole('dialog')).not.toBeInTheDocument()
  await page.viewport(1470, 830)
})
