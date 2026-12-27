// Roof shapes from footprints, and where things lying on a roof end up.
import * as THREE from 'three'
import { contourAt, contours, contoursOf, distToSegment, footprints, heading, houseWalls, lerp, lieOf, placementPose, pointInPolygon, polygonArea, rad, spotIn, type Contour } from '../lib/geometry'
import type { Home, Id, Item, Level, Placement, Pt } from '../lib/types'
import { Builder, PAL } from './build'
import { Mesher, offsetPolygon } from './geo'
import type { Spot } from './runtime'
import { eavesOf, isShelter, OVERHANG, shelterOf, toPlan } from './shelter'
import { WALL } from './walls'
import { isOutdoors, onFence } from './yard'

export const PITCH = (32 * Math.PI) / 180
const THICK = 0.14, PARAPET = 0.3
/** Along the ridge and down the slope, as parts of its length and half its span. */
const CHIMNEY = { u: 0.22, v: 0.45 }
const ROOF = 0x6b605a, FLAT = 0xcfcac4

export type RoofShape =
  /** Ridge through `c` along the unit vector `dir`; `len` and `span` are measured to the outside of the walls. */
  | { type: 'gable'; c: Pt; dir: Pt; len: number; span: number }
  /** `low` has hardly a parapet: beside a gable a high one would stick out through its eaves. */
  | { type: 'flat'; polygon: Pt[]; low?: boolean }
export interface Roof {
  shape: RoofShape
  /** Top of the walls it sits on. */
  base: number
  /** Index of the level it covers: it shows only while that level is closed. */
  level: number
  main: boolean
  /** The gazebo or canopy it belongs to: a wooden roof that stays with the grounds. */
  item?: Item
}

/** A gable when asked for and the footprint is a rectangle (ridge along the longer side), otherwise flat. */
export function roofShape(footprint: Pt[], kind: 'flat' | 'gable', wall = 0.3): RoofShape {
  if (kind === 'gable' && footprint.length === 4) {
    const [p0, p1, p2, p3] = footprint as [Pt, Pt, Pt, Pt]
    const e1 = { x: p1.x - p0.x, y: p1.y - p0.y }, e2 = { x: p3.x - p0.x, y: p3.y - p0.y }
    const l1 = Math.hypot(e1.x, e1.y), l2 = Math.hypot(e2.x, e2.y)
    const square = Math.abs(e1.x * e2.x + e1.y * e2.y) < 0.02 * l1 * l2
    const parallelogram = Math.hypot(p0.x + p2.x - p1.x - p3.x, p0.y + p2.y - p1.y - p3.y) < 0.02
    if (square && parallelogram) {
      const long = l1 >= l2 ? e1 : e2, len = Math.max(l1, l2)
      return { type: 'gable', c: { x: (p0.x + p2.x) / 2, y: (p0.y + p2.y) / 2 }, dir: { x: long.x / len, y: long.y / len }, len: len + wall, span: Math.min(l1, l2) + wall }
    }
  }
  return { type: 'flat', polygon: offsetPolygon(footprint, wall / 2) }
}

