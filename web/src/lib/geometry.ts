// Plan geometry shared by the 2D editor and the 3D scene. Pure functions, metres and degrees.
import type { Home, Id, Level, Opening, Placement, Pt, Room, Wall } from './types'

const EPS = 0.01

export const dist = (a: Pt, b: Pt) => Math.hypot(a.x - b.x, a.y - b.y)
export const lerp = (a: Pt, b: Pt, t: number): Pt => ({ x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t })
export const rad = (deg: number) => (deg * Math.PI) / 180
export const deg = (r: number) => (r * 180) / Math.PI
/** Unit vector for a plan heading: 0° = plan-down (+y), clockwise on screen. */
export const heading = (d: number): Pt => ({ x: -Math.sin(rad(d)), y: Math.cos(rad(d)) })

export const wallLength = (w: Wall) => dist(w.a, w.b)
export const wallDir = (w: Wall): Pt => {
  const l = wallLength(w) || 1
  return { x: (w.b.x - w.a.x) / l, y: (w.b.y - w.a.y) / l }
}
/** Unit normal pointing to the left of a→b as seen on screen (y down). */
export const wallNormal = (w: Wall): Pt => {
  const d = wallDir(w)
  return { x: d.y, y: -d.x }
}
export const pointOnWall = (w: Wall, offset: number): Pt => {
  const d = wallDir(w)
  return { x: w.a.x + d.x * offset, y: w.a.y + d.y * offset }
}
/** Closest point of the wall's centre line: `offset` is clamped to the wall, `side` tells which face `p` is on. */
export function projectOnWall(w: Wall, p: Pt): { offset: number; distance: number; side: 1 | -1 } {
  const d = wallDir(w)
  const n = wallNormal(w)
  const v = { x: p.x - w.a.x, y: p.y - w.a.y }
  const offset = Math.max(0, Math.min(wallLength(w), v.x * d.x + v.y * d.y))
  return { offset, distance: dist(p, pointOnWall(w, offset)), side: v.x * n.x + v.y * n.y >= 0 ? 1 : -1 }
}

/** In a corner: `c`, a thing `width` wide and `depth` deep with its back to `behind`, moved along until its sides keep off the other walls.
 *  `from`: where it was brought to, which tells on which side of a slanting wall it is to stay. */
export function offSides(walls: Wall[], behind: Wall, c: Pt, width: number, depth: number, from: Pt): Pt {
  const b = wallDir(behind), n = wallNormal(behind)
  for (const o of walls) {
    // Seen from the thing: `u` along the wall behind it, `v` away from that.
    const [p, q, f] = [o.a, o.b, from].map((e) => ({ u: (e.x - c.x) * b.x + (e.y - c.y) * b.y, v: (e.x - c.x) * n.x + (e.y - c.y) * n.y })) as [Record<'u' | 'v', number>, Record<'u' | 'v', number>, Record<'u' | 'v', number>]
    const across = Math.abs(p.v - q.v) / wallLength(o)
    if (o === behind || across < 0.2) continue
    // The part of it that stands beside the thing.
    const low = Math.min(p.v, q.v), high = Math.max(p.v, q.v), near = Math.max(low, -depth / 2), far = Math.min(high, depth / 2)
    if (far - near < 0.01) continue
    const [s, e, side] = [near, far, Math.min(high, Math.max(low, f.v))].map((v) => p.u + ((v - p.v) / (q.v - p.v)) * (q.u - p.u)) as [number, number, number], keep = width / 2 + o.thickness / 2 / across
    const push = side < f.u ? Math.max(0, Math.max(s, e) + keep) : Math.min(0, Math.min(s, e) - keep)
    c = { x: c.x + b.x * push, y: c.y + b.y * push }
  }
  return c
}

export function polygonArea(poly: Pt[]): number {
  let s = 0
  for (let i = 0; i < poly.length; i++) {
    const a = poly[i]!, b = poly[(i + 1) % poly.length]!
    s += a.x * b.y - b.x * a.y
  }
  return s / 2
}

export function pointInPolygon(p: Pt, poly: Pt[]): boolean {
  let inside = false
  for (let i = 0, j = poly.length - 1; i < poly.length; j = i++) {
    const a = poly[i]!, b = poly[j]!
    if (a.y > p.y !== b.y > p.y && p.x < ((b.x - a.x) * (p.y - a.y)) / (b.y - a.y) + a.x) inside = !inside
  }
  return inside
}

