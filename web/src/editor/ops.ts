// Every edit of the plan document. Pure: each function returns a new Level or Home and leaves its input alone.
// Functions that can fail (no room, would collapse a wall) return null and the caller keeps what it had.
import { pick } from '../i18n'
import { CATALOG, ROOM_TYPES, catalogEntry, kindOf, FREE } from '../lib/catalog'
import {
  contourAt, contours, deg, dist, distToSegment, fitOpening, footprints, labelPoint, lerp, placementPose, pointInPolygon,
  pointOnWall, projectOnWall, offSides, reachOf, segmentHit, wallDir, wallLength, wallNormal, houseWalls,
} from '../lib/geometry'
import { carry } from '../scene/shelter'
import type { DeviceKind, Home, Id, Item, Level, Opening, OpeningKind, Placement, Pt, Room, RoomType, Wall } from '../lib/types'

export type Sel = { type: 'wall' | 'opening' | 'item' | 'placement' | 'room'; id: Id }
export type OpeningSize = Pick<Opening, 'width' | 'height' | 'sill'>

export const SLAB = 0.3
export const MIN_WALL = 0.1
const EPS = 0.01

export const grid = (v: number) => Math.round(v * 20) / 20
export const gridPt = (p: Pt): Pt => ({ x: grid(p.x), y: grid(p.y) })
export const newId = (prefix: string) => prefix + Math.random().toString(36).slice(2, 9)

const add = (p: Pt, v: Pt, k = 1): Pt => ({ x: p.x + v.x * k, y: p.y + v.y * k })
const sub = (a: Pt, b: Pt): Pt => ({ x: a.x - b.x, y: a.y - b.y })
const dot = (a: Pt, b: Pt) => a.x * b.x + a.y * b.y
const cross = (a: Pt, b: Pt) => a.x * b.y - a.y * b.x
const same = (a: Pt, b: Pt) => dist(a, b) < EPS
const parallel = (a: Wall, b: Wall) => Math.abs(cross(wallDir(a), wallDir(b))) < 0.2
const mid = (a: Pt, b: Pt) => lerp(a, b, 0.5)
const turn = (d: number) => ((Math.round(d) % 360) + 360) % 360

export const inLevel = (home: Home, levelId: Id, f: (l: Level) => Level): Home =>
  ({ ...home, levels: home.levels.map((l) => (l.id === levelId ? f(l) : l)) })

// ── Walls ────────────────────────────────────────────────────────────────────────────────────────────────────

/** Restores what must always hold after walls changed: openings and wall devices sit on a wall, labels name a room. */
function tidy(level: Level): Level {
  const openings: Opening[] = []
  for (const o of level.openings) {
    const fitted = fitOpening({ ...level, openings }, o)
    if (fitted) openings.push(fitted)
  }
  const placements = level.placements.flatMap((p) => {
    if (p.anchor.type !== 'wall') return [p]
    const { wallId, offset } = p.anchor
    const w = level.walls.find((w) => w.id === wallId)
    return w ? [{ ...p, anchor: { ...p.anchor, offset: Math.max(0, Math.min(wallLength(w), offset)) } }] : []
  })
  const named = new Set(contours(level).map((c) => c.label?.id))
  return { ...level, openings, placements, rooms: level.rooms.filter((r) => named.has(r.id)) }
}

const reanchor = (walls: Wall[], rooms: Room[]): Room[] => {
  const spot = new Map(contours({ walls, rooms }).flatMap((c) => (c.label ? [[c.label.id, labelPoint(c.polygon)] as const] : [])))
  return rooms.map((r) => (spot.has(r.id) ? { ...r, anchor: spot.get(r.id)! } : r))
}

type Ends = Map<Id, { a?: Pt; b?: Pt }>
const setEnd = (ends: Ends, id: Id, key: 'a' | 'b', p: Pt) => ends.set(id, { ...ends.get(id), [key]: p })

/** Moves wall ends. Walls that end on a moved wall follow it, openings keep their place in the world,
 *  and room labels stay in their rooms. Null if a wall would collapse (or, with `keepDirection`, flip over). */