/** Rectangles that together cover a footprint with right angles only, the largest first. Null for other shapes. */
export function rectangles(footprint: Pt[]): Pt[][] | null {
  const edges = footprint.map((p, i) => { const q = footprint[(i + 1) % footprint.length]!; return { x: q.x - p.x, y: q.y - p.y } })
  const long = edges.reduce((a, b) => (Math.hypot(b.x, b.y) > Math.hypot(a.x, a.y) ? b : a)), l = Math.hypot(long.x, long.y)
  const d = { x: long.x / l, y: long.y / l }
  if (edges.some((e) => Math.min(Math.abs(e.x * d.x + e.y * d.y), Math.abs(e.y * d.x - e.x * d.y)) > 0.02)) return null
  // Turned so that every edge follows an axis, the corners span a grid whose cells are either in or out.
  const turned = footprint.map((p) => ({ x: p.x * d.x + p.y * d.y, y: p.y * d.x - p.x * d.y }))
  const lines = (k: 'x' | 'y') => turned.map((p) => p[k]).sort((a, b) => a - b).filter((v, i, all) => !i || v - all[i - 1]! > 0.02)
  const xs = lines('x'), ys = lines('y')
  const free = xs.slice(1).map((x, i) => ys.slice(1).map((y, j) => pointInPolygon({ x: (x + xs[i]!) / 2, y: (y + ys[j]!) / 2 }, turned)))
  const out: Pt[][] = []
  for (;;) {
    let best: [x0: number, x1: number, y0: number, y1: number] | undefined, size = 0
    for (let x0 = 0; x0 < xs.length - 1; x0++)
      for (let x1 = x0 + 1; x1 < xs.length; x1++)
        for (let y0 = 0; y0 < ys.length - 1; y0++)
          for (let y1 = y0 + 1; y1 < ys.length && free.slice(x0, x1).every((col) => col[y1 - 1]); y1++) {
            const area = (xs[x1]! - xs[x0]!) * (ys[y1]! - ys[y0]!)
            if (area > size) (size = area), (best = [x0, x1, y0, y1])
          }
    if (!best) return out.length ? out : null
    const [x0, x1, y0, y1] = best
    for (const col of free.slice(x0, x1)) col.fill(false, y0, y1)
    out.push(([[x0, y0], [x1, y0], [x1, y1], [x0, y1]] as const).map(([i, j]) => ({ x: xs[i]! * d.x - ys[j]! * d.y, y: xs[i]! * d.y + ys[j]! * d.x })))
  }
}

/** The parts of a room that the floors above leave under the open sky. */
function openTo(room: Pt[], above: Pt[][], wall: number): Pt[][] {
  const next = (f: Pt[], i: number) => f[(i + 1) % f.length]!
  const lines = [room, ...above].flatMap((f) => f.map((a, i) => {
    const b = next(f, i)
    // Round a floor in the middle of the room there would be a hole: one side of it runs on to the walls and parts them.
    const far = f !== room && !i && f.every((p) => pointInPolygon(p, room) && room.every((c, k) => distToSegment(p, c, next(room, k)) > 0.02)) ? 1e3 : 0
    return { id: '', a: lerp(a, b, -far), b: lerp(a, b, 1 + far), thickness: 0 }
  }))
  return contours({ walls: lines, rooms: [] }).map((c) => c.polygon).filter((part) => {
    // Each part is wholly in or out, so any point in it tells: the middle of its largest triangle is never beside it.
    const at = THREE.ShapeUtils.triangulateShape(part.map((p) => new THREE.Vector2(p.x, p.y)), []).map((t) => t.map((i) => part[i]!))
      .reduce((a, b) => (Math.abs(polygonArea(b)) > Math.abs(polygonArea(a)) ? b : a)).reduce((s, p) => ({ x: s.x + p.x / 3, y: s.y + p.y / 3 }), { x: 0, y: 0 })
    // Where the walls of both floors run nearly one over the other, they cover the strip between them.
    const width = (2 * polygonArea(part)) / part.reduce((s, p, i) => s + Math.hypot(next(part, i).x - p.x, next(part, i).y - p.y), 0)
    return width > wall / 2 && pointInPolygon(at, room) && !above.some((f) => pointInPolygon(at, f))
  })
}

const touches = (a: Pt[], b: Pt[]) => a.some((p) => b.some((q, i) => distToSegment(p, q, b[(i + 1) % b.length]!) < 0.02))

/** Its ceiling is at ground level or lower. The ground is see-through, so from outside such a floor would hang under the house. */
export const buried = (l: Level) => l.elevation + l.height < 0.3

