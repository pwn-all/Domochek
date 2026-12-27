import { expect, test } from 'vitest'
import type { Energy } from '../lib/api'
import { origins, sources } from './EnergyPage'

test('what was used before there was a main meter is shown on its own', () => {
  const slot = { import: 0, export: 0, solar: 0, own: 0, charge: 0, discharge: 0, consumption: 0, fromSun: 0, fromBattery: 0, unmetered: 0, paid: 0, cost: 0, income: 0, saved: 0 }
  const of = (...buckets: object[]) => sources({ hasMeter: true, buckets: buckets.map((b) => ({ ...slot, ...b })) } as unknown as Energy).map((s) => [s.name, s.values])
  expect(of({ paid: 2, consumption: 2, unmetered: 2 }, { import: 3, paid: 3, consumption: 3 })).toContainEqual(['Without the main meter', [2, 0]])
  // Whatever was sold or stored, the columns of what was used add up to it.
  const used = (b: object) => origins({ hasMeter: true, buckets: [{ ...slot, ...b }] } as unknown as Energy).map((s) => [s.name, s.values[0]]).filter(([, v], i) => !i || v)
  expect(used({ import: 5, paid: 5, charge: 3, consumption: 2 })).toEqual([['From the grid', 2]])
  expect(used({ solar: 5, own: 5, charge: 3, discharge: 2, consumption: 4.3, fromSun: 2, fromBattery: 2 })).toEqual([['From the grid', 0.3], ['From the battery', 2], ['From the sun', 2]])
  expect(used({ paid: 2, consumption: 2, unmetered: 2 })).toEqual([['From the grid', 0], ['Without the main meter', 2]])
  // The chart leaves out what is empty, and has to know that there was a choice.
  expect(origins({ hasMeter: true, buckets: [{ ...slot, consumption: 4 }] } as unknown as Energy)).toHaveLength(4)
  expect(of({ import: 3, paid: 3 }).map(([name]) => name)).not.toContain('Without the main meter')
})