function reshape(level: Level, ends: Ends, keepDirection = false): Level | null {
  const moved = (w: Wall): Wall => ({ ...w, a: ends.get(w.id)?.a ?? w.a, b: ends.get(w.id)?.b ?? w.b })
  const hosts = level.walls.filter((w) => ends.has(w.id))
  for (const w of level.walls)
    for (const key of ['a', 'b'] as const) {
      if (ends.get(w.id)?.[key]) continue
      const p = w[key]
      const host = hosts.find((h) => h !== w && distToSegment(p, h.a, h.b) < EPS && !same(p, h.a) && !same(p, h.b))
      if (!host) continue
      const now = moved(host)
      const hit = parallel(w, host) ? null : segmentHit(w.a, w.b, now.a, now.b)
      setEnd(ends, w.id, key, hit ? lerp(w.a, w.b, hit.t) : lerp(now.a, now.b, dist(host.a, p) / wallLength(host)))
    }

  const walls = level.walls.map((w) => (ends.has(w.id) ? moved(w) : w))
  let far = 0
  for (const [i, w] of walls.entries()) {
    const old = level.walls[i]!
    if (w === old) continue
    if (wallLength(w) < MIN_WALL || (keepDirection && dot(wallDir(w), wallDir(old)) <= 0)) return null
    far = Math.max(far, dist(w.a, old.a), dist(w.b, old.b))
  }
  // A long drag could carry a wall across a room's label and hand the name to the neighbour:
  // walk there in short steps, re-centring the labels on the way.
  let rooms = reanchor(level.walls, level.rooms)
  const steps = Math.min(60, Math.ceil(far / 0.2))
  for (let k = 1; k <= steps; k++)
    rooms = reanchor(walls.map((w, i) => ({ ...w, a: lerp(level.walls[i]!.a, w.a, k / steps), b: lerp(level.walls[i]!.b, w.b, k / steps) })), rooms)

  const along = (id: Id, offset: number) => {
    const i = level.walls.findIndex((w) => w.id === id)
    return i < 0 ? offset : dot(sub(pointOnWall(level.walls[i]!, offset), walls[i]!.a), wallDir(walls[i]!))
  }
  return tidy({
    ...level, walls, rooms,
    openings: level.openings.map((o) => ({ ...o, offset: along(o.wallId, o.offset) })),
    placements: level.placements.map((p) => (p.anchor.type === 'wall' ? { ...p, anchor: { ...p.anchor, offset: along(p.anchor.wallId, p.anchor.offset) } } : p)),
  })
}

/** Moves every wall end that sits on the corner `at`. */
export function moveCorner(level: Level, at: Pt, to: Pt): Level | null {
  const ends: Ends = new Map()
  for (const w of level.walls) for (const key of ['a', 'b'] as const) if (same(w[key], at)) setEnd(ends, w.id, key, to)
  return ends.size ? reshape(level, ends) : null
}

/** Slides a wall sideways by the part of `delta` across it. Its ends run along the neighbours, which stretch or shrink. */
export function moveWall(level: Level, id: Id, delta: Pt): Level | null {
  const w = level.walls.find((w) => w.id === id)
  if (!w) return null
  const n = wallNormal(w), k = grid(dot(delta, n))
  if (!k) return level
  const line = { a: add(w.a, n, k), b: add(w.b, n, k) }
  const ends: Ends = new Map()
  for (const key of ['a', 'b'] as const) {
    const p = w[key]
    const shared = level.walls.flatMap((o) => (o === w ? [] : (['a', 'b'] as const).filter((e) => same(o[e], p)).map((e) => ({ o, e }))))
    const turning = shared.filter((s) => !parallel(s.o, w))
    const straight = shared.filter((s) => parallel(s.o, w))
    const rail = turning[0]?.o ?? level.walls.find((o) => o !== w && !parallel(o, w) && distToSegment(p, o.a, o.b) < EPS)
    const hit = rail && segmentHit(rail.a, rail.b, line.a, line.b)
    // A wall that ends in the middle of another one must not leave it at the side.
    if (rail && !shared.length && (!hit || Math.min(hit.t, 1 - hit.t) * wallLength(rail) < MIN_WALL)) return null
    const to = hit ? lerp(rail.a, rail.b, hit.t) : line[key]
    setEnd(ends, id, key, to)
    // A wall continuing straight on pins the corner: then the neighbours only grow to reach the new end, never shrink.
    for (const s of turning) if (!straight.length || distToSegment(to, s.o.a, s.o.b) > EPS) setEnd(ends, s.o.id, s.e, to)
    if (!turning.length) for (const s of straight) setEnd(ends, s.o.id, s.e, to)
  }
  return reshape(level, ends, true)
}

