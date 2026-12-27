import { beforeAll, beforeEach, describe, expect, test } from 'vitest'
import { page } from 'vitest/browser'
import * as THREE from 'three'
import { DEVICE_KINDS } from '../src/lib/catalog'
import { changeHome, useStore } from '../src/lib/store'
import { CONDITIONS } from '../src/lib/weather'
import type { DeviceKind, Id } from '../src/lib/types'
import { portrait } from '../src/scene/portrait'
import { withDevice } from '../src/scene/walls'
import { demo, open, until } from './app'
import { alive, carry, drag, drawn, mark, middle, motion, onHub, onPage, plan, rest, scene, tap, tapMark } from './draw'

const button = (name: string | RegExp) => page.getByRole('button', { name, exact: typeof name === 'string' })
const choose = (name: string) => page.getByRole('radio', { name }).click()
/** The device that stands in this place of the demo house. */
const of = (placement: Id) => { const s = useStore.getState(), p = s.home!.levels.flatMap((l) => l.placements).find((p) => p.id === placement); return s.devices[p!.deviceId!]! }
const run = async (show: string) => { const r = await fetch(`/api/automations/${show}/run`, { method: 'POST' }); if (!r.ok) throw new Error(await r.text()) }
const ready = () => until(() => alive() && mark('p:p-gate2') && !scene().internal.frames, 20_000)
const words = (key: string) => mark(key)?.textContent ?? ''

beforeAll(demo)
beforeEach(() => motion('reduce'))

describe('the house on the home page', () => {
  test('a floor is opened, a lamp in it is tapped, comes close and is switched on', async () => {
    await open('/')
    await ready()
    await choose('Ground floor')
    await rest()
    const far = scene().camera.position.clone(), was = of('p-lamp').state.on
    await tapMark('p:p-lamp')
    await expect.element(page.getByRole('heading', { name: of('p-lamp').name, exact: false })).toBeVisible()
    await rest()
    expect(scene().camera.position.distanceTo(far)).toBeGreaterThan(2)
    await button(was ? /Turn off/ : /Turn on/).click()
    await expect.poll(() => of('p-lamp').state.on).toBe(!was)
    await choose('Whole house')
    await choose('Ground floor')
    await expect.poll(() => mark('p:p-lamp')!.className.includes('is-on')).toBe(!was)
    // Upstairs, everything apart and the whole house again.
    await choose('First floor')
    await rest()
    expect(drawn('u1').length).toBeGreaterThan(0)
    await choose('Whole house')
    await button('Lift the floors apart').click()
    await rest()
    expect(drawn('i7').length, 'one looks into every floor').toBeGreaterThan(0)
  })

  test('the views say how warm it is, where the power goes and what is open', async () => {
    await open('/')
    await ready()
    await choose('Climate')
    await expect.poll(() => [...document.querySelectorAll('.mh-label')].some((e) => /°C$/.test(e.textContent!))).toBe(true)
    await choose('Energy')
    await expect.poll(() => words('hub')).toMatch(/\d k?W/)
    await choose('Security')
    await expect.poll(() => mark('p:p-lamp')!.className).toContain('is-quiet')
    expect(mark('p:p-door')!.className).not.toContain('is-quiet')
    await motion('no-preference')
    await choose('Energy')
    await expect.poll(() => words('hub')).toMatch(/\d k?W/)
  })

  test('a new device gets its place with a tap, and the hub knows it', async () => {
    await open('/')
    await ready()
    await button('Add a device').first().click()
    await choose('Inside')
    await rest()
    const before = plan().levels[0]!.placements.length
    await tap(onPage(new THREE.Vector3(4.9, 0, 5.8)))
    await page.getByRole('searchbox', { name: 'Search types' }).fill('smoke')
    await page.getByRole('button', { name: /smoke/i }).first().click()
    await button('Connect later').click()
    await expect.poll(() => plan().levels[0]!.placements.length).toBe(before + 1)
    expect((await onHub()).levels[0]!.placements.at(-1)).toMatchObject({ kind: 'smoke', deviceId: null, anchor: { type: 'point' } })
  })

  test('things are moved and turned right in the house', async () => {
    await open('/')
    await ready()
    await choose('Ground floor')
    await rest()
    await button('Move things').click()
    const car = () => plan().levels[0]!.items.find((i) => i.id === 'i20')!
    await rest()
    const was = car(), c = middle(drawn('i20')[0]!)
    await drag(onPage(c), onPage(c.clone().add(new THREE.Vector3(0, 0, 0.6))))
    await expect.poll(() => car().y).toBeGreaterThan(was.y + 0.3)
    await rest()
    await tap(onPage(middle(drawn('i20')[0]!)))
    await button('Turn right').click()
    await expect.poll(() => car().rot).not.toBe(was.rot)
    expect((await onHub()).levels[0]!.items.find((i) => i.id === 'i20')).toEqual(car())
    await button('Done').click()
    await expect.element(button('Move things')).toBeVisible()
  })

  test('a gate drive takes the gate that was drawn for it along', async () => {
    await open('/')
    await ready()
    const drive = plan().levels[0]!.placements.find((p) => p.id === 'p-gate2')!, gates = () => plan().levels[0]!.openings.filter((o) => o.wallId === 'f-s' && o.kind === 'garage')
    changeHome({ ...plan(), levels: plan().levels.map((l, i) => (i ? l : withDevice({ ...l, openings: l.openings.filter((o) => o.id !== 'o12') }, drive))) })
    expect(gates().map((o) => o.offset)).toEqual([4.3])
    await button('Move things').click()
    await rest()
    await carry('p:p-gate2', onPage(new THREE.Vector3(10.5, 1, 14)))
    await expect.poll(() => gates().map((o) => Math.round(o.offset))).toEqual([8])
    expect((await onHub()).levels[0]!.openings).toEqual(plan().levels[0]!.openings)
    // Without the drive nobody has asked for this gate.
    await button('Done').click()
    await open('/?visit=' + drive.deviceId)
    await button('Take off the plan').click()
    await expect.poll(gates).toEqual([])
  })
})

