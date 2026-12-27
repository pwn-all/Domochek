import { expect, test } from 'vitest'
import { told } from './format'
import { dayOf, dayRange, joined, noticed, PAGE, pairsFor } from './footage'
import type { Footage } from './api'
import type { Device, Home } from './types'

const device = (id: string, name: string, kind: string) => ({ id, name, kind, capabilities: [], state: {} }) as unknown as Device
const devices = Object.fromEntries([device('c1', 'Front camera', 'camera'), device('c2', 'Eye', 'camera'), device('w', 'Leak sensor', 'leak'), device('b', 'Bathroom fan', 'fan'), device('n', 'Lamp', 'light')].map((d) => [d.id, d]))
const at = (deviceId: string, roomId: string | null) => ({ id: 'p' + deviceId, deviceId, roomId, anchor: { type: 'point', x: 1, y: 1, height: 0, on: roomId ? undefined : 'roof' } })
const home = { levels: [{ name: 'First floor', walls: [], rooms: [{ id: 'r', name: 'Bathroom' }], placements: [at('c2', 'r'), at('w', 'r'), at('b', 'r'), at('c1', null), { ...at('n', null), anchor: { type: 'point', x: 1, y: 1, height: 0 } }] }] } as unknown as Home

test('typed words become cameras and what they saw', () => {
  expect(pairsFor('front person', devices, home)).toEqual(['c1 person'])
  expect(pairsFor('bathroom', devices, home).every((p) => p.startsWith('c2 '))).toBe(true)
  expect(pairsFor('bathroom vehicle', devices, home)).toEqual(['c2 vehicle'])
  expect(pairsFor('elephant', devices, home)).toEqual([])
  // A camera that the owner has filed under something else goes on taking its pictures.
  const other = { ...devices.b!, id: 'o', name: 'Entrance', capabilities: [{ id: 'video', type: 'stream' }] } as Device
  expect(pairsFor('entrance person', { ...devices, o: other }, home)).toEqual(['o person'])
})

test('a day goes from midnight to midnight', () => {
  const [from, to] = dayRange('2026-12-31')
  expect([dayOf(from), dayOf(to - 1), dayOf(to)]).toEqual(['2026-12-31', '2026-12-31', '2027-01-01'])
})

test('a message says where it happened, once', () => {
  const say = (deviceId: string | null, body: string) => { const m = told({ title: 'Water detected', body, deviceId }, devices, home); return [m.text, m.place] }
  expect(say('w', 'Leak sensor')).toEqual(['Leak sensor', 'Bathroom'])
  expect(say('w', 'Come home')).toEqual(['Come home · Leak sensor', 'Bathroom'])
  expect(say('b', 'Bathroom fan')).toEqual(['Bathroom fan', ''])
  expect(say('c1', 'Front camera')).toEqual(['Front camera', 'Outside'])
  expect(say('w', 'Leak sensor, Bathroom')).toEqual(['Leak sensor, Bathroom', ''])
  expect(say('n', 'Lamp'), 'its room has no name yet').toEqual(['Lamp', 'First floor'])
  expect(say('gone', 'Old sensor')).toEqual(['Old sensor', ''])
  expect(say(null, '')).toEqual(['', ''])
})

test('after a pause the newest recordings are put before those already loaded', () => {
  const from = (id: number, n: number) => Array.from({ length: n }, (_, i) => ({ id: id - i }) as Footage)
  const first = joined(null, from(300, PAGE)), two = joined(first, from(200, PAGE), 201)
  expect([two.list.length, two.more]).toEqual([200, true])
  const back = joined(two, from(301, PAGE))
  expect([back.list.map((f) => f.id), back.more]).toEqual([from(301, 201).map((f) => f.id), true])
  expect(joined(two, from(900, PAGE)).list, 'a gap is loaded again from the top').toEqual(from(900, PAGE))
  expect(joined({ list: [{ ...first.list[0]!, id: 171 }, ...from(60, 60)], more: false }, from(170, PAGE)), 'a gap')
    .toMatchObject({ list: from(170, PAGE), more: true })
  expect(joined({ ...two, list: [{ ...first.list[0]!, id: 420 }, ...two.list] }, from(420, PAGE)), 'one that came by itself is no bridge').toEqual({ list: from(420, PAGE), more: true, top: 420 })
  const anew = joined(two, from(900, PAGE))
  expect([joined(anew, from(100, PAGE), 101), joined(anew, from(800, PAGE), 801).list.length], 'what was asked for behind the old end').toEqual([anew, 200])
  expect(joined(two, from(300, 3)), 'the rest was deleted').toEqual({ list: from(300, 3), more: false, top: 300 })
})

test('what is noticed meanwhile goes on top, and the one that knows more stays', () => {
  const f = (id: number, photo: boolean, clip: boolean) => ({ id, photo, clip }) as Footage
  expect(noticed([f(2, true, true), f(1, false, false)], [f(3, false, false), f(2, true, false), f(1, true, false)])).toEqual([f(3, false, false), f(2, true, true), f(1, true, false)])
  const seen = (label: string) => ({ ...f(1, true, true), label })
  expect([noticed([seen('person')], [seen('motion')]), noticed([seen('motion')], [seen('person')])], 'the better word stays').toEqual([[seen('person')], [seen('person')]])
})