/** Sets the exact length by moving the wall's `b` corner. */
export function setWallLength(level: Level, id: Id, length: number): Level | null {
  const w = level.walls.find((w) => w.id === id)
  return w && length >= MIN_WALL ? moveCorner(level, w.b, add(w.a, wallDir(w), length)) : null
}

/** Partitions are thinner than outer walls. */
const thicknessFor = (level: Level, a: Pt, b: Pt) => (contourAt(contours(level), mid(a, b)) ? 0.15 : 0.3)

/** Adds a wall from a to b, leaving out the parts where a wall already runs, so two walls never lie on each other. */
export function addWall(level: Level, a: Pt, b: Pt, thickness = thicknessFor(level, a, b), fence?: number): { level: Level; ids: Id[] } {
  const len = dist(a, b)
  if (len < MIN_WALL) return { level, ids: [] }
  const d = { x: (b.x - a.x) / len, y: (b.y - a.y) / len }
  // A fence closes no room, so a wall drawn along one is still needed.
  const covered = (fence ? level.walls : houseWalls(level.walls))
    .filter((w) => Math.abs(cross(sub(w.a, a), d)) < EPS && Math.abs(cross(sub(w.b, a), d)) < EPS)
    .map((w) => [dot(sub(w.a, a), d), dot(sub(w.b, a), d)].sort((x, y) => x - y) as [number, number])
    .sort((x, y) => x[0] - y[0])
  const walls: Wall[] = []
  const piece = (s: number, e: number) => {
    if (e - s >= MIN_WALL) walls.push({ id: newId('w'), a: add(a, d, s), b: add(a, d, e), thickness, ...(fence && { fence }) })
  }
  let pos = 0
  for (const [s, e] of covered) {
    piece(pos, Math.min(s, len))
    pos = Math.max(pos, e)
  }
  piece(pos, len)
  // A new wall may run right through a label's anchor: move the labels back into the middle of their rooms.
  const all = [...level.walls, ...walls]
  return { level: { ...level, walls: all, rooms: reanchor(all, level.rooms) }, ids: walls.map((w) => w.id) }
}

export const FENCE = 0.08
/** A fence round everything on the level, three metres off. */
export function addFence(level: Level, height: number): Level {
  const b = bounds(level)
  if (!b) return level
  const p = gridPt(add(b.min, { x: -3, y: -3 })), q = gridPt(add(b.max, { x: 3, y: 3 }))
  const corners = [p, { x: q.x, y: p.y }, q, { x: p.x, y: q.y }]
  return corners.reduce((l, c, i) => addWall(l, c, corners[(i + 1) % 4]!, FENCE, height).level, level)
}

/** Walls around a closed outline, reusing the walls already there. */
function addOutline(level: Level, corners: Pt[], thickness?: number): Level {
  // Decide thickness against the level as it was, or the first edges would make the last ones look like partitions.
  const edges = corners.map((c, i) => [c, corners[(i + 1) % corners.length]!] as const)
  const thick = edges.map(([a, b]) => thickness ?? thicknessFor(level, a, b))
  return edges.reduce((l, [a, b], i) => addWall(l, a, b, thick[i]).level, level)
}