/** Centre of the largest circle that fits, on a coarse grid: a good spot for a label in an L-shaped room. Always a place inside. */
export function labelPoint(poly: Pt[], without: Pt[][] = []): Pt {
  const edges = [poly, ...without].flatMap((q) => q.map((a, i) => [a, q[(i + 1) % q.length]!] as const))
  const xs = poly.map((p) => p.x), ys = poly.map((p) => p.y)
  const x0 = Math.min(...xs), x1 = Math.max(...xs), y0 = Math.min(...ys), y1 = Math.max(...ys)
  let best: Pt = { x: (x0 + x1) / 2, y: (y0 + y1) / 2 }, bestD = -1
  const N = 14, take = (p: Pt) => {
    const d = Math.min(...edges.map(([a, b]) => distToSegment(p, a, b)))
    if (d > bestD + 1e-6) (bestD = d), (best = p)
  }
  for (let i = 1; i < N; i++)
    for (let j = 1; j < N; j++) {
      const p = { x: x0 + ((x1 - x0) * i) / N, y: y0 + ((y1 - y0) * j) / N }
      if (pointInPolygon(p, poly) && !without.some((q) => pointInPolygon(p, q))) take(p)
    }
  if (bestD > 0) return best
  // A long corridor slips through the grid: then the middle of every stretch inside, half-way between one corner and the next.
  const rows = edges.map(([a]) => a.y).sort((a, b) => a - b)
  for (const [i, from] of rows.slice(0, -1).entries()) {
    const y = (from + rows[i + 1]!) / 2
    const cuts = edges.flatMap(([a, b]) => (a.y > y !== b.y > y ? [a.x + ((b.x - a.x) * (y - a.y)) / (b.y - a.y)] : [])).sort((a, b) => a - b)
    for (let k = 1; k < cuts.length; k += 2) take({ x: (cuts[k - 1]! + cuts[k]!) / 2, y })
  }
  return best
}

export function distToSegment(p: Pt, a: Pt, b: Pt): number {
  const l2 = (b.x - a.x) ** 2 + (b.y - a.y) ** 2
  const t = l2 ? Math.max(0, Math.min(1, ((p.x - a.x) * (b.x - a.x) + (p.y - a.y) * (b.y - a.y)) / l2)) : 0
  return dist(p, lerp(a, b, t))
}

export function segmentHit(a: Pt, b: Pt, c: Pt, d: Pt): { t: number; u: number } | null {
  const r = { x: b.x - a.x, y: b.y - a.y }, s = { x: d.x - c.x, y: d.y - c.y }
  const den = r.x * s.y - r.y * s.x
  if (Math.abs(den) < 1e-9) return null
  const q = { x: c.x - a.x, y: c.y - a.y }
  return { t: (q.x * s.y - q.y * s.x) / den, u: (q.x * r.y - q.y * r.x) / den }
}

export interface Contour {
  /** Stable while the contour's walls stay: the label's id, or one derived from the level and all corner points. */
  id: Id
  /** Wall centre lines, clockwise on screen. */
  polygon: Pt[]
  /** Outlines of what stands free inside: rooms of their own, which take their part of its floor. */
  holes: Pt[][]
  /** Square metres without the holes, measured to the centre lines. */
  area: number
  label?: Room
}

/** How far from a wall's centre line something still looks like touching it: a little beyond its face. */
export const wallReach = (w: Wall) => w.thickness / 2 + 0.1

/** The walls that an end of `w` stands on, and where. A wall drawn up to another one's face looks joined, so it counts as joined: its end reaches the centre line. */
export function standsOn(walls: Wall[], w: Wall, end: 'a' | 'b'): { wall: Wall; at: Pt }[] {
  const p = w[end], from = w[end === 'a' ? 'b' : 'a'], others = walls.filter((o) => o !== w)
  const exact = others.filter((o) => distToSegment(p, o.a, o.b) < EPS)
  if (exact.length || dist(p, from) < EPS) return exact.map((wall) => ({ wall, at: p }))
  const near = others.flatMap((wall) => {
    const hit = distToSegment(p, wall.a, wall.b) < wallReach(wall) ? segmentHit(from, p, wall.a, wall.b) : null
    return hit && hit.t > 0 && hit.u >= 0 && hit.u <= 1 ? [{ wall, at: lerp(from, p, hit.t) }] : []
  }).sort((a, b) => dist(a.at, p) - dist(b.at, p))[0]
  // At a very flat angle the lines meet far away, and the wall was not meant to get there.
  return near && dist(near.at, p) < 0.6 ? [near] : []
}

