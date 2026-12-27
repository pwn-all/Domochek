// Calendar periods of the statistics. Dates are plain "2026-12-24" at the hub, so a phone in another time zone sees the same days.
import { locale } from '../i18n'

export const STATS = ['electricity', 'solar', 'water', 'gas'] as const
export type Stat = (typeof STATS)[number]
export const SPANS = ['day', 'month', 'year', 'years'] as const
export type Span = (typeof SPANS)[number]

const date = (y: number, m: number, d: number) => new Date(Date.UTC(y, m, d))
const parts = (iso: string) => iso.split('-').map(Number) as [number, number, number]
const text = (d: Date) => d.toISOString().slice(0, 10)

/** First day of the period this date is in, or of the one `by` periods later. */
export function begin(span: Span, at: string, by = 0): string {
  const [y, m, d] = parts(at)
  return text(span === 'day' ? date(y, m - 1, d + by) : span === 'month' ? date(y, m - 1 + by, 1) : date(span === 'year' ? y + by : y - 4 + by * 5, 0, 1))
}
/** A date inside the period `by` steps away. */
export const move = (span: Span, at: string, by: number): string => (span === 'years' ? `${parts(at)[0] + by * 5}-01-01` : begin(span, at, by))

export function periodName(span: Span, at: string): string {
  const [y, m, d] = parts(at)
  if (span === 'years') return `${y - 4}–${y}`
  if (span === 'year') return String(y)
  const name = date(y, m - 1, d).toLocaleDateString(locale(), { timeZone: 'UTC', month: 'long', year: 'numeric', ...(span === 'day' && { day: 'numeric' }) }).replace(' г.', '')
  return name[0]!.toUpperCase() + name.slice(1)
}

/** Days of the period that have been counted so far. */
export function daysIn(span: Span, at: string, today: string, since: string | null): number {
  const day = (s: string) => Date.parse(s) / 86_400_000
  return Math.max(1, Math.min(day(begin(span, at, 1)), day(today) + 1) - Math.max(day(begin(span, at)), day(since ?? today)))
}

/** The page address keeps the period, so going from water to gas or back does not lose it. */
export function readPeriod(search: string): { span: Span; at: string | null } {
  const q = new URLSearchParams(search), at = q.get('at'), span = q.get('span') as Span
  return { span: SPANS.includes(span) ? span : 'month', at: at && /^20\d\d-\d\d-\d\d$/.test(at) && !Number.isNaN(Date.parse(at)) ? at : null }
}