/** The room tool: a rectangle between two opposite corners. Null if it is too small to be a room. */
export function addRoomRect(level: Level, p: Pt, q: Pt): Level | null {
  if (Math.abs(p.x - q.x) < 0.5 || Math.abs(p.y - q.y) < 0.5) return null
  const next = addOutline(level, [p, { x: q.x, y: p.y }, q, { x: p.x, y: q.y }])
  return next.walls.length > level.walls.length ? next : null
}

export const deleteWall = (level: Level, id: Id): Level =>
  tidy({
    ...level,
    walls: level.walls.filter((w) => w.id !== id),
    openings: level.openings.filter((o) => o.wallId !== id),
    placements: level.placements.filter((p) => p.anchor.type !== 'wall' || p.anchor.wallId !== id),
  })

export const patchWall = (level: Level, id: Id, patch: Partial<Wall>): Level =>
  ({ ...level, walls: level.walls.map((w) => (w.id === id ? { ...w, ...patch } : w)) })

// ── Openings ─────────────────────────────────────────────────────────────────────────────────────────────────

const nearestWall = (level: Level, p: Pt, reach: number): Wall | undefined => {
  let best: Wall | undefined, bestD = reach
  for (const w of level.walls) {
    const d = distToSegment(p, w.a, w.b)
    if (d < bestD) (best = w), (bestD = d)
  }
  return best
}

/** Where an opening would go for a pointer at `p`: on the nearest wall, `ok` when fitOpening accepts it. A door swings to the side the pointer is on. */
export function openingAt(level: Level, kind: OpeningKind, size: OpeningSize & Pick<Opening, 'side' | 'hinge'>, p: Pt, id: Id = 'ghost'): { opening: Opening; ok: boolean } | null {
  const w = nearestWall(kind === 'window' ? { ...level, walls: houseWalls(level.walls) } : level, p, 1.5)
  if (!w) return null
  const at = projectOnWall(w, p)
  const o: Opening = { id, wallId: w.id, kind, offset: grid(at.offset), width: size.width, height: size.height, sill: size.sill }
  // Inside the wall itself a door keeps its side, so that sliding it along the middle does not make it flutter.
  if (kind === 'door') {
    o.side = at.distance < w.thickness / 2 ? (size.side ?? at.side) : at.side
    if (size.hinge) o.hinge = size.hinge
  }
  const fitted = fitOpening(level, o)
  return { opening: fitted ?? o, ok: !!fitted }
}

export const addOpening = (level: Level, o: Opening): Level => ({ ...level, openings: [...level.openings, { ...o, id: newId('o') }] })

/** Resizes or moves an opening if the result still fits its wall. */
export function patchOpening(level: Level, id: Id, patch: Partial<Opening>): Level | null {
  const o = level.openings.find((o) => o.id === id)
  const fitted = o && fitOpening(level, { ...o, ...patch })
  return fitted ? { ...level, openings: level.openings.map((x) => (x.id === id ? fitted : x)) } : null
}

/** Slides an opening along its wall, or onto another wall the pointer is closer to. */
export function moveOpening(level: Level, id: Id, p: Pt): Level | null {
  const o = level.openings.find((o) => o.id === id)
  const at = o && openingAt(level, o.kind, o, p, id)
  return at?.ok ? patchOpening(level, id, { wallId: at.opening.wallId, offset: at.opening.offset, side: at.opening.side }) : null
}

// ── Furniture and equipment ──────────────────────────────────────────────────────────────────────────────────

/** Things as large as the ground they are given: they are drawn like a room. */
export const AREAS = new Set(['pond', 'pool', 'terrace', 'rug', 'gazebo', 'canopy'])