/** The main roof over the top level, and a flat one over each part of a room on a lower level that the levels above leave uncovered. What is buried has the ground over it. */
function houseRoofs(home: Home): Roof[] {
  const wanted = home.roof
  if (wanted === 'none' || !home.levels.length) return []
  const out: Roof[] = []
  home.levels.forEach((level, i) => {
    if (buried(level)) return
    const base = level.elevation + level.height
    const wall = Math.max(0.1, ...houseWalls(level.walls).map((w) => w.thickness))
    if (i === home.levels.length - 1) {
      // A house with an annex: the gable goes over its largest part, the rest stays flat.
      const prints = footprints(level).map((f) => (wanted === 'gable' && f.length !== 4 && rectangles(f)) || [f])
      const house = prints.reduce<Pt[][] | null>((a, b) => (a && a.reduce((s, p) => s + polygonArea(p), 0) >= b.reduce((s, p) => s + polygonArea(p), 0) ? a : b), null)
      // A shed does not wear a gable beside a house that cannot have one.
      const kind = house && roofShape(house[0]!, wanted, wall).type === 'gable' ? 'gable' : 'flat'
      for (const parts of prints) {
        parts.forEach((part, k) => out.push({ shape: k ? { type: 'flat', polygon: offsetPolygon(part, wall / 2), low: true } : roofShape(part, kind, wall), base, level: i, main: !k }))
      }
      return
    }
    const above = home.levels.slice(i + 1).flatMap((l) => footprints(l))
    const rooms = contours(level), open = (c: Contour) => c.label?.type === 'terrace'
    const bare = rooms.flatMap((c) => {
      // One roof goes over a room and over what stands free inside it.
      if (open(c) || rooms.some((o) => !open(o) && o.holes.some((h) => pointInPolygon(spotIn(c), h)))) return []
      return openTo(c.polygon, above, wall)
    })
    // Those that meet would have a parapet between them.
    for (const p of bare) out.push({ shape: { type: 'flat', polygon: offsetPolygon(p, wall / 2), low: bare.some((o) => o !== p && (touches(o, p) || touches(p, o))) }, base, level: i, main: false })
  })
  return out
}

/** The roofs of the house first, then those of the gazebos and canopies. */
export function roofs(home: Home): Roof[] {
  const own = home.levels.flatMap((level, i) => level.items.filter((x) => isShelter(x.kind)).map((item): Roof => {
    const { w, d } = item, f = heading(item.rot), r = { x: f.y, y: -f.x }, base = level.elevation + shelterOf(level, item).height
    const shape: RoofShape = item.kind === 'gazebo' ? { type: 'gable', c: { x: item.x, y: item.y }, dir: w >= d ? r : f, len: Math.max(w, d), span: Math.min(w, d) }
      : { type: 'flat', polygon: [[-1, -1], [1, -1], [1, 1], [-1, 1]].map(([x, y]) => toPlan(item, { x: x! * (w / 2 + eavesOf(item.kind)), y: y! * (d / 2 + eavesOf(item.kind)) })) }
    return { shape, base, level: i, main: false, item }
  }))
  return [...houseRoofs(home), ...own]
}

/** Height of the roof's outer surface above `p`, with the slope there: turn by `tilt` around the ridge `dir`. Null beside the roof. */
export function roofSurface(roof: Roof, p: Pt): { y: number; dir: Pt; tilt: number } | null {
  const s = roof.shape
  if (s.type === 'flat') return pointInPolygon(p, s.polygon) ? { y: roof.base + THICK, dir: { x: 1, y: 0 }, tilt: 0 } : null
  const r = { x: p.x - s.c.x, y: p.y - s.c.y }
  const u = r.x * s.dir.x + r.y * s.dir.y, v = -r.x * s.dir.y + r.y * s.dir.x
  if (Math.abs(u) > s.len / 2 + OVERHANG || Math.abs(v) > s.span / 2 + OVERHANG) return null
  return { y: roof.base + (s.span / 2 - Math.abs(v)) * Math.tan(PITCH) + THICK / Math.cos(PITCH), dir: s.dir, tilt: Math.sign(v) * PITCH }
}

/** Tells of a place on a level whether something is over it: a roof, a floor above or the ground. */
export function coverOf(home: Home, level: number, list: Roof[]): (p: Pt) => boolean {
  if (buried(home.levels[level]!)) return () => true
  const above = home.levels.slice(level + 1).flatMap((l) => footprints(l)).map((f) => offsetPolygon(f, 0.1)), own = list.filter((r) => r.level === level && !r.item)
  return (p) => own.some((r) => roofSurface(r, p)) || above.some((f) => pointInPolygon(p, f))
}

