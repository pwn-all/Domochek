import { expect, test } from 'vitest'
import type { Capability, Device } from '../lib/types'
import { groupNote } from './Widgets'

test('a television that only tells whether it is on counts as well', () => {
  const tv = (id: string, on: boolean, writable: boolean) => ({ id, name: id, kind: 'tv', online: true, capabilities: [{ id: 'on', type: 'bool', writable }], state: { on } }) as unknown as Device
  const note = (...list: Device[]) => groupNote('tv', list, null)
  expect(note(tv('a', true, true), tv('b', true, false))).toBe(note(tv('a', true, true)))
  expect(note(tv('a', true, true), tv('b', false, false))).not.toBe(note(tv('a', true, true)))
  expect([note(tv('b', true, false)), note(tv('b', false, false))], 'and alone').toEqual([expect.stringMatching(/1/), note(tv('a', false, true))])
  const player = { ...tv('c', false, false), capabilities: [{ id: 'status', type: 'text' }], state: { status: 'playing' } } as Device
  expect(note(tv('a', false, true), player), 'one that has no word for off plays').toMatch(/1/)
})
test('a dimmer that only tells how bright it is counts as well', () => {
  const lamp = (id: string, on: boolean) => ({ id, name: id, kind: 'light', online: true, capabilities: [{ id: 'on', type: 'bool', writable: true }], state: { on } }) as unknown as Device
  const dimmer = (brightness: number | null) => ({ ...lamp('dimmer', false), capabilities: [{ id: 'brightness', type: 'number', writable: true }], state: { brightness } }) as unknown as Device
  const note = (...list: Device[]) => groupNote('light', list, null), all = note(lamp('a', true))
  expect([note(lamp('a', true), dimmer(40)), note(dimmer(40))]).toEqual([all, all])
  expect(note(lamp('a', true), dimmer(0)), 'it is dark').toMatch(/1/)
  expect([note(lamp('a', false), dimmer(0)), note(dimmer(0))]).toEqual([note(lamp('a', false)), note(lamp('a', false))])
  expect(note(lamp('a', false), dimmer(null)), 'nobody knows').not.toBe(note(lamp('a', false)))
})
test('loudspeakers that only say what they do are heard as well', () => {
  const on: Capability = { id: 'on', type: 'bool', writable: true }, status: Capability = { id: 'status', type: 'text' }
  const one = (id: string, capabilities: Capability[], state: Device['state']) => ({ id, name: id, kind: 'media', online: true, capabilities, state }) as unknown as Device
  const heos = (status_: string) => one('heos', [status], { status: status_ }), denon = one('denon', [on], { on: false })
  const note = (...list: Device[]) => groupNote('media', list, null)
  expect(note(heos('playing'))).toBe(note(heos('playing'), denon))
  expect(note(heos('playing'))).toMatch(/1/)
  expect(note(heos('stopped'), denon)).toBe(note(denon))
  expect(note(heos('paused')), 'a song that was paused is not switched off').toMatch(/1/)
})