describe('the shows of the demo house', () => {
  test('all alarms: every danger is written over its place', async () => {
    await motion('no-preference')
    await open('/')
    await until(() => mark('p:p-smoke'), 20_000)
    await run('alarm-show')
    await expect.poll(() => words('p:p-smoke'), { timeout: 20_000 }).toBe('Smoke!')
    await expect.poll(() => words('p:p-gas-leak')).toBe('Gas!')
    await expect.poll(() => [...document.querySelectorAll('.is-danger')].map((e) => e.textContent)).toContain('Water!')
    // The leak has shut the water.
    await expect.poll(() => of('p-valve').state.on).toBe(false)
  })

  test('all at work: the appliances run and the robot leaves its dock', async () => {
    await motion('no-preference')
    await open('/')
    await until(() => mark('p:p-tv'), 20_000)
    await choose('Ground floor')
    await run('device-show')
    await expect.poll(() => of('p-vacuum').state.status, { timeout: 20_000 }).toBe('cleaning')
    await expect.poll(() => of('p-tv').state.on).toBe(true)
    await until(() => drawn('p-vacuum').some((o) => o.userData.moves))
    const robot = () => middle(drawn('p-vacuum').find((o) => o.userData.moves)!), from = robot()
    await expect.poll(() => robot().distanceTo(from), { timeout: 20_000 }).toBeGreaterThan(0.3)
  })

  test('all weather: the sky changes with what the station says', async () => {
    await open('/')
    await until(() => mark('p:p-weather'), 20_000)
    await run('weather-show')
    await expect.poll(() => CONDITIONS.includes(of('p-weather').state.condition as never), { timeout: 20_000 }).toBe(true)
  })
})

test('every kind of device has a picture of its own for its card', () => {
  const kinds = Object.keys(DEVICE_KINDS) as DeviceKind[], shots = kinds.map((k) => portrait(k))
  expect(shots.filter((s) => !s?.startsWith('data:image/png'))).toEqual([])
  expect(new Set(shots).size).toBeGreaterThan(kinds.length * 0.8)
  expect(portrait(kinds[0]!)).toBe(shots[0])
})