/** It hangs on others by one end only, and nothing leans on it. */
const dangles = (walls: Wall[], w: Wall) => (['a', 'b'] as const).some((end) => {
  const tip = w[end], root = w[end === 'a' ? 'b' : 'a']
  return walls.every((o) => {
    if (o === w) return true
    const hit = segmentHit(w.a, w.b, o.a, o.b), crossed = hit && hit.t > 0 && hit.t < 1 && hit.u >= 0 && hit.u <= 1 && dist(lerp(w.a, w.b, hit.t), root) > EPS
    return !crossed && distToSegment(tip, o.a, o.b) >= wallReach(o) && [o.a, o.b].every((p) => dist(p, root) < EPS || distToSegment(p, w.a, w.b) >= wallReach(w))
  })
})
/** Without those that lead nowhere: such a wall does not keep another one, which ends where it begins, from reaching the third. */
export function firmWalls(walls: Wall[]): Wall[] {
  let firm = walls
  for (let n = -1; n !== firm.length; ) (n = firm.length), (firm = firm.filter((w) => !dangles(firm, w)))
  return firm
}
function joined(walls: Wall[]): Wall[] {
  const firm = firmWalls(walls)
  return walls.map((w) => ({ ...w, a: standsOn(firm, w, 'a')[0]?.at ?? w.a, b: standsOn(firm, w, 'b')[0]?.at ?? w.b }))
}

/** Splits walls where they meet or cross, then walks the faces of the resulting planar graph. */
function faces(drawn: Wall[]): { inner: Pt[][]; outer: Pt[][] } {
  const walls = joined(drawn)
  const nodes: Pt[] = []
  const node = (p: Pt) => {
    let i = nodes.findIndex((n) => dist(n, p) < EPS)
    if (i < 0) i = nodes.push({ ...p }) - 1
    return i
  }
  const adj = new Map<number, Set<number>>()
  const link = (i: number, j: number) => {
    if (i === j) return
    if (!adj.has(i)) adj.set(i, new Set())
    if (!adj.has(j)) adj.set(j, new Set())
    adj.get(i)!.add(j)
    adj.get(j)!.add(i)
  }
  for (const w of walls) {
    const len = wallLength(w)
    if (len < EPS) continue
    const cuts = [0, 1]
    for (const o of walls) {
      if (o === w) continue
      const hit = segmentHit(w.a, w.b, o.a, o.b)
      const tol = EPS / (wallLength(o) || 1)
      if (hit && hit.u >= -tol && hit.u <= 1 + tol && hit.t > 0 && hit.t < 1) cuts.push(hit.t)
      // Collinear overlaps have no crossing point: cut at the other wall's ends instead.
      if (!hit)
        for (const e of [o.a, o.b])
          if (distToSegment(e, w.a, w.b) < EPS) cuts.push(dist(w.a, e) / len)
    }
    cuts.sort((a, b) => a - b)
    for (let i = 1; i < cuts.length; i++) link(node(lerp(w.a, w.b, cuts[i - 1]!)), node(lerp(w.a, w.b, cuts[i]!)))
  }
  // Walls that lead nowhere do not bound a room.
  for (let again = true; again; ) {
    again = false
    for (const [i, s] of adj)
      if (s.size === 1) {
        adj.get([...s][0]!)!.delete(i)
        adj.delete(i)
        again = true
      } else if (s.size === 0) adj.delete(i)
  }
  const order = new Map<number, number[]>()
  for (const [i, s] of adj) {
    const o = nodes[i]!
    order.set(i, [...s].sort((a, b) => Math.atan2(nodes[a]!.y - o.y, nodes[a]!.x - o.x) - Math.atan2(nodes[b]!.y - o.y, nodes[b]!.x - o.x)))
  }
  const seen = new Set<string>()
  const inner: Pt[][] = [], outer: Pt[][] = []
  for (const [i, ns] of order)
    for (const j of ns) {
      if (seen.has(`${i}>${j}`)) continue
      const loop: number[] = []
      let a = i, b = j
      while (!seen.has(`${a}>${b}`)) {
        seen.add(`${a}>${b}`)
        loop.push(a)
        const around = order.get(b)!
        const next = around[(around.indexOf(a) - 1 + around.length) % around.length]!
        ;[a, b] = [b, next]
      }
      const shape = (l: number[]) => simplify(l.map((k) => nodes[k]!))
      const poly = shape(loop)
      if (polygonArea(poly) > 0.05) inner.push(poly)
      else for (const part of apart(loop).map(shape)) if (polygonArea(part) < -0.05) outer.push(part.reverse())
    }
  return { inner, outer }
}

