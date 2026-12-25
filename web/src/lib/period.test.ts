import { expect, it } from 'vitest'
import { begin, daysIn, move, periodName, readPeriod } from './period'

it('steps through the calendar without losing a day', () => {
  expect([begin('month', '2026-03-31', -1), begin('day', '2024-02-29', 1), begin('year', '2026-07-09', -1)]).toEqual(['2026-02-01', '2024-03-01', '2025-01-01'])
  expect([begin('years', '2026-12-24'), begin('years', move('years', '2026-12-24', -1)), begin('years', '2026-12-24', 1)]).toEqual(['2022-01-01', '2017-01-01', '2027-01-01'])
  expect([periodName('years', '2026-12-24'), periodName('year', '2026-12-24'), periodName('month', '2026-12-24')]).toEqual(['2022–2026', '2026', 'December 2026'])
})

it('averages only over days that were counted', () => {
  expect(daysIn('month', '2026-11-10', '2026-12-24', '2020-01-01')).toBe(30)
  expect(daysIn('month', '2026-12-01', '2026-12-24', '2026-12-20')).toBe(5)
  expect(daysIn('years', '2026-12-24', '2026-12-24', null)).toBe(1)
})

it('takes the period from the address and nothing else', () => {
  expect(readPeriod('?span=year&at=2025-01-01')).toEqual({ span: 'year', at: '2025-01-01' })
  expect(readPeriod('?span=century&at=2025-99-01')).toEqual({ span: 'month', at: null })
})
