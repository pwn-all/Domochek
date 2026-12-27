// Where a fence stands: its runs between the gates and the posts that carry them. Shared by the plan and the 3D view.
import type { Opening, Wall } from './types'
import { wallLength } from './geometry'

const SPAN = 2.2

/** Stretches of the fence as distances from its `a`, gates left out. */
export function runsOf(w: Wall, openings: Opening[]): [number, number][] {
  const out: [number, number][] = [], end = wallLength(w)
  let from = 0
  for (const o of openings.filter((o) => o.wallId === w.id).sort((a, b) => a.offset - b.offset)) {
    if (o.offset - o.width / 2 - from > 0.02) out.push([from, o.offset - o.width / 2])
    from = o.offset + o.width / 2
  }
  if (end - from > 0.02) out.push([from, end])
  return out
}

export const postsOf = (w: Wall, openings: Opening[]): number[] =>
  runsOf(w, openings).flatMap(([a, b]) => { const n = Math.max(1, Math.round((b - a) / SPAN)); return Array.from({ length: n + 1 }, (_, i) => a + ((b - a) * i) / n) })