/** Buildings that touch at a corner or hang together by one wall are walked round in one go: cut the walk where it meets itself, or a roof would span the yard between them. */
function apart(loop: number[]): number[][] {
  const out: number[][] = [], path: number[] = []
  for (const k of loop) {
    const i = path.indexOf(k)
    if (i >= 0) out.push(path.splice(i))
    path.push(k)
  }
  return [...out, path]
}

/** Drops points in the middle of a straight run. */
function simplify(poly: Pt[]): Pt[] {
  return poly.filter((p, i) => {
    const a = poly[(i - 1 + poly.length) % poly.length]!, b = poly[(i + 1) % poly.length]!
    return Math.abs((p.x - a.x) * (b.y - p.y) - (p.y - a.y) * (b.x - p.x)) > 1e-6
  })
}

/** The walls of the building, without the fences round it. */
export const houseWalls = (walls: Wall[]) => (walls.some((w) => w.fence) ? walls.filter((w) => !w.fence) : walls)
/** How high something can hang on a wall: a fence ends lower than a house. */
export const reachOf = (w: Wall | undefined, height: number) => Math.min(height, w?.fence ?? Infinity)

const isWithin = (poly: Pt[], around: Pt[]) => poly.every((p) => pointInPolygon(p, around))

/** Closed contours of the level, each with the label whose anchor lies inside. */
export function contours(level: Pick<Level, 'walls' | 'rooms'> & { id?: Id }): Contour[] {
  const { inner, outer } = faces(houseWalls(level.walls))
  const list: Contour[] = inner.map((polygon) => ({
    id: ['c' + (level.id ?? ''), ...polygon.map((p) => `${Math.round(p.x * 10)}_${Math.round(p.y * 10)}`).sort()].join('-'),
    polygon,
    holes: [],
    area: polygonArea(polygon),
  }))
  for (const island of outer) {
    const size = polygonArea(island)
    // The smallest one all round it. Its own rooms are no larger than it is.
    const [c] = list.filter((c) => polygonArea(c.polygon) > size + EPS && isWithin(island, c.polygon)).sort((a, b) => polygonArea(a.polygon) - polygonArea(b.polygon))
    if (c) c.holes.push(island), (c.area -= size)
  }
  for (const r of level.rooms) {
    const c = contourAt(list, r.anchor)
    if (c && !c.label) (c.label = r), (c.id = r.id)
  }
  return list
}

export type Floor = Pick<Contour, 'polygon' | 'holes'>
/** Whether a place is in the room, and not in one that stands inside it. */
export const covers = (c: Floor, p: Pt): boolean => pointInPolygon(p, c.polygon) && !c.holes.some((h) => pointInPolygon(p, h))
export const contourAt = (list: Contour[], p: Pt): Contour | undefined => list.find((c) => covers(c, p))
/** Where the name of a room belongs. */
export const spotIn = (c: Floor): Pt => labelPoint(c.polygon, c.holes)
/** The middle of the room when that is a good place for a label, otherwise the roomiest spot. */
export function labelSpot(room: Floor): Pt {
  const poly = room.polygon
  const c = { x: poly.reduce((s, p) => s + p.x, 0) / poly.length, y: poly.reduce((s, p) => s + p.y, 0) / poly.length }
  const clear = (p: Pt) => Math.min(...[poly, ...room.holes].flatMap((q) => q.map((a, i) => distToSegment(p, a, q[(i + 1) % q.length]!))))
  const roomy = spotIn(room)
  return covers(room, c) && clear(c) > clear(roomy) * 0.7 ? c : roomy
}

