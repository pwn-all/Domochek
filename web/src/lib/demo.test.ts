import { expect, it } from 'vitest'
import { leftovers } from './demo'
import { sampleHome } from './sample'
import type { Device } from './types'

it('a replaced plan leaves its virtual devices behind, and only those', () => {
  const device = (id: string, adapter: string) => [id, { id, adapter } as Device] as const
  const home = sampleHome()
  home.levels[0]!.placements[0]!.deviceId = 'placed'
  const devices = Object.fromEntries([device('placed', 'demo'), device('old', 'demo'), device('real', 'shelly')])
  expect(leftovers(home, devices)).toEqual(['old'])
})