/** Position for an item whose centre is dragged to `p`: back against a nearby wall, else on the grid. */
export function snapItem(level: Level, it: Pick<Item, 'kind' | 'w' | 'd' | 'rot'>, p: Pt): { x: number; y: number; rot: number } {
  let best: { w: Wall; offset: number; side: 1 | -1; distance: number } | undefined
  if (!FREE.has(it.kind))
    for (const w of level.walls) {
      const along = dot(sub(p, w.a), wallDir(w))
      const pr = projectOnWall(w, p)
      if (along < 0 || along > wallLength(w) || pr.distance > it.d / 2 + w.thickness / 2 + 0.3) continue
      if (!best || pr.distance < best.distance) best = { w, ...pr }
    }
  if (!best) return { ...gridPt(p), rot: it.rot }
  const n = wallNormal(best.w), out = { x: n.x * best.side, y: n.y * best.side }
  const c = offSides(level.walls, best.w, add(pointOnWall(best.w, grid(best.offset)), out, best.w.thickness / 2 + it.d / 2), it.w)
  return { x: c.x, y: c.y, rot: turn(deg(Math.atan2(-out.x, out.y))) }
}

export function newItem(kind: string): Item | null {
  const c = catalogEntry(kind)
  return c ? { id: newId('i'), kind, x: 0, y: 0, rot: 0, w: c.w, d: c.d, h: c.h, ...(c.energy && { energy: { ...c.energy } }), ...(c.mount && { mount: c.mount }) } : null
}

export function patchItem(level: Level, id: Id, patch: Partial<Item>): Level {
  const from = level.items.find((i) => i.id === id)
  if (!from) return level
  const to = { ...from, ...patch }, carried = carry(level, from, to)
  return { ...carried, items: carried.items.map((i) => (i.id === id ? to : i)) }
}

export function moveItem(level: Level, id: Id, p: Pt): Level | null {
  const it = level.items.find((i) => i.id === id)
  return it ? patchItem(level, id, snapItem(level, it, p)) : null
}

/** 15° steps, pulled to the right angles when close. */
export const snapRot = (d: number) => {
  const square = Math.round(d / 90) * 90
  return turn(Math.abs(d - square) <= 10 ? square : Math.round(d / 15) * 15)
}

// ── Devices ──────────────────────────────────────────────────────────────────────────────────────────────────

function anchorAt(level: Level, p: Pt, height: number, onWall: boolean): Placement['anchor'] {
  const w = onWall ? nearestWall(level, p, Infinity) : undefined
  if (!w) return { type: 'point', ...gridPt(p), height }
  const pr = projectOnWall(w, p)
  return { type: 'wall', wallId: w.id, offset: grid(pr.offset), height: reachOf(w, height), side: pr.side }
}

export function newPlacement(level: Level, kind: DeviceKind, p: Pt): Placement {
  const k = kindOf(kind)
  return {
    id: newId('p'), deviceId: null, kind, rot: 0, anchor: anchorAt(level, p, k.height, k.mount === 'wall'),
    ...(kind === 'camera' && { camera: { fov: 100, range: 8, tiltDeg: 15 } }),
  }
}

export const patchPlacement = (level: Level, id: Id, f: (p: Placement) => Placement): Level =>
  ({ ...level, placements: level.placements.map((p) => (p.id === id ? f(p) : p)) })

/** Wall devices slide along and between walls, the others move freely. */
export const movePlacement = (level: Level, id: Id, p: Pt): Level =>
  patchPlacement(level, id, (pl) => ({ ...pl, anchor: pl.anchor.type === 'point' ? { ...pl.anchor, ...gridPt(p) } : anchorAt(level, p, pl.anchor.height, true) }))

// ── Whatever is selected ─────────────────────────────────────────────────────────────────────────────────────

export function remove(level: Level, sel: Sel): Level {
  switch (sel.type) {
    case 'wall': return deleteWall(level, sel.id)
    case 'opening': return { ...level, openings: level.openings.filter((o) => o.id !== sel.id) }
    case 'item': return { ...level, items: level.items.filter((i) => i.id !== sel.id) }
    case 'placement': return { ...level, placements: level.placements.filter((p) => p.id !== sel.id) }
    case 'room': return { ...level, rooms: level.rooms.filter((r) => r.id !== sel.id) }
  }
}