/** Outer boundary of each separate building on the level (house, detached garage), along wall centre lines. What stands inside another one is no building. */
export function footprints(level: Pick<Level, 'walls'>): Pt[][] {
  const { outer } = faces(houseWalls(level.walls))
  return outer.filter((f) => !outer.some((o) => o !== f && isWithin(f, o)))
}

/** The wall's body on the plan with mitred corners: [a-left, a, a-right, b-right, b, b-left], left/right of a→b. */
export function wallOutline(w: Wall, walls: Wall[]): Pt[] {
  const end = (at: Pt, from: Pt): [Pt, Pt] => {
    // Looking outwards along the wall from `from` to `at`: corners on its left and right.
    const d = { x: (at.x - from.x) / (dist(at, from) || 1), y: (at.y - from.y) / (dist(at, from) || 1) }
    const half = w.thickness / 2
    const L = { x: at.x + d.y * half, y: at.y - d.x * half }
    const R = { x: at.x - d.y * half, y: at.y + d.x * half }
    const others = walls
      .filter((o) => o !== w && wallLength(o) > EPS && (dist(o.a, at) < EPS || dist(o.b, at) < EPS))
      .map((o) => {
        const far = dist(o.a, at) < EPS ? o.b : o.a
        const l = dist(far, at)
        const v = { x: (far.x - at.x) / l, y: (far.y - at.y) / l }
        // Angle from this wall's own body, clockwise on screen, in (0, 2π).
        let a = Math.atan2(d.y * v.x - d.x * v.y, -d.x * v.x - d.y * v.y)
        if (a <= 1e-6) a += 2 * Math.PI
        return { v, a, half: o.thickness / 2 }
      })
      .sort((a, b) => a.a - b.a)
    if (!others.length) return [L, R]
    const meet = (p: Pt, o: { v: Pt; half: number }, sign: 1 | -1, limit: number): Pt => {
      const q = { x: at.x + sign * o.v.y * o.half, y: at.y - sign * o.v.x * o.half }
      const den = d.x * o.v.y - d.y * o.v.x
      // Straight on into the next wall they overlap by a hair: ends that only touch let a dotted line shine through in 3D.
      if (Math.abs(den) < 0.05) return d.x * o.v.x + d.y * o.v.y > 0 ? { x: p.x + d.x * 0.006, y: p.y + d.y * 0.006 } : p
      const t = ((q.x - p.x) * o.v.y - (q.y - p.y) * o.v.x) / den
      const c = { x: p.x + d.x * t, y: p.y + d.y * t }
      return dist(c, at) > limit ? p : c
    }
    const limit = (h: number) => Math.max(half, h) * 4
    const first = others[0]!, last = others[others.length - 1]!
    return [meet(L, first, 1, limit(first.half)), meet(R, last, -1, limit(last.half))]
  }
  const [bl, br] = end(w.b, w.a)
  const [ar, al] = end(w.a, w.b)
  return [al, w.a, ar, br, w.b, bl]
}

/** Absolute position of a placement on its level; `rot` is the facing heading (see `heading`). Null if its wall is gone. */
export function placementPose(level: Level, p: Placement): { x: number; y: number; height: number; rot: number } | null {
  // A smoke detector hangs from the ceiling there is.
  if (p.anchor.type === 'point') return { ...p.anchor, height: p.kind === 'smoke' && !p.anchor.on ? Math.min(p.anchor.height, level.height - 0.02) : p.anchor.height, rot: p.rot }
  const { wallId, offset, height, side } = p.anchor
  const w = level.walls.find((w) => w.id === wallId)
  if (!w) return null
  const c = pointOnWall(w, Math.min(offset, wallLength(w))), n = wallNormal(w), k = (w.thickness / 2) * side
  return { x: c.x + n.x * k, y: c.y + n.y * k, height, rot: deg(Math.atan2(-n.x * side, n.y * side)) + p.rot }
}