/** The walls of a level with open sky over some part of them: neither a roof nor a floor above hides their tops. */
export function bareWalls(home: Home, level: number, list: Roof[]): Id[] {
  const hidden = coverOf(home, level, list)
  return houseWalls(home.levels[level]!.walls).filter((w) => ![0.1, 0.5, 0.9].every((t) => hidden(lerp(w.a, w.b, t)))).map((w) => w.id)
}

/** Index of the roof a device was put on, -1 when it is not on one (any more). */
export const roofOf = (p: Placement, level: number, list: Roof[]): number => {
  const a = p.anchor
  if (a.type !== 'point' || !a.on) return -1
  // Where a floor was built on top, the roof is up there now.
  const on = (above: boolean) => list.findIndex((r) => (above ? r.level > level && !r.item : r.level === level) && roofSurface(r, a)), own = on(false)
  return own < 0 ? on(true) : own
}

/** Devices on a roof follow it when it changes its shape; without a roof they stay at the top of the walls. */
export function settleOnRoofs(home: Home, list: Roof[]): Home {
  if (!home.levels.some((l) => l.placements.some((p) => p.anchor.type === 'point' && p.anchor.on))) return home
  return {
    ...home,
    levels: home.levels.map((level, i) => ({
      ...level,
      placements: level.placements.map((p) => {
        if (p.anchor.type !== 'point' || !p.anchor.on) return p
        const roof = list[roofOf(p, i, list)]
        return { ...p, anchor: { ...p.anchor, height: roof ? roofSurface(roof, p.anchor)!.y - level.elevation : level.height } }
      }),
    })),
  }
}

const laid = new WeakMap<Roof, Map<string, Pt>>()
/** The nearest place where panels lie whole on one slope, clear of its edges and of the chimney; where they are when they fit nowhere. */
export function layOn(roof: Roof, i: Pick<Item, 'x' | 'y' | 'w' | 'd' | 'rot'>): Pt & { fits: boolean } {
  const s = roof.shape, grow = s.type === 'flat' ? 0.3 : 0.15, c = Math.cos(rad(i.rot)), n = Math.sin(rad(i.rot))
  const key = [i.x, i.y, i.w, i.d, i.rot].map((v) => v.toFixed(2)).join(), known = laid.get(roof) ?? new Map<string, Pt>()
  laid.set(roof, known)
  const at = (p: Pt, x: number, y: number) => ({ x: p.x + x * c - y * n, y: p.y + x * n + y * c })
  const stack = s.type === 'gable' && !roof.item ? { x: s.c.x + s.dir.x * CHIMNEY.u * s.len - s.dir.y * CHIMNEY.v * s.span / 2, y: s.c.y + s.dir.y * CHIMNEY.u * s.len + s.dir.x * CHIMNEY.v * s.span / 2 } : null
  const fits = (p: Pt) => {
    const tilt = roofSurface(roof, p)?.tilt
    if (tilt === undefined || (s.type === 'gable' && !tilt)) return false
    if (stack) {
      const v = { x: stack.x - p.x, y: stack.y - p.y }
      if (Math.abs(v.x * c + v.y * n) < i.w / 2 + 0.4 && Math.abs(v.y * c - v.x * n) < i.d / 2 + 0.4) return false
    }
    return [[-1, -1], [0, -1], [1, -1], [1, 0], [1, 1], [0, 1], [-1, 1], [-1, 0]].every(([x, y]) => roofSurface(roof, at(p, x! * (i.w / 2 + grow), y! * (i.d / 2 + grow)))?.tilt === tilt)
  }
  let best = known.get(key)
  if (!best) {
    const steps = Array.from({ length: 41 }, (_, k) => (k - 20) * 0.2)
    // Along its own axes, so that it slides beside what lies there already.
    best = fits(i) ? { x: i.x, y: i.y } : steps.flatMap((x) => steps.map((y) => ({ x, y }))).sort((a, b) => Math.hypot(a.x, a.y) - Math.hypot(b.x, b.y)).map((o) => at(i, o.x, o.y)).find(fits)
    known.set(key, best ?? { x: NaN, y: NaN })
  }
  return best && !Number.isNaN(best.x) ? { ...best, fits: true } : { x: i.x, y: i.y, fits: false }
}