/** A copy next to the original. Null when there is no place for it (or for rooms, which cannot be copied). */
export function duplicate(level: Level, sel: Sel): { level: Level; sel: Sel } | null {
  const done = (id: Id, l: Level | null) => l && { level: l, sel: { type: sel.type, id } }
  switch (sel.type) {
    case 'wall': {
      const w = level.walls.find((w) => w.id === sel.id)
      if (!w) return null
      const made = addWall(level, add(w.a, wallNormal(w)), add(w.b, wallNormal(w)), w.thickness, w.fence)
      return done(made.ids[0] ?? '', made.ids.length ? made.level : null)
    }
    case 'opening': {
      const o = level.openings.find((o) => o.id === sel.id)
      if (!o) return null
      const id = newId('o'), step = o.width + 0.4
      const copy = [o.offset + step, o.offset - step].map((offset) => fitOpening(level, { ...o, id, offset })).find((c) => c && Math.abs(c.offset - o.offset) >= o.width)
      return done(id, copy ? { ...level, openings: [...level.openings, copy] } : null)
    }
    case 'item': {
      const it = level.items.find((i) => i.id === sel.id)
      const id = newId('i')
      return done(id, it ? { ...level, items: [...level.items, { ...it, id, x: it.x + 0.4, y: it.y + 0.4 }] } : null)
    }
    case 'placement': {
      const p = level.placements.find((p) => p.id === sel.id)
      if (!p) return null
      const id = newId('p'), a = p.anchor
      const anchor = a.type === 'wall' ? { ...a, offset: a.offset + 0.3 } : { ...a, x: a.x + 0.3, y: a.y + 0.3 }
      return done(id, tidy({ ...level, placements: [...level.placements, { ...p, id, deviceId: null, anchor }] }))
    }
    case 'room': return null
  }
}

/** Arrow keys. */
export function nudge(level: Level, sel: Sel, by: Pt): Level | null {
  switch (sel.type) {
    case 'wall': return moveWall(level, sel.id, by)
    case 'opening': {
      const o = level.openings.find((o) => o.id === sel.id), w = o && level.walls.find((w) => w.id === o.wallId)
      return o && w ? patchOpening(level, o.id, { offset: o.offset + dot(by, wallDir(w)) }) : null
    }
    case 'item': {
      const it = level.items.find((i) => i.id === sel.id)
      return it ? patchItem(level, it.id, { x: it.x + by.x, y: it.y + by.y }) : null
    }
    case 'placement':
      return tidy(patchPlacement(level, sel.id, (p) => {
        const a = p.anchor, w = a.type === 'wall' && level.walls.find((w) => w.id === a.wallId)
        return { ...p, anchor: a.type === 'point' ? { ...a, x: a.x + by.x, y: a.y + by.y } : { ...a, offset: a.offset + (w ? dot(by, wallDir(w)) : 0) } }
      }))
    case 'room': return null
  }
}

// ── Rooms ────────────────────────────────────────────────────────────────────────────────────────────────────

/** "Bedroom", then "Bedroom 2": the type's name, numbered when the home already has one. */
export function nextRoomName(home: Home, type: RoomType, skip?: Id): string {
  const used = new Set(home.levels.flatMap((l) => l.rooms.filter((r) => r.id !== skip).map((r) => r.name)))
  const base = pick(ROOM_TYPES[type])
  for (let n = 1; ; n++) {
    const name = n === 1 ? base : `${base} ${n}`
    if (!used.has(name)) return name
  }
}

/** Names the closed contour around `at`, labelling it if it has no label yet. Null where there is no room. */
export function setRoom(level: Level, at: Pt, type: RoomType, name: string): { level: Level; id: Id } | null {
  const c = contourAt(contours(level), at)
  if (!c) return null
  if (c.label) return { id: c.label.id, level: { ...level, rooms: level.rooms.map((r) => (r.id === c.label!.id ? { ...r, type, name } : r)) } }
  const id = newId('r')
  return { id, level: { ...level, rooms: [...level.rooms, { id, type, name, anchor: labelPoint(c.polygon) }] } }
}

// ── Whole buildings ──────────────────────────────────────────────────────────────────────────────────────────

export const BUILDINGS = { garage: { w: 3.6, d: 6 }, annex: { w: 4, d: 3 } }
export type BuildingKind = keyof typeof BUILDINGS

