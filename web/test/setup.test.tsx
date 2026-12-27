import { expect, test } from 'vitest'
import { commands, page } from 'vitest/browser'
import { put } from '../src/lib/api'
import { changeHome, useStore } from '../src/lib/store'
import { button, dialog, hub, instead, open, OWNER } from './app'

test('from an empty hub to a demo house', async () => {
  await commands.freshHub()
  await open('/')
  await page.getByLabelText('Your name').fill(OWNER.name)
  await page.getByLabelText('Password').first().fill(OWNER.password)
  await page.getByRole('button', { name: 'Continue' }).click()
  await page.getByRole('button', { name: /demo house/i }).click()
  await expect.element(page.getByText('Hi, Anna'), { timeout: 20_000 }).toBeVisible()
  expect(location.pathname).toBe('/')
})

const plan = async () => (await hub()).home.home!
test('the demo house does not replace a plan without asking', { timeout: 60_000 }, async () => {
  const mine = { ...(await plan()), name: 'Weeks of work' }
  await put('/home', { rev: (await hub()).home.rev, home: mine })
  await expect.poll(() => useStore.getState().home?.name).toBe('Weeks of work')
  await open('/setup')
  await page.getByRole('button', { name: /demo house/i }).click()
  // The grid may pay for its electricity. Water costs something all the same, but nobody has said how much.
  await put('/settings', { tariff: { ...(await hub()).settings.tariff, price: -0.02 } })
  await expect.element(page.getByText(/^The demo house will replace the plan that is here now/)).toBeVisible()
  await dialog().getByRole('button', { name: 'Cancel' }).click()
  expect((await plan()).name).toBe('Weeks of work')
  await page.getByRole('button', { name: /demo house/i }).click()
  await dialog().getByRole('button', { name: 'Look around a demo house' }).click()
  await expect.element(page.getByText('Hi, Anna'), { timeout: 20_000 }).toBeVisible()
  await expect.poll(async () => (await plan()).name).toBe('Demo house')
})

test('whoever closes the page in the middle keeps the new sheet, and nothing of the demo house', { timeout: 60_000 }, async () => {
  // A plan that stays keeps its devices, also one that was taken off it.
  await open('/setup')
  const home = useStore.getState().home!, all = (await hub()).devices.length
  changeHome({ ...home, levels: home.levels.map((l, i) => (i ? l : { ...l, placements: l.placements.slice(1) })) })
  await button('Go on with my plan').click()
  await button('The plan is ready').click()
  await button('Later').click()
  await expect.element(page.getByText('Hi, Anna'), { timeout: 20_000 }).toBeVisible()
  expect((await hub()).devices.length).toBe(all)

  await open('/setup')
  await button('Continue').click()
  await button('Draw the plan').click()
  await dialog().getByRole('button', { name: 'Draw anew' }).click()
  await expect.element(page.getByRole('heading', { name: 'Floor plan' })).toBeVisible()
  await expect.poll(async () => (await hub()).devices.length).toBe(0)
  expect((await plan()).name).toBe('My home')
  // Loaded anew, it leads back to what was drawn.
  changeHome({ ...useStore.getState().home!, name: 'Half done' })
  await expect.poll(async () => (await plan()).name).toBe('Half done')
  await open('/setup')
  await button('Go on with my plan').click()
  await expect.element(page.getByRole('heading', { name: 'Floor plan' })).toBeVisible()
  await button('The plan is ready').click()
  await expect.element(page.getByLabelText('Price per kWh')).toBeVisible()
  expect((await plan()).name).toBe('Half done')
})

test('an own home is drawn from a few answers, and what the hub refuses stays to be corrected', { timeout: 60_000 }, async () => {
  await open('/setup')
  await page.getByRole('radio', { name: 'Русский' }).click()
  await expect.element(page.getByRole('heading', { name: 'Что будем строить?' })).toBeVisible()
  await page.getByRole('radio', { name: 'English' }).click()
  await page.getByRole('radio', { name: /^Apartment/ }).click()
  await page.getByRole('radio', { name: /^House/ }).click()
  await page.getByLabelText('Name of the home').fill('Mill')
  await button('Continue').click()
  await page.getByRole('checkbox', { name: 'Attic' }).click()
  await button('Back').first().click()
  // What only a house can have does not stay with an apartment.
  await page.getByRole('radio', { name: /^Apartment/ }).click()
  await page.getByRole('radio', { name: /^House/ }).click()
  await button('Continue').click()
  await expect.element(page.getByRole('checkbox', { name: 'Attic' })).not.toBeChecked()
  await button('More').click()
  await button('More').click()
  await button('Fewer').click()
  await page.getByRole('radio', { name: 'Flat' }).click()
  await page.getByRole('checkbox', { name: 'Basement' }).click()
  await page.getByRole('checkbox', { name: 'Garage' }).click()
  await page.getByRole('radio', { name: 'An empty sheet' }).click()
  await page.getByRole('radio', { name: 'A ready outline' }).click()
  // Choosing the same kind of home again takes nothing back.
  const area = page.getByRole('slider', { name: /area/i })
  await area.fill('120')
  await button('Back').first().click()
  await page.getByRole('radio', { name: /^House/ }).click()
  await button('Continue').click()
  await expect.element(area).toHaveValue('120')
  await button('Draw the plan').click()
  // There is a plan already, and it may be hours of work.
  await dialog().getByRole('button', { name: 'Draw anew' }).click()
  await expect.element(page.getByRole('heading', { name: 'Floor plan' })).toBeVisible()
  await button('Back').first().click()
  await button('Draw the plan').click()
  await button('The plan is ready').click()
  await expect.poll(async () => (await plan()).levels.map((l) => l.kind)).toEqual(expect.arrayContaining(['basement', 'floor', 'floor']))
  expect(await plan()).toMatchObject({ name: 'Mill', roof: 'flat' })

  await page.getByLabelText('Price per kWh').fill('0.25')
  // Somebody else has chosen this meanwhile, and nobody has touched it here.
  await put('/settings', { currency: 'SEK' })
  await page.getByRole('switch', { name: /^Price depends on the time/ }).click()
  await page.getByLabelText('From').fill('')
  await button('Enter the house').click()
  await expect.poll(() => document.querySelector('.toasts')!.textContent).not.toBe('')
  await expect.element(page.getByLabelText('Price per kWh')).toHaveValue('0.25')
  await page.getByLabelText('From').fill('22:00')
  // Nobody leaves before the plan is on the hub: the virtual devices of the one before are still there.
  instead('/home', () => new Response('{}', { status: 500 }))
  changeHome({ ...useStore.getState().home!, name: 'Old mill' })
  await button('Enter the house').click()
  await expect.element(page.getByText(/^The hub does not have the plan yet/)).toBeVisible()
  expect(location.pathname).toBe('/setup')
  instead('/home', () => undefined)
  await button('Enter the house').click()
  await expect.element(page.getByText('Hi, Anna'), { timeout: 20_000 }).toBeVisible()
  expect((await hub()).settings).toMatchObject({ currency: 'SEK', tariff: { price: 0.25, zones: [{ from: '22:00' }] } })
})
