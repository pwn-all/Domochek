import { expect, it, vi } from 'vitest'

vi.stubGlobal('location', { pathname: '/', search: '' })
it('finds what belongs in a garden', async () => {
  const { matchKinds } = await import('./AddDevice')
  for (const word of ['освещение', 'фонарь', 'garden', 'улица']) expect(matchKinds(word), word).toContain('light')
  expect(matchKinds('полив')).toEqual(['sprinkler', 'planter'])
})
it('tells what a new device will not report', async () => {
  const { lacks } = await import('./AddDevice')
  const caps = (...ids: string[]) => ({ capabilities: ids.map((id) => ({ id, kind: 'number', name: id }) as never) })
  expect(lacks(caps('temperature', 'humidity'), caps('temperature', 'battery')).map((c) => c.id)).toEqual(['humidity'])
  expect(lacks(caps('temperature'), caps()), 'not known before it is connected').toEqual([])
})