/** Corners of a w×d rectangle whose first edge lies flush on the outside of the house nearest to `p`
 *  (free-standing around `p` when nothing is close). */
export function attachRect(level: Level, p: Pt, w: number, d: number): Pt[] {
  let best: { a: Pt; b: Pt; out: Pt } | undefined, bestD = Math.max(w, d)
  for (const poly of footprints(level))
    for (const [i, a] of poly.entries()) {
      const b = poly[(i + 1) % poly.length]!, dd = distToSegment(p, a, b), l = dist(a, b)
      if (dd >= bestD || l < 0.5) continue
      const n = { x: (b.y - a.y) / l, y: -(b.x - a.x) / l }
      const out = pointInPolygon(add(mid(a, b), n, 0.05), poly) ? { x: -n.x, y: -n.y } : n
      ;(best = { a, b, out }), (bestD = dd)
    }
  if (!best) {
    const c = gridPt(p)
    return [{ x: c.x - w / 2, y: c.y - d / 2 }, { x: c.x + w / 2, y: c.y - d / 2 }, { x: c.x + w / 2, y: c.y + d / 2 }, { x: c.x - w / 2, y: c.y + d / 2 }]
  }
  const len = dist(best.a, best.b), u = { x: (best.b.x - best.a.x) / len, y: (best.b.y - best.a.y) / len }
  let t = grid(dot(sub(p, best.a), u) - w / 2)
  t = Math.max(0, Math.min(len - w, t))
  if (len < w) t = 0
  const c0 = add(best.a, u, t), c1 = add(c0, u, w)
  return [c0, c1, add(c1, best.out, d), add(c0, best.out, d)]
}

/** A ready garage (door on the far side, room already named) or annex on the corners from attachRect. */
export function addBuilding(home: Home, levelId: Id, kind: BuildingKind, corners: Pt[]): Home {
  return inLevel(home, levelId, (level) => {
    let next = addOutline(level, corners, 0.3)
    if (kind !== 'garage') return next
    const far = nearestWall(next, mid(corners[2]!, corners[3]!), EPS)
    const door = far && fitOpening(next, { id: newId('o'), wallId: far.id, kind: 'garage', offset: wallLength(far) / 2, width: 2.5, height: 2.1, sill: 0 })
    if (door) next = { ...next, openings: [...next.openings, door] }
    return setRoom(next, mid(corners[0]!, corners[2]!), 'garage', nextRoomName(home, 'garage'))?.level ?? next
  })
}

// ── Levels ───────────────────────────────────────────────────────────────────────────────────────────────────

/** Stacks the levels with a slab between them. The lowest level that is not a basement keeps `ground` as its elevation. */
function stack(levels: Level[], ground: number): Level[] {
  const g = Math.max(0, levels.findIndex((l) => l.kind !== 'basement'))
  const out = levels.map((l) => ({ ...l }))
  if (out[g]) out[g].elevation = ground
  const mm = (v: number) => Math.round(v * 1000) / 1000
  for (let i = g + 1; i < out.length; i++) out[i]!.elevation = mm(out[i - 1]!.elevation + out[i - 1]!.height + SLAB)
  for (let i = g - 1; i >= 0; i--) out[i]!.elevation = mm(out[i + 1]!.elevation - SLAB - out[i]!.height)
  return out
}
const groundOf = (home: Home) => home.levels.find((l) => l.kind !== 'basement')?.elevation ?? 0

/** A new floor on top (under the attic), an attic above everything or a basement below.
 *  `copyWalls` starts it from the outer walls of the level it sits on (for a basement: the level above it). */