/** Where a camera sees somebody who stands there: walls and closed doors block it, fences lower than the camera and windows that begin below it do not. */
export function visibility(level: Level, at: Pt & { height?: number }, rot: number, fov: number, range: number, rays = 72): Pt[] {
  const over = at.height ?? 0, eye = at.height ?? Infinity
  const origin = { x: at.x + heading(rot).x * 0.02, y: at.y + heading(rot).y * 0.02 }
  const poly: Pt[] = [at]
  // A corner is shut also where one wall is drawn only up to the face of the other.
  const walls = joined(level.walls)
  for (let i = 0; i <= rays; i++) {
    const h = heading(rot - fov / 2 + (fov * i) / rays)
    const far = { x: origin.x + h.x * range, y: origin.y + h.y * range }
    let t = 1
    for (const [k, w] of walls.entries()) {
      if (w.fence && over >= w.fence) continue
      const hit = segmentHit(origin, far, w.a, w.b)
      if (!hit || hit.t < 0 || hit.t > t || hit.u < 0 || hit.u > 1) continue
      const start = level.walls[k]!.a, d = wallDir(w), at = hit.u * wallLength(w) + (w.a.x - start.x) * d.x + (w.a.y - start.y) * d.y
      if (level.openings.some((o) => o.wallId === w.id && o.kind === 'window' && eye > o.sill && Math.abs(o.offset - at) < o.width / 2)) continue
      t = hit.t
    }
    poly.push(lerp(origin, far, t))
  }
  return poly
}

/** The stretches of `w`, in metres along it, that other walls take up with their whole thickness, and whether they do so at a corner. One that runs beside it takes none, and neither does a fence at a house. */
function takenOf(walls: Wall[], w: Wall): { from: number; to: number; corner: boolean }[] {
  const d = wallDir(w), n = wallNormal(w), half = w.thickness / 2, len = wallLength(w)
  return walls.flatMap((x) => {
    const hit = x === w || (x.fence && !w.fence) ? null : segmentHit(w.a, w.b, x.a, x.b)
    if (!hit) return []
    const [a, b] = (['a', 'b'] as const).map((end) => standsOn([w], x, end)[0]?.at ?? x[end]) as [Pt, Pt], m = wallNormal(x), k = x.thickness / 2
    // Its outline seen along `w`: u the way along it, v the way across.
    const body = ([[a, k], [b, k], [b, -k], [a, -k]] as const).map(([p, s]) => ({ x: p.x + m.x * s - w.a.x, y: p.y + m.y * s - w.a.y })).map((p) => ({ u: p.x * d.x + p.y * d.y, v: p.x * n.x + p.y * n.y }))
    const at = body.flatMap((p, i) => {
      const q = body[(i + 1) % 4]!
      return [...(Math.abs(p.v) <= half ? [p.u] : []), ...[-half, half].flatMap((v) => (p.v < v !== q.v < v ? [p.u + ((q.u - p.u) * (v - p.v)) / (q.v - p.v)] : []))]
    })
    const from = Math.min(...at), to = Math.max(...at)
    return at.length ? [{ from, to, corner: (from < EPS || to > len - EPS) && Math.min(hit.t, 1 - hit.t) * len <= k }] : []
  })
}

/** Another wall ends in the opening or runs through it. A corner is no such place, unless that is asked for too: a thick wall there may reach into the opening. */
export function blocked(walls: Wall[], o: Opening, corners = false): boolean {
  const w = walls.find((w) => w.id === o.wallId)
  return !!w && takenOf(walls, w).some((x) => (corners || !x.corner) && x.from < o.offset + o.width / 2 - EPS && x.to > o.offset - o.width / 2 + EPS)
}

/** Keeps an opening on its wall and off its neighbours and the walls that end there. Null when there is no room for it. */
export function fitOpening(level: Level, o: Opening): Opening | null {
  const w = level.walls.find((w) => w.id === o.wallId)
  if (!w) return null
  const len = wallLength(w), half = o.width / 2, corners = takenOf(level.walls, w).filter((x) => x.corner)
  const from = Math.max(w.thickness / 2, ...corners.map((x) => (x.from < EPS ? x.to : 0))), to = Math.max(w.thickness / 2, ...corners.map((x) => (x.from < EPS ? 0 : len - x.from)))
  const fits = ([a, b]: number[]) => len + 1e-6 >= o.width + a! + b!, clear = [[from + 0.05, to + 0.05], [from, to]].filter(fits)
  // Clear of the walls it meets in the corners, if there is room for that.
  for (const [a, b] of clear.length ? clear : [[0.05, 0.05]].filter(fits)) {
    const offset = Math.max(half + a!, Math.min(len - half - b!, o.offset))
    const clash = level.openings.some((n) => n.id !== o.id && n.wallId === o.wallId && Math.abs(n.offset - offset) < (n.width + o.width) / 2 - EPS)
    if (!clash && !blocked(level.walls, { ...o, offset })) return { ...o, offset }
  }
  return null
}

