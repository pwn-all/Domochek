import { afterEach, expect, it, vi } from 'vitest'
import { setLang } from '../i18n'
import { localize } from '../i18n/server'
import { onPassword, request } from '../lib/api'
import { kindOf, catalogEntry } from '../lib/catalog'
import { capName, valueText } from '../lib/format'
import type { Capability, DeviceKind } from '../lib/types'
import { aboutText, browserName } from './access'

const memory = new Map<string, string>()
vi.stubGlobal('localStorage', { getItem: (k: string) => memory.get(k) ?? null, setItem: (k: string, v: string) => memory.set(k, v) })
vi.stubGlobal('document', { documentElement: {} })
afterEach(() => setLang('en'))

it('asks for the password once for several requests, and gives up when the person does', async () => {
  let confirmed = false, asked = 0
  vi.stubGlobal('fetch', async () => new Response(JSON.stringify(confirmed ? { ok: true } : { error: 'type your password again' }), { status: confirmed ? 200 : 428, headers: { 'content-type': 'application/json' } }))
  onPassword(async () => { asked++; await Promise.resolve(); return (confirmed = true) })
  expect(await Promise.all([request('GET', '/backup'), request('POST', '/users', {})])).toEqual([{ ok: true }, { ok: true }])
  expect(asked).toBe(1)
  confirmed = false
  onPassword(async () => false)
  await expect(request('GET', '/backup')).rejects.toThrow('Type your password again')
})

it('knows the names JavaScript has for itself from those of devices', () => {
  for (const name of ['constructor', '__proto__', 'toString', 'hasOwnProperty']) {
    expect(kindOf(name as DeviceKind)).toBe(kindOf('other'))
    expect(catalogEntry(name)).toBeUndefined()
    const cap = { id: name, name: '' } as Capability
    for (const lang of ['en', 'ru'] as const) {
      setLang(lang)
      expect(typeof capName(cap)).toBe('string')
      expect([valueText(cap, true), valueText({ ...cap, unit: name }, 5)].every((x) => typeof x === 'string')).toBe(true)
      expect(localize(name).toLowerCase()).toBe(name.toLowerCase())
    }
  }
})

it('says in words what the journal has kept', () => {
  expect(aboutText({ what: 'command', about: 'Front door: lock false' })).toBe('Front door: unlocked')
  expect(aboutText({ what: 'automation', about: 'Gate: position 40' })).toMatch(/^Gate: .* 40$/)
  expect(aboutText({ what: 'command', about: 'Hall: note: action "do_ope' })).toContain('Hall: note')
  expect(aboutText({ what: 'PUT /settings', about: 'httpsOnly, somethingNew' })).toBe('only encrypted connections, somethingNew')
  expect(aboutText({ what: 'POST /users', about: 'Ben: lock true' })).toBe('Ben: lock true')
  expect(browserName('Mozilla/5.0 (iPhone; CPU iPhone OS 26_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Mobile/15E148 Safari/604.1')).toBe('Safari, iPhone')
  expect(browserName('Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36 Edg/140.0')).toBe('Edge, Windows')
  expect(browserName('curl/8')).toBe('')
})