export function addLevel(home: Home, kind: Level['kind'], name: string, copyWalls: boolean): { home: Home; id: Id } {
  const levels = [...home.levels]
  const at = kind === 'basement' ? 0 : kind === 'floor' && levels.at(-1)?.kind === 'attic' ? levels.length - 1 : levels.length
  const source = kind === 'basement' ? levels[0] : levels[at - 1]
  const walls: Wall[] = !copyWalls || !source ? [] : footprints(source).flatMap((poly) =>
    poly.map((a, i) => {
      const b = poly[(i + 1) % poly.length]!
      return { id: newId('w'), a: { ...a }, b: { ...b }, thickness: nearestWall(source, mid(a, b), EPS)?.thickness ?? 0.3 }
    }))
  const level: Level = { id: newId('l'), name, kind, elevation: 0, height: kind === 'floor' ? 2.7 : 2.4, walls, openings: [], rooms: [], items: [], placements: [] }
  levels.splice(at, 0, level)
  return { home: { ...home, levels: stack(levels, groundOf(home)) }, id: level.id }
}

/** The last level cannot be deleted. */
export const deleteLevel = (home: Home, id: Id): Home =>
  home.levels.length < 2 ? home : { ...home, levels: stack(home.levels.filter((l) => l.id !== id), groundOf(home)) }

export const patchLevel = (home: Home, id: Id, patch: Partial<Pick<Level, 'name' | 'height'>>): Home =>
  ({ ...home, levels: stack(home.levels.map((l) => (l.id === id ? { ...l, ...patch } : l)), groundOf(home)) })

// ── Reading the plan ─────────────────────────────────────────────────────────────────────────────────────────

export type Hit = Sel | { type: 'corner'; at: Pt; id: Id }

const inItem = (it: Item, p: Pt) => {
  const r = (-it.rot * Math.PI) / 180, v = sub(p, it)
  return Math.abs(v.x * Math.cos(r) - v.y * Math.sin(r)) <= it.w / 2 && Math.abs(v.x * Math.sin(r) + v.y * Math.cos(r)) <= it.d / 2
}

/** What a tap at `p` means. `tol` is the finger's slack in metres. Small things win over the big things under them. */
export function hitTest(level: Level, p: Pt, tol: number): Hit | null {
  for (const pl of level.placements) {
    const at = placementPose(level, pl)
    if (at && dist(at, p) < Math.max(tol, 0.12)) return { type: 'placement', id: pl.id }
  }
  for (const o of level.openings) {
    const w = level.walls.find((w) => w.id === o.wallId)
    if (w && Math.abs(dot(sub(p, w.a), wallDir(w)) - o.offset) < o.width / 2 && distToSegment(p, w.a, w.b) < w.thickness / 2 + tol) return { type: 'opening', id: o.id }
  }
  const wallHit = (slack: number): Hit | null => {
    for (const w of level.walls) for (const at of [w.a, w.b]) if (dist(at, p) < Math.max(slack, w.thickness * 0.6)) return { type: 'corner', at, id: w.id }
    const w = level.walls.find((w) => distToSegment(p, w.a, w.b) < w.thickness / 2 + slack)
    return w ? { type: 'wall', id: w.id } : null
  }
  const exact = wallHit(0)
  if (exact) return exact
  const items = level.items.filter((it) => inItem(it, p)).sort((a, b) => a.w * a.d - b.w * b.d)
  if (items[0]) return { type: 'item', id: items[0].id }
  const near = wallHit(tol)
  if (near) return near
  const c = contourAt(contours(level), p)
  return c ? { type: 'room', id: c.id } : null
}

/** Box around everything drawn on the level, or null when it is empty. */
export function bounds(level: Level): { min: Pt; max: Pt } | null {
  const pts = [...level.walls.flatMap((w) => [w.a, w.b]), ...level.items.flatMap((i) => { const r = Math.hypot(i.w, i.d) / 2; return [{ x: i.x - r, y: i.y - r }, { x: i.x + r, y: i.y + r }] })]
  if (!pts.length) return null
  return { min: { x: Math.min(...pts.map((p) => p.x)), y: Math.min(...pts.map((p) => p.y)) }, max: { x: Math.max(...pts.map((p) => p.x)), y: Math.max(...pts.map((p) => p.y)) } }
}

export const isCatalogKind = (kind: string): kind is keyof typeof CATALOG => Object.hasOwn(CATALOG, kind)