const cache = new WeakMap<Level['walls'], { rooms: Level['rooms']; list: Contour[] }>()
/** Contours of a level, computed once per set of walls and labels. */
export function contoursOf(level: Level): Contour[] {
  const hit = cache.get(level.walls)
  if (hit?.rooms === level.rooms) return hit.list
  const list = contours(level)
  cache.set(level.walls, { rooms: level.rooms, list })
  return list
}

/** The contour a placement is in: a wall device belongs to the side it hangs on, whichever way it is turned, everything else to where it stands. */
function contourOf(level: Level, list: Contour[], p: Placement): Contour | undefined {
  // Right in a corner it would stand on the line between the rooms.
  const a = p.anchor, long = a.type === 'wall' ? level.walls.filter((w) => w.id === a.wallId).map(wallLength)[0] ?? 0 : 0
  const anchor = a.type === 'wall' && long > 0.2 ? { ...a, offset: Math.min(long - 0.05, Math.max(0.05, a.offset)) } : a
  const pose = placementPose(level, { ...p, anchor, rot: 0 })
  if (!pose) return undefined
  const h = heading(pose.rot), k = p.anchor.type === 'wall' ? 0.1 : 0
  return contourAt(list, { x: pose.x + h.x * k, y: pose.y + h.y * k })
}

/** The room a placement belongs to: saved roomId, or the contour it is in. */
export function roomOf(level: Level, list: Contour[], p: Placement): Id | undefined {
  if (p.anchor.type === 'point' && p.anchor.on) return undefined
  if (p.roomId && list.some((c) => c.id === p.roomId)) return p.roomId
  return contourOf(level, list, p)?.id
}

/** Fills `roomId` of every placement. Levels where nothing moves to another room stay the same object. */
export function assignRooms(home: Home): Home {
  return {
    ...home,
    levels: home.levels.map((level) => {
      const list = contours(level)
      const placements = level.placements.map((p) => {
        const roomId = (p.anchor.type === 'point' && p.anchor.on ? null : contourOf(level, list, p)?.label?.id) ?? null
        return p.roomId === roomId ? p : { ...p, roomId }
      })
      return placements.some((p, i) => p !== level.placements[i]) ? { ...level, placements } : level
    }),
  }
}

/** Deep comparison of two documents; the hub may return keys in another order. */
export function same(a: unknown, b: unknown): boolean {
  if (a === b) return true
  if (!a || !b || typeof a !== 'object' || typeof b !== 'object' || Array.isArray(a) !== Array.isArray(b)) return false
  const x = a as Record<string, unknown>, y = b as Record<string, unknown>
  const keys = new Set([...Object.keys(x), ...Object.keys(y)])
  return [...keys].every((k) => same(x[k], y[k]))
}

/** The way a shape runs: direction of its longest side in degrees, 0…180. A ridge runs the same way. */
export function lieOf(shape: Pt[]): number {
  let long = 0, a = 0
  shape.forEach((p, i) => { const q = shape[(i + 1) % shape.length]!; if (dist(p, q) > long + 0.01) (long = dist(p, q)), (a = deg(Math.atan2(q.y - p.y, q.x - p.x))) })
  return (Math.round(a) + 360) % 180
}

/** Outline of a pond that touches every side of a 1 × 1 box round the origin: no two shores are straight. */
export const POND: Pt[] = (() => {
  const raw = Array.from({ length: 36 }, (_, i) => { const a = (i / 36) * 2 * Math.PI, r = 1 + 0.13 * Math.sin(2 * a + 0.6) + 0.08 * Math.sin(3 * a + 2); return { x: Math.cos(a) * r, y: Math.sin(a) * r } })
  const fit = (of: number[]) => { const lo = Math.min(...of), hi = Math.max(...of); return (v: number) => (v - lo) / (hi - lo) - 0.5 }
  const fx = fit(raw.map((p) => p.x)), fy = fit(raw.map((p) => p.y))
  return raw.map((p) => ({ x: fx(p.x), y: fy(p.y) }))
})()