/** Panels standing for a solar device that was put on a roof or on the ground: along the ridge, or on a stand looking south. On a wall it is its inverter. */
export function arrayOf(level: Level, index: number, p: Placement, list: Roof[], northDeg = 0): Item | null {
  const a = p.anchor
  if (p.kind !== 'solar' || a.type !== 'point') return null
  // shortcut: south is right north of the equator; turn it by hand elsewhere, or ask the hub's location once that is known here.
  const panels: Item = { id: p.id, kind: 'solar', x: a.x, y: a.y, w: 3.4, d: 3.5, h: 0.1, rot: p.rot - northDeg, mount: 'ground' }, roof = list[roofOf(p, index, list)]
  // Only what stands in a room is an inverter.
  if (!roof) return a.on || (contourAt(contoursOf(level), a) && !isOutdoors(level, p)) ? null : panels
  const s = roof.shape, lie = s.type === 'gable' ? lieOf([s.c, { x: s.c.x + s.dir.x, y: s.c.y + s.dir.y }]) : lieOf(s.polygon)
  const rot = (s.type === 'gable' ? lie : lie + 90 * Math.round((-northDeg - lie) / 90)) + p.rot
  const all = [[3.4, 3.5], [3.4, 1.75], [2.27, 1.75], [1.13, 1.75]].map(([w, d]) => ({ ...panels, mount: 'roof' as const, rot, w: w!, d: d! }))
  // As many as there is room for; on the house at least one whole row, whatever it covers.
  const item = all.find((i) => layOn(roof, i).fits) ?? all[roof.item ? 3 : 1]!, { x, y } = layOn(roof, item)
  return { ...item, x, y }
}

/** What a device moves with and how high it is above that: its level's floor, the ground for one on a roof, or for one outdoors the yard or the outside of its level (see Runtime.levels). */
export function spotOf(level: Level, index: number, p: Placement, list: Roof[], northDeg = 0): Spot | null {
  const pose = placementPose(level, p), roof = roofOf(p, index, list), panels = arrayOf(level, index, p, list, northDeg)
  if (panels && roof >= 0) return { levelId: 'roof:' + roof, x: panels.x, z: panels.y, h: roofSurface(list[roof]!, panels)!.y + 0.2 }
  return pose && { x: pose.x, z: pose.y, wall: p.anchor.type === 'wall' && !onFence(level, p), ...(roof < 0 ? { levelId: (!isOutdoors(level, p) ? '' : (p.anchor.type === 'point' && !p.anchor.on) || onFence(level, p) ? 'yard:' : 'face:') + level.id, h: pose.height } : { levelId: 'roof:' + roof, h: level.elevation + pose.height }) }
}

export const roofTop = (r: Roof) => r.base + (r.shape.type === 'gable' ? (r.shape.span / 2) * Math.tan(PITCH) + 0.4 : PARAPET)

/** Boards on rafters: a gable with wooden ends over a gazebo, a flat deck for a canopy. */
function woodenRoof({ shape: s, base }: Roof, { x, y, w, d, rot }: Item): THREE.BufferGeometry {
  const b = new Builder()
  if (s.type === 'flat') {
    b.at(x, base, y, -rad(rot))
    const W = w + 0.5, D = d + 0.5, rafters = Math.max(1, Math.round(W / 0.8)), boards = Math.max(2, Math.round(D / 0.24))
    for (let i = 0; i <= rafters; i++) b.box(0.07, 0.1, D - 0.06, (W - 0.07) * (i / rafters - 0.5), 0, 0, PAL.woodDark)
    for (let i = 0; i < boards; i++) b.box(W, THICK - 0.1, D / boards - 0.015, 0, 0.1, D * ((i + 0.5) / boards - 0.5), PAL.wood)
    return b.build()
  }
  b.at(s.c.x, base, s.c.y, Math.atan2(-s.dir.y, s.dir.x))
  const half = s.span / 2, run = half + OVERHANG, rise = half * Math.tan(PITCH), long = s.len + 2 * OVERHANG, rows = Math.max(2, Math.round(run / 0.3))
  for (const side of [-1, 1])
    for (let i = 0; i < rows; i++) {
      // Shingles, each row a little over the next.
      const v = ((i + 0.5) * run) / rows
      b.box(long, THICK * 0.55, run / rows / Math.cos(PITCH) + 0.04, 0, rise - v * Math.tan(PITCH) + THICK * 0.4, side * v, i % 2 ? PAL.woodDark : 0x857059, [side * (PITCH - 0.05), 0, 0])
    }
  b.box(long + 0.03, 0.07, 0.2, 0, rise + THICK / Math.cos(PITCH) - 0.03, 0, PAL.woodDark)
  const tri = new THREE.Shape([new THREE.Vector2(-half, 0), new THREE.Vector2(half, 0), new THREE.Vector2(0, rise)])
  for (const end of [-1, 1]) b.add(new THREE.ExtrudeGeometry(tri, { depth: 0.05, bevelEnabled: false }).translate(0, 0, -0.025).rotateY(Math.PI / 2), PAL.wood, end * (s.len / 2 - 0.04), 0, 0)
  return b.build()
}

