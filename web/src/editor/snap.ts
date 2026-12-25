// Where the pencil lands: existing corners first, then walls, then the 0/45/90° directions, then the 5 cm grid.
import { dist, distToSegment, pointOnWall, projectOnWall, rad, segmentHit, wallLength, wallReach } from '../lib/geometry'
import type { Pt, Wall } from '../lib/types'
import { grid, gridPt } from './ops'

export interface Snap {
  p: Pt
  /** 'corner' and 'wall' join existing walls; 'axis' is held by a direction or by alignment with another corner. */
  kind: 'corner' | 'wall' | 'axis' | 'grid'
  /** Lines to draw so the user sees why the point is where it is. */
  guides: [Pt, Pt][]
}

/** `tol` is the catch radius in metres; `from` is the previous point of the wall being drawn; `extra` are more corners to catch. */
export function snapPoint(walls: Wall[], p: Pt, tol: number, from?: Pt, extra: Pt[] = []): Snap {
  const corners = [...walls.flatMap((w) => [w.a, w.b]), ...extra]
  const corner = corners.filter((c) => dist(c, p) < tol).sort((a, b) => dist(a, p) - dist(b, p))[0]
  if (corner) return { p: corner, kind: 'corner', guides: [] }

  let dir: Pt | undefined
  if (from && dist(from, p) > 1e-6) {
    const a = Math.atan2(p.y - from.y, p.x - from.x), s = Math.round(a / (Math.PI / 4)) * (Math.PI / 4)
    if (Math.abs(a - s) < rad(7)) dir = { x: Math.cos(s), y: Math.sin(s) }
  }

  // A wall is caught anywhere on its drawn body, however small `tol` is: stopping at its face would leave the room open.
  const reach = (w: Wall) => Math.max(tol, wallReach(w))
  const wall = walls.filter((w) => distToSegment(p, w.a, w.b) < reach(w)).sort((a, b) => distToSegment(p, a.a, a.b) - distToSegment(p, b.a, b.b))[0]
  if (wall) {
    const hit = from && dir && segmentHit(from, { x: from.x + dir.x, y: from.y + dir.y }, wall.a, wall.b)
    if (from && dir && hit && hit.t > 0 && hit.u >= 0 && hit.u <= 1) {
      const q = { x: from.x + dir.x * hit.t, y: from.y + dir.y * hit.t }
      if (dist(q, p) < reach(wall) * 2) return { p: q, kind: 'wall', guides: [[from, q]] }
    }
    const offset = Math.min(wallLength(wall), grid(projectOnWall(wall, p).offset))
    return { p: pointOnWall(wall, offset), kind: 'wall', guides: [] }
  }

  if (from && dir) {
    const raw = (p.x - from.x) * dir.x + (p.y - from.y) * dir.y
    let len = grid(raw), guide: Pt | undefined
    // Stop level with another corner if one is close, staying on the held direction.
    for (const c of corners)
      for (const axis of ['x', 'y'] as const) {
        if (Math.abs(dir[axis]) < 0.1) continue
        const t = (c[axis] - from[axis]) / dir[axis]
        if (t > 0 && Math.abs(t - raw) < Math.min(tol, guide ? Math.abs(len - raw) : tol)) (len = t), (guide = c)
      }
    const q = { x: from.x + dir.x * len, y: from.y + dir.y * len }
    return { p: q, kind: 'axis', guides: guide ? [[from, q], [guide, q]] : [[from, q]] }
  }

  const q = gridPt(p)
  const guides: [Pt, Pt][] = []
  for (const axis of ['x', 'y'] as const) {
    const c = corners.filter((c) => Math.abs(c[axis] - p[axis]) < tol).sort((a, b) => Math.abs(a[axis] - p[axis]) - Math.abs(b[axis] - p[axis]))[0]
    if (!c) continue
    q[axis] = c[axis]
    guides.push([c, q])
  }
  return { p: q, kind: guides.length ? 'axis' : 'grid', guides }
}