export function roofGeometry(roof: Roof): THREE.BufferGeometry {
  const s = roof.shape
  if (roof.item) return woodenRoof(roof, roof.item)
  if (s.type === 'flat') {
    const m = new Mesher(), slab = new THREE.Color(FLAT), edge = WALL.ext, rim = roof.base + (s.low ? THICK + 0.005 : PARAPET)
    const inner = offsetPolygon(s.polygon, -0.18)
    m.sides(s.polygon, roof.base, rim, () => edge)
    // A strip narrower than two parapets has nothing between them.
    if (inner.every((p) => pointInPolygon(p, s.polygon)) && polygonArea(inner) * polygonArea(s.polygon) > 0) {
      m.sides(inner, roof.base + THICK, rim, () => edge, 0, true)
      m.cap(s.polygon, rim, true, edge, 0, [inner])
      m.cap(inner, roof.base + THICK, true, slab)
    } else m.cap(s.polygon, rim, true, edge)
    m.cap(s.polygon, roof.base, false, edge)
    const g = m.build()
    g.deleteAttribute('uv')
    g.deleteAttribute('aBase')
    return g
  }
  const b = new Builder().at(s.c.x, roof.base, s.c.y, Math.atan2(-s.dir.y, s.dir.x))
  const half = s.span / 2, run = half + OVERHANG, rise = half * Math.tan(PITCH), long = s.len + 2 * OVERHANG
  for (const side of [-1, 1]) {
    // Each slope is a slab whose underside passes through the top outer edge of the wall.
    b.box(long, THICK, run / Math.cos(PITCH) + 0.02, 0, rise - (run * Math.tan(PITCH)) / 2, (side * run) / 2, ROOF, [side * PITCH, 0, 0])
    b.box(long, 0.03, 0.16, 0, rise - run * Math.tan(PITCH) - 0.02, side * (run + 0.02), PAL.dark)
  }
  b.box(long + 0.04, 0.07, 0.3, 0, rise + THICK / Math.cos(PITCH) - 0.03, 0, PAL.dark)
  b.box(0.5, 1.45, 0.5, s.len * CHIMNEY.u, rise * 0.55, half * CHIMNEY.v, WALL.ext.getHex()).box(0.58, 0.08, 0.58, s.len * CHIMNEY.u, rise * 0.55 + 1.45, half * CHIMNEY.v, PAL.dark)
  // Gable ends: the triangle of wall between the eaves and the ridge.
  // It reaches a little into the wall below: edges that only touch let a dotted line of the inside through.
  const tri = new THREE.Shape([new THREE.Vector2(-half, -0.05), new THREE.Vector2(half, -0.05), new THREE.Vector2(half, 0), new THREE.Vector2(0, rise), new THREE.Vector2(-half, 0)])
  for (const end of [-1, 1]) {
    const g = new THREE.ExtrudeGeometry(tri, { depth: 0.3, bevelEnabled: false }).translate(0, 0, -0.15).rotateY(Math.PI / 2)
    b.add(g, WALL.ext.getHex(), end * (s.len / 2 - 0.15), 0, 0)
  }
  return b.build()
}
