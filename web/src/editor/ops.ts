// Every edit of the plan document. Pure: each function returns a new Level or Home and leaves its input alone.
// Functions that can fail (no room, would collapse a wall) return null and the caller keeps what it had.
import { pick } from '../i18n'
import { CATALOG, ROOM_TYPES, catalogEntry, kindOf } from '../lib/catalog'
import {
  blocked, contourAt, contours, contoursOf, dist, distToSegment, firmWalls, fitOpening, footprints, houseWalls, labelSpot, lerp, lieOf, placementPose, pointInPolygon,
  pointOnWall, projectOnWall, reachOf, segmentHit, spotIn, standsOn, wallDir, wallLength, wallNormal,
} from '../lib/geometry'
import { snapItem } from '../scene/anchor'
import { rectangles } from '../scene/roof'
import { carry, isShelter, under } from '../scene/shelter'
import { along, drawnGate, gateFor, withDevice, withoutDevice } from '../scene/walls'
import { inward } from '../scene/yard'
import type { DeviceKind, Home, Id, Item, Level, Opening, OpeningKind, Placement, Pt, Room, RoomType, Wall } from '../lib/types'

export type Sel = { type: 'wall' | 'opening' | 'item' | 'placement' | 'room'; id: Id }
export type OpeningSize = Pick<Opening, 'width' | 'height' | 'sill'>

export const SLAB = 0.3
export const MIN_WALL = 0.1
/** 4.1 − 4 is a hair less than 0.1. */
export const tooShort = (length: number) => length < MIN_WALL - 1e-9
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
/** The wall runs along the line through `a` and `b`. */
const inLine = (w: Wall, a: Pt, b: Pt) => [w.a, w.b].every((p) => Math.abs(cross(sub(p, a), sub(b, a))) < EPS * dist(a, b))
const mid = (a: Pt, b: Pt) => lerp(a, b, 0.5)
/** A part of one wall runs where the other one does. */
const onTop = (w: Wall, o: Wall) => {
  if (!!o.fence !== !!w.fence || !inLine(o, w.a, w.b)) return false
  const d = wallDir(w), a = dot(sub(o.a, w.a), d), b = dot(sub(o.b, w.a), d)
  return Math.min(wallLength(w), Math.max(a, b)) - Math.max(0, Math.min(a, b)) > EPS
}
const turn = (d: number) => ((Math.round(d) % 360) + 360) % 360

export const inLevel = (home: Home, levelId: Id, f: (l: Level) => Level): Home =>
  ({ ...home, levels: home.levels.map((l) => (l.id === levelId ? f(l) : l)) })

// ── Walls ────────────────────────────────────────────────────────────────────────────────────────────────────

/** `openings` with `o` moved clear of a wall that has come to its corner or has grown there, if there is room for that. */
function aside(level: Level, before: Level, openings: Opening[], o: Opening): Opening[] {
  const to = blocked(level.walls, o, true) && !blocked(before.walls, o, true) && fitOpening({ ...level, openings }, o)
  return to ? openings.map((x) => (x.id === o.id ? to : x)) : openings
}

/** The openings after new walls were added to `before`. One that a new wall runs into gives way to it, as little as it can. Null where one cannot. */
function giveWay(level: Level, before: Level): Opening[] | null {
  let openings = level.openings
  for (const o of level.openings) {
    if (!blocked(level.walls, o)) {
      openings = aside(level, before, openings, o)
      continue
    }
    if (blocked(before.walls, o)) continue
    const steps = Array.from({ length: Math.ceil(o.width / 0.05) + 8 }, (_, i) => (i + 1) * 0.05)
    const to = steps.flatMap((s) => [o.offset - s, o.offset + s]).map((offset) => fitOpening({ ...level, openings }, { ...o, offset })).find((x) => x)
    if (!to) return null
    openings = openings.map((x) => (x === o ? to : x))
  }
  return openings
}

/** The openings that still have room after `before` was changed into `level`. Nothing moves in a wall that nobody touched. */
function refit(level: Level, before: Level): Opening[] {
  const openings: Opening[] = []
  for (const o of level.openings) {
    const w = level.walls.find((w) => w.id === o.wallId), was = before.openings.find((b) => b.id === o.id)
    if (!w) continue
    // One that a wall has been running into all along stays there: for it only its own wall counts.
    const stuck = !!was && blocked(before.walls, was), seen = (l: Level) => (stuck ? { ...l, walls: l.walls.filter((x) => x.id === o.wallId) } : l)
    // What had no proper place before does not hold the wall fast now.
    const fitted = before.walls.includes(w) ? (stuck || !blocked(level.walls, o) ? o : null) : (fitOpening({ ...seen(level), openings }, o) ?? (was && fitOpening(seen(before), was) ? null : o))
    if (fitted) openings.push(fitted)
  }
  return level.openings.reduce((all, o) => (before.walls.some((w) => w.id === o.wallId && level.walls.includes(w)) ? aside(level, before, all, o) : all), openings)
}

/** Restores what must always hold after `before` was changed into `level`: openings and wall devices sit on a wall, labels name a room. */
function tidy(level: Level, before: Level): Level {
  const openings = refit(level, before)
  // While a wall of a house is missing there is no roof over that part, and it comes back with the wall.
  const house = houseWalls(level.walls), closed = footprints(level)
  const ready = !house.some((w) => (['a', 'b'] as const).some((end) => !standsOn(house, w, end).length && !closed.some((f) => pointInPolygon(w[end], f))))
  const placements = along(level, openings, before).flatMap((p) => {
    if (p.anchor.type !== 'wall') return [ready ? landed(level, p) : p]
    const { wallId, offset } = p.anchor
    const w = level.walls.find((w) => w.id === wallId)
    return w ? [{ ...p, anchor: { ...p.anchor, offset: Math.max(0, Math.min(wallLength(w), offset)) } }] : []
  })
  const named = new Set(contours(level).map((c) => c.label?.id))
  return { ...level, openings, placements, rooms: level.rooms.filter((r) => named.has(r.id)) }
}

const reanchor = (walls: Wall[], rooms: Room[]): Room[] => {
  const list = contours({ walls, rooms }), spot = new Map(list.flatMap((c) => (c.label ? [[c.label.id, spotIn(c)] as const] : [])))
  return rooms.map((r) => (spot.has(r.id) ? { ...r, anchor: spot.get(r.id)! } : r))
}

type Ends = Map<Id, { a?: Pt; b?: Pt }>
const setEnd = (ends: Ends, id: Id, key: 'a' | 'b', p: Pt) => ends.set(id, { ...ends.get(id), [key]: p })

/** Moves wall ends. Walls that end on a moved wall follow it, openings keep their place in the world,
 *  and room labels stay in their rooms. Null if a wall would collapse (or, with `keepDirection`, flip over) or a door or a window lose its place. */
function reshape(level: Level, ends: Ends, keepDirection = false): Level | null {
  const moved = (w: Wall): Wall => ({ ...w, a: ends.get(w.id)?.a ?? w.a, b: ends.get(w.id)?.b ?? w.b })
  const given = new Map(ends), firm = firmWalls(level.walls)
  // A wall that follows takes along what ends on it, so this goes on until nothing moves. Walls that lean on each other in a ring only get closer, so their number is the limit.
  for (let pass = 0, again = true; again && pass <= level.walls.length; pass++) {
    again = false
    for (const w of level.walls)
      for (const key of ['a', 'b'] as const) {
        if (given.get(w.id)?.[key]) continue
        const p = w[key], stand = standsOn(firm.includes(w) ? firm : level.walls, w, key).find(({ wall: h }) => ends.has(h.id) && !same(p, h.a) && !same(p, h.b))
        if (!stand) continue
        const { wall: host, at } = stand, now = moved(host)
        // Two walls that meet there go on meeting: each on its own line they would come to different places, unless that is one line.
        const meets = level.walls.some((o) => o !== w && o !== host && Math.abs(cross(wallDir(o), wallDir(w))) > 0.01 && (same(o.a, p) || same(o.b, p)))
        const hit = meets || parallel(w, host) ? null : segmentHit(w.a, w.b, now.a, now.b)
        // Where they would only meet beyond its end, the wall keeps its share of the way instead.
        const to = hit && hit.u >= 0 && hit.u <= 1 ? lerp(w.a, w.b, hit.t) : lerp(now.a, now.b, dist(host.a, at) / wallLength(host))
        if (dist(to, moved(w)[key]) < 1e-6) continue
        setEnd(ends, w.id, key, to)
        // A wall that begins there and leads nowhere goes along.
        for (const o of level.walls) if (o !== w && !firm.includes(o)) for (const e of ['a', 'b'] as const) if (same(o[e], p) && !given.get(o.id)?.[e]) setEnd(ends, o.id, e, to)
        again = true
      }
  }

  const walls = level.walls.map((w) => (ends.has(w.id) ? moved(w) : w))
  let far = 0
  for (const [i, w] of walls.entries()) {
    const old = level.walls[i]!
    if (w === old) continue
    if (tooShort(wallLength(w)) || (keepDirection && dot(wallDir(w), wallDir(old)) <= 0)) return null
    // Two walls in one place would close each other's doors.
    if (walls.some((o, k) => k !== i && onTop(w, o) && !onTop(old, level.walls[k]!))) return null
    far = Math.max(far, dist(w.a, old.a), dist(w.b, old.b))
  }
  // A long drag could carry a wall across a room's label and hand the name to the neighbour:
  // walk there in short steps, re-centring the labels on the way.
  let rooms = reanchor(level.walls, level.rooms)
  const steps = Math.min(60, Math.ceil(far / 0.2))
  for (let k = 1; k <= steps; k++)
    rooms = reanchor(walls.map((w, i) => ({ ...w, a: lerp(level.walls[i]!.a, w.a, k / steps), b: lerp(level.walls[i]!.b, w.b, k / steps) })), rooms)

  const along = (id: Id, offset: number) => {
    const i = level.walls.findIndex((w) => w.id === id), old = level.walls[i], w = walls[i]
    if (!old || !w) return offset
    // From the end that stays, so that a wall which turns keeps its doors apart.
    return offset + (same(old.a, w.a) ? 0 : same(old.b, w.b) ? wallLength(w) - wallLength(old) : dot(sub(old.a, w.a), wallDir(w)))
  }
  const next = tidy({
    ...level, walls, rooms,
    openings: level.openings.map((o) => ({ ...o, offset: along(o.wallId, o.offset) })),
    placements: level.placements.map((p) => (p.anchor.type === 'wall' ? { ...p, anchor: { ...p.anchor, offset: along(p.anchor.wallId, p.anchor.offset) } } : p)),
  }, level)
  return next.openings.length < level.openings.length || buries(level, next) ? null : next
}
/** Beside the rooms of a basement there is only earth: nothing that stood in one ends up there. */
function buries(before: Level, next: Level): boolean {
  if (before.elevation >= 0) return false
  const [was, now] = [contours(before), contours(next)]
  // Nothing is closed yet: no room, no earth.
  if (!was.length && !now.length) return false
  const lost = (a: Pt | null, b: Pt | null) => !!a && !!b && (!was.length || !!contourAt(was, a)) && !contourAt(now, b)
  // What hangs on a wall goes with it, and may hang on what is left of it outside.
  return before.items.some((i) => lost(i, i)) || next.placements.some((p) => { const old = before.placements.find((o) => o.id === p.id); return !!old && lost(placementPose(before, old), placementPose(next, p)) })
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
  // It runs along what holds it, and not along a wall that leads nowhere.
  const ends: Ends = new Map(), firm = firmWalls(level.walls), held = firm.includes(w) ? firm : level.walls
  for (const key of ['a', 'b'] as const) {
    const p = w[key]
    const shared = level.walls.flatMap((o) => (o === w ? [] : (['a', 'b'] as const).filter((e) => same(o[e], p)).map((e) => ({ o, e }))))
    const turning = shared.filter((s) => !parallel(s.o, w))
    const inLine = shared.filter((s) => parallel(s.o, w)), straight = inLine.filter((s) => firm.includes(s.o))
    const rail = turning.find((s) => held.includes(s.o))?.o ?? standsOn(held, w, key).find((s) => !parallel(s.wall, w))?.wall ?? turning[0]?.o
    const hit = rail && segmentHit(rail.a, rail.b, line.a, line.b)
    // A wall that ends in the middle of another one must not leave it at the side, but may come back to its corner.
    const rest = hit && rail ? Math.min(hit.t, 1 - hit.t) * wallLength(rail) : 0
    if (rail && !turning.some((s) => s.o === rail) && (!hit || (tooShort(rest) && Math.abs(rest) > EPS))) return null
    const to = hit ? lerp(rail.a, rail.b, hit.t) : line[key]
    setEnd(ends, id, key, to)
    // A wall continuing straight on pins the corner: then the neighbours only grow to reach the new end, never shrink, and none does where one of them is already.
    if (!straight.length || turning.every((s) => distToSegment(to, s.o.a, s.o.b) > EPS)) for (const s of turning) setEnd(ends, s.o.id, s.e, to)
    // On the other side of a wall that both end on, it stays.
    if (!rail) for (const s of straight) setEnd(ends, s.o.id, s.e, to)
    // One that leads nowhere holds nothing: it goes along, as a whole where its other end is free, and so does whatever goes on from there.
    const along = (o: Wall, e: 'a' | 'b') => {
      const other = e === 'a' ? 'b' : 'a', far = o[other], there = { x: far.x + to.x - p.x, y: far.y + to.y - p.y }
      setEnd(ends, o.id, e, { x: o[e].x + to.x - p.x, y: o[e].y + to.y - p.y })
      const next = level.walls.flatMap((x) => (x === o ? [] : (['a', 'b'] as const).filter((k) => same(x[k], far)).map((k) => ({ x, k }))))
      // In the middle of another wall it is held as well.
      if (standsOn(level.walls, o, other).some(({ wall: x }) => !same(far, x.a) && !same(far, x.b))) return
      if (next.some(({ x }) => ends.has(x.id) || !parallel(x, w) || firm.includes(x))) return
      setEnd(ends, o.id, other, there)
      for (const { x, k } of next) along(x, k)
    }
    for (const { o, e } of inLine) if (!straight.some((s) => s.o === o)) along(o, e)
  }
  return reshape(level, ends, true)
}

/** Sets the exact length by moving the wall's `b` corner, or `a` when `b` stands in the middle of another wall. Null between two such walls: one of them would lose it. */
export function setWallLength(level: Level, id: Id, length: number): Level | null {
  const w = level.walls.find((w) => w.id === id)
  if (!w || tooShort(length)) return null
  const stands = (key: 'a' | 'b') => standsOn(level.walls, w, key).some(({ wall: o }) => !same(w[key], o.a) && !same(w[key], o.b))
  if (!stands('b')) return moveCorner(level, w.b, add(w.a, wallDir(w), length))
  return stands('a') ? null : moveCorner(level, w.a, add(w.b, wallDir(w), -length))
}

/** Partitions are thinner than outer walls. */
const thicknessFor = (level: Level, a: Pt, b: Pt) => (contourAt(contours(level), mid(a, b)) ? 0.15 : 0.3)

type Added = { level: Level; ids: Id[] } | null
/** The first room of a basement: whatever stands beside it would stand in the earth. Later only what gave way to a new wall may end up there. */
const closedOver = (before: Level, next: Level) => before.elevation < 0 && buries(contours({ walls: before.walls, rooms: [] }).length ? { ...before, items: [], placements: before.placements.filter((p) => !next.placements.includes(p)) } : before, next)
/** Adds a wall from a to b, leaving out the parts where a wall already runs, so two walls never lie on each other. Null where a door or a window is in the way and has no room to give way. */
export function addWall(level: Level, a: Pt, b: Pt, thickness?: number, fence?: number): Added {
  const made = layWall(level, a, b, thickness, fence)
  return made && closedOver(level, made.level) ? null : made
}
function layWall(level: Level, a: Pt, b: Pt, thickness = thicknessFor(level, a, b), fence?: number): Added {
  const len = dist(a, b)
  if (tooShort(len)) return { level, ids: [] }
  const d = { x: (b.x - a.x) / len, y: (b.y - a.y) / len }
  // A fence closes no room, so a wall drawn along one is still needed.
  const covered = (fence ? level.walls : houseWalls(level.walls))
    .filter((w) => inLine(w, a, b))
    .map((w) => [dot(sub(w.a, a), d), dot(sub(w.b, a), d)].sort((x, y) => x - y) as [number, number])
    .sort((x, y) => x[0] - y[0])
  const walls: Wall[] = []
  const piece = (s: number, e: number) => {
    if (!tooShort(e - s)) walls.push({ id: newId('w'), a: add(a, d, s), b: add(a, d, e), thickness, ...(fence && { fence }) })
  }
  let pos = 0
  for (const [s, e] of covered) {
    piece(pos, Math.min(s, len))
    pos = Math.max(pos, e)
  }
  piece(pos, len)
  // A new wall may run right through a label's anchor, or close a smaller room round it: move the labels back into the middle of their rooms.
  const all = [...level.walls, ...walls], old = contours({ walls: level.walls, rooms: [] }), list = contours({ walls: all, rooms: [] })
  const rooms = level.rooms.map((r) => {
    const was = contourAt(old, r.anchor), still = list.find((c) => c.id === was?.id)
    if (still || !was) return still ? { ...r, anchor: spotIn(still) } : r
    // A room that is divided keeps its name on the side where it was written.
    return { ...r, anchor: [labelSpot(was), spotIn(was)].find((p) => all.every((w) => distToSegment(p, w.a, w.b) > w.thickness / 2)) ?? r.anchor }
  })
  const openings = giveWay({ ...level, walls: all }, level)
  if (!openings) return null
  return { level: { ...level, walls: all, openings, placements: along(level, openings), rooms: reanchor(all, rooms) }, ids: walls.map((w) => w.id) }
}

export const FENCE = 0.08
/** A fence round everything on the level, three metres off. */
export function addFence(level: Level, height: number): Level {
  const b = bounds(level)
  if (!b) return level
  const p = gridPt(add(b.min, { x: -3, y: -3 })), q = gridPt(add(b.max, { x: 3, y: 3 }))
  const corners = [p, { x: q.x, y: p.y }, q, { x: p.x, y: q.y }]
  return corners.reduce((l, c, i) => addWall(l, c, corners[(i + 1) % 4]!, FENCE, height)?.level ?? l, level)
}

/** Walls around a closed outline, reusing the walls already there. */
function addOutline(level: Level, corners: Pt[], thickness?: number): Level | null {
  // Decide thickness against the level as it was, or the first edges would make the last ones look like partitions.
  const edges = corners.map((c, i) => [c, corners[(i + 1) % corners.length]!] as const)
  const thick = edges.map(([a, b]) => thickness ?? thicknessFor(level, a, b))
  const next = edges.reduce<Level | null>((l, [a, b], i) => l && (layWall(l, a, b, thick[i])?.level ?? null), level)
  // Three sides and a wall that was there may close the half beside it first.
  return next && closedOver(level, next) ? null : next
}

/** The room tool: a rectangle between two opposite corners. The same level if it is too small to be a room or there already, null if it cannot be drawn there. */
export function addRoomRect(level: Level, p: Pt, q: Pt): Level | null {
  if (Math.abs(p.x - q.x) < 0.5 || Math.abs(p.y - q.y) < 0.5) return level
  // A wall that ends a few centimetres beside a corner is meant to meet it: the rest is too short for a wall, and the room would stay open there.
  const ends = houseWalls(level.walls).flatMap((w) => [w.a, w.b])
  const meet = (v: number, axis: 'x' | 'y', across: 'x' | 'y') => {
    const near = ends.filter((e) => [p[across], q[across]].some((o) => Math.abs(e[across] - o) < EPS)).map((e) => e[axis]).sort((a, b) => Math.abs(a - v) - Math.abs(b - v))[0]
    return near !== undefined && tooShort(Math.abs(near - v)) ? near : v
  }
  const [x0, x1] = [p.x, q.x].map((v) => meet(v, 'x', 'y')), [y0, y1] = [p.y, q.y].map((v) => meet(v, 'y', 'x'))
  const next = addOutline(level, [{ x: x0!, y: y0! }, { x: x1!, y: y0! }, { x: x1!, y: y1! }, { x: x0!, y: y1! }])
  return next && next.walls.length <= level.walls.length ? level : next
}

/** The same level where things of a basement would end up in the earth. */
export function deleteWall(level: Level, id: Id): Level {
  const next = tidy({
    ...level,
    walls: level.walls.filter((w) => w.id !== id),
    openings: level.openings.filter((o) => o.wallId !== id),
    placements: level.placements.filter((p) => p.anchor.type !== 'wall' || p.anchor.wallId !== id),
  }, level)
  // Without any room left it is being drawn anew.
  return contours(next).length && buries(level, next) ? level : next
}

/** Null where a door or a window would lose its place, as a thicker wall takes more of the corner, or where it closes a basement beside what stands there. What hangs on a fence comes down with it. */
export function patchWall(level: Level, id: Id, patch: Partial<Wall>): Level | null {
  const next = { ...level, walls: level.walls.map((w) => (w.id === id ? { ...w, ...patch } : w)) }
  // Gates that were drawn for their drives are as high as the fence lets them.
  const drawn = new Map(level.placements.map((p) => [drawnGate(level, p)?.id, p]))
  const grown = { ...next, openings: level.openings.map((o) => (drawn.has(o.id) && gateFor(next, drawn.get(o.id)!, o.id)) || o) }, openings = refit(grown, level)
  const placements = along(grown, openings).map((p) => (p.anchor.type === 'wall' && p.anchor.wallId === id ? { ...p, anchor: { ...p.anchor, height: reachOf(next.walls.find((w) => w.id === id), p.anchor.height) } } : p))
  const done = { ...next, openings, placements }
  return openings.length < level.openings.length || buries(level, done) ? null : done
}

// ── Openings ─────────────────────────────────────────────────────────────────────────────────────────────────

const nearestWall = (level: Level, p: Pt, reach: number): Wall | undefined => {
  let best: Wall | undefined, bestD = reach
  for (const w of level.walls) {
    const d = distToSegment(p, w.a, w.b)
    if (d < bestD) (best = w), (bestD = d)
  }
  return best
}

/** Where an opening would go for a pointer at `p`, `held` beside its middle: on the nearest wall, `ok` when fitOpening accepts it. A door swings to the side the pointer is on. */
export function openingAt(level: Level, kind: OpeningKind, size: OpeningSize & Pick<Opening, 'side' | 'hinge'>, p: Pt, id: Id = 'ghost', held = 0): { opening: Opening; ok: boolean } | null {
  const w = nearestWall(kind === 'window' ? { ...level, walls: houseWalls(level.walls) } : level, p, 1.5)
  if (!w) return null
  const at = projectOnWall(w, add(p, wallDir(w), -held))
  const o: Opening = { id, wallId: w.id, kind, offset: grid(at.offset), width: size.width, height: size.height, sill: size.sill }
  // Inside the wall itself a door keeps its side, so that sliding it along the middle does not make it flutter.
  if (kind === 'door') {
    o.side = at.distance < w.thickness / 2 ? (size.side ?? at.side) : at.side
    if (size.hinge) o.hinge = size.hinge
  }
  const fitted = fitOpening(level, o)
  return { opening: fitted ?? o, ok: !!fitted }
}

export const addOpening = (level: Level, o: Opening): Level => withOpening(level, { ...o, id: newId('o') })
/** The sensors of the others stay with them. */
function withOpening(level: Level, o: Opening): Level {
  const openings = [...level.openings, o]
  return { ...level, openings, placements: along(level, openings) }
}

/** Resizes or moves an opening if the result still fits its wall. */
export function patchOpening(level: Level, id: Id, patch: Partial<Opening>): Level | null {
  const o = level.openings.find((o) => o.id === id)
  const to = o && { ...o, ...patch }
  // One that a wall runs into may stay there, whatever else changes about it.
  const stays = o && to && to.wallId === o.wallId && to.offset === o.offset && to.width <= o.width
  const fitted = to && (fitOpening(level, to) ?? (stays ? fitOpening({ ...level, walls: level.walls.filter((w) => w.id === o.wallId) }, to) : null))
  if (!fitted) return null
  const openings = level.openings.map((x) => (x.id === id ? fitted : x)), next = { ...level, openings, placements: along(level, openings) }
  return buries(level, next) ? null : next
}

/** Slides an opening along its wall, or onto another wall the pointer is closer to. */
/** `held` is how far along the wall from its middle it was taken hold of. */
export function moveOpening(level: Level, id: Id, p: Pt, held = 0): Level | null {
  const o = level.openings.find((o) => o.id === id), w = o && nearestWall(o.kind === 'window' ? { ...level, walls: houseWalls(level.walls) } : level, p, 1.5)
  const at = o && openingAt(level, o.kind, o, p, id, w?.id === o.wallId ? held : 0)
  return at?.ok ? patchOpening(level, id, { wallId: at.opening.wallId, offset: at.opening.offset, side: at.opening.side }) : null
}

// ── Furniture and equipment ──────────────────────────────────────────────────────────────────────────────────

/** Things as large as the ground they are given: they are drawn like a room. */
export const AREAS = new Set(['pond', 'pool', 'terrace', 'rug', 'gazebo', 'canopy'])

export function newItem(kind: string): Item | null {
  const c = catalogEntry(kind)
  return c ? { id: newId('i'), kind, x: 0, y: 0, rot: 0, w: c.w, d: c.d, h: c.h, ...(c.energy && { energy: { ...c.energy } }), ...(c.mount && { mount: c.mount }) } : null
}
/** Beside a basement there is only earth: nothing could be seen or picked there. */
export function inEarth(level: Level, p: Pt): boolean {
  const rooms = level.elevation < 0 ? contoursOf(level) : []
  return !!rooms.length && !contourAt(rooms, p)
}

/** The same, turned as it will lie there: panels follow the roof under them. */
export function itemAt(level: Level, kind: string, at: Pt): Item | null {
  const it = newItem(kind), solar = it?.kind === 'solar'
  const top = solar && footprints(level).find((f) => pointInPolygon(at, f)), shed = solar && !top && level.items.find((i) => isShelter(i.kind) && under(i, at))
  // An annex has a roof of its own.
  const part = top && (rectangles(top)?.find((r) => pointInPolygon(at, r)) ?? top)
  return it && { ...it, ...(part && { rot: lieOf(part) }), ...(shed && { rot: (shed.rot + (shed.kind === 'gazebo' && shed.d > shed.w ? 90 : 0)) % 360 }) }
}

export function patchItem(level: Level, id: Id, patch: Partial<Item>): Level {
  const from = level.items.find((i) => i.id === id)
  if (!from) return level
  const to = { ...from, ...patch }, carried = carry(level, from, to)
  const next = { ...carried, items: carried.items.map((i) => (i.id === id ? to : i)) }
  return without(level, from, next)
}

export function moveItem(level: Level, id: Id, p: Pt): Level | null {
  const it = level.items.find((i) => i.id === id), to = it && snapItem(level, it, p)
  return to && !inEarth(level, { ...it, ...to }) ? patchItem(level, id, to) : null
}

/** 15° steps, pulled to the right angles when close. */
export const snapRot = (d: number) => {
  const square = Math.round(d / 90) * 90
  return turn(Math.abs(d - square) <= 10 ? square : Math.round(d / 15) * 15)
}

// ── Devices ──────────────────────────────────────────────────────────────────────────────────────────────────

/** Is there a roof over what stands on one? The eaves reach out a little. */
const roofed = (level: Level, p: Pt) =>
  level.items.some((i) => isShelter(i.kind) && under(i, p)) || footprints(level).some((f) => pointInPolygon(p, f) || f.some((a, i) => distToSegment(p, a, f[(i + 1) % f.length]!) < 0.6))
/** What was on a roof that is not there any more stands on the ground. */
const landed = (level: Level, p: Placement): Placement =>
  p.anchor.type === 'point' && p.anchor.on && !roofed(level, p.anchor) ? { ...p, anchor: { type: 'point', x: p.anchor.x, y: p.anchor.y, height: p.kind === 'solar' ? 0 : kindOf(p.kind).height } } : p
/** `next` is `level` after `it` was changed or taken away: what stood on its roof comes down if there is none any more. */
function without(level: Level, it: Item, next: Level): Level {
  if (!isShelter(it.kind)) return next
  const on = new Set(level.placements.filter((p) => p.anchor.type === 'point' && under(it, p.anchor)).map((p) => p.id))
  return { ...next, placements: next.placements.map((p) => (on.has(p.id) ? landed(next, p) : p)) }
}

function anchorAt(level: Level, p: Pt, height: number, onWall: boolean): Placement['anchor'] {
  const w = onWall ? nearestWall(level, p, Infinity) : undefined
  if (!w) return { type: 'point', ...gridPt(p), height }
  const pr = projectOnWall(w, p)
  return inward(level, { type: 'wall', wallId: w.id, offset: grid(pr.offset), height: reachOf(w, height), side: pr.side })
}

export function newPlacement(level: Level, kind: DeviceKind, p: Pt): Placement {
  const k = kindOf(kind)
  // Panels stand in the garden; only what is put on a wall, or indoors, is their inverter.
  const lawn = kind === 'solar' && !contourAt(contours(level), p) && !nearestWall(level, p, 0.5)
  return {
    id: newId('p'), deviceId: null, kind, rot: 0, anchor: anchorAt(level, p, lawn ? 0 : k.height, k.mount === 'wall' && !lawn),
    ...(kind === 'camera' && { camera: { fov: 100, range: 8, tiltDeg: 15 } }),
  }
}

export const patchPlacement = (level: Level, id: Id, f: (p: Placement) => Placement): Level =>
  ({ ...level, placements: level.placements.map((p) => (p.id === id ? f(p) : p)) })

/** In the ground beside a basement, where nobody would find it. A wall may go on into the earth, too. */
export const buried = (level: Level, p: Placement) => { const at = placementPose(level, p); return !!at && inEarth(level, at) }
/** Wall devices slide along and between walls, the others move freely. */
export function movePlacement(level: Level, id: Id, p: Pt): Level {
  const pl = level.placements.find((p) => p.id === id)
  if (!pl) return level
  const next = { ...pl, anchor: pl.anchor.type === 'point' ? { ...pl.anchor, ...gridPt(p) } : anchorAt(level, p, pl.anchor.height, true) }
  return buried(level, next) ? level : withDevice(level, landed(level, next))
}

// ── Whatever is selected ─────────────────────────────────────────────────────────────────────────────────────

export function remove(level: Level, sel: Sel): Level {
  switch (sel.type) {
    case 'wall': return deleteWall(level, sel.id)
    case 'opening': return { ...level, openings: level.openings.filter((o) => o.id !== sel.id) }
    case 'item': {
      const it = level.items.find((i) => i.id === sel.id), left = { ...level, items: level.items.filter((i) => i !== it) }
      return it ? without(level, it, left) : left
    }
    case 'placement': return withoutDevice(level, sel.id)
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
      return done(made?.ids[0] ?? '', made?.ids.length ? made.level : null)
    }
    case 'opening': {
      const o = level.openings.find((o) => o.id === sel.id)
      if (!o) return null
      const id = newId('o'), step = o.width + 0.4
      const copy = [o.offset + step, o.offset - step].map((offset) => fitOpening(level, { ...o, id, offset })).find((c) => c && Math.abs(c.offset - o.offset) >= o.width)
      return done(id, copy ? withOpening(level, copy) : null)
    }
    case 'item': {
      const it = level.items.find((i) => i.id === sel.id)
      const id = newId('i'), at = it && [[1, 1], [-1, 1], [1, -1], [-1, -1]].map(([x, y]) => ({ x: it.x + 0.4 * x!, y: it.y + 0.4 * y! })).find((q) => !inEarth(level, q))
      return done(id, at ? { ...level, items: [...level.items, { ...it, id, ...at }] } : null)
    }
    case 'placement': {
      const p = level.placements.find((p) => p.id === sel.id)
      if (!p) return null
      const id = newId('p'), a = p.anchor, wall = a.type === 'wall' && level.walls.find((w) => w.id === a.wallId)
      if (a.type === 'wall' && !wall) return null
      // Beside it on either side, where nothing hangs yet: one on top of the other could not be picked.
      const taken = level.placements.flatMap((o) => (o.anchor.type === 'wall' && a.type === 'wall' && o.anchor.wallId === a.wallId ? [o.anchor.offset] : []))
      const steps = wall && a.type === 'wall' ? Array.from({ length: Math.ceil(wallLength(wall) / 0.3) }, (_, i) => [a.offset + (i + 1) * 0.3, a.offset - (i + 1) * 0.3]).flat() : []
      const offset = wall ? steps.find((x) => x >= 0 && x <= wallLength(wall) && taken.every((o) => Math.abs(o - x) > 0.15) && !(a.type === 'wall' && buried(level, { ...p, anchor: { ...a, offset: x } }))) : 0
      if (offset === undefined) return null
      // Beside a basement there is only earth.
      const inside = level.elevation < 0 ? contours(level) : []
      const free = (q: Pt) => (!inside.length || !!contourAt(inside, q)) && level.placements.every((o) => o.anchor.type !== 'point' || dist(o.anchor, q) > 0.15)
      const round = a.type === 'point' ? [1, 2, 3, 4, 5].flatMap((k) => [[k, k], [-k, k], [k, -k], [-k, -k]].map(([x, y]) => ({ x: a.x + 0.3 * x!, y: a.y + 0.3 * y! }))) : []
      const spot = round.find(free) ?? (inside.length ? undefined : round[0])
      if (a.type === 'point' && !spot) return null
      const anchor = a.type === 'wall' ? { ...a, offset } : { ...a, ...spot }
      return done(id, tidy({ ...level, placements: [...level.placements, { ...p, id, deviceId: null, anchor }] }, level))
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
      return it && !inEarth(level, add(it, by)) ? patchItem(level, it.id, { x: it.x + by.x, y: it.y + by.y }) : null
    }
    case 'placement': {
      const p = level.placements.find((p) => p.id === sel.id)
      if (!p) return null
      const a = p.anchor, w = a.type === 'wall' && level.walls.find((w) => w.id === a.wallId)
      const next: Placement = { ...p, anchor: a.type === 'point' ? { ...a, x: a.x + by.x, y: a.y + by.y } : { ...a, offset: a.offset + (w ? dot(by, wallDir(w)) : 0) } }
      return buried(level, next) ? null : tidy(withDevice(level, landed(level, next)), level)
    }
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
  const list = contours(level), c = contourAt(list, at)
  if (!c) return null
  if (c.label) return { id: c.label.id, level: { ...level, rooms: level.rooms.map((r) => (r.id === c.label!.id ? { ...r, type, name } : r)) } }
  const id = newId('r')
  return { id, level: { ...level, rooms: [...level.rooms, { id, type, name, anchor: spotIn(c) }] } }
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
  // What is left over would be too short for a wall, and the building open there.
  if (len < w && tooShort(w - len)) w = len
  let t = grid(dot(sub(p, best.a), u) - w / 2)
  t = Math.max(0, Math.min(len - w, t))
  if (len < w) t = 0
  const c0 = add(best.a, u, t), c1 = add(c0, u, w)
  return [c0, c1, add(c1, best.out, d), add(c0, best.out, d)]
}

/** A ready garage (door on the far side, room already named) or annex on the corners from attachRect. Null where it cannot be drawn. */
export function addBuilding(home: Home, levelId: Id, kind: BuildingKind, corners: Pt[]): Home | null {
  const level = home.levels.find((l) => l.id === levelId), built = level && addOutline(level, corners, 0.3)
  return built ? inLevel(home, levelId, () => {
    let next = built
    if (kind !== 'garage') return next
    // The wall there may be an older one, longer than the garage or only half as long. One that only crosses it is not meant.
    const gate = mid(corners[2]!, corners[3]!), far = nearestWall({ ...next, walls: houseWalls(next.walls).filter((w) => inLine(w, corners[2]!, corners[3]!)) }, gate, EPS)
    const door = far && fitOpening(next, { id: newId('o'), wallId: far.id, kind: 'garage', offset: projectOnWall(far, gate).offset, width: 2.5, height: 2.1, sill: 0 })
    if (door && dist(pointOnWall(far, door.offset), gate) <= (dist(corners[2]!, corners[3]!) - door.width) / 2) next = { ...next, openings: [...next.openings, door] }
    return setRoom(next, mid(corners[0]!, corners[2]!), 'garage', nextRoomName(home, 'garage'))?.level ?? next
  }) : null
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
  // Under an attic that stands on the ground there is nothing but the attic itself.
  const source = kind === 'basement' ? levels[0] : levels[at - 1] ?? levels[at]
  const walls: Wall[] = !copyWalls || !source ? [] : footprints(source).flatMap((poly) =>
    poly.map((a, i) => {
      const b = poly[(i + 1) % poly.length]!
      // Not of the partition that ends there.
      const under = { ...source, walls: source.walls.filter((w) => !w.fence && inLine(w, a, b)) }
      return { id: newId('w'), a: { ...a }, b: { ...b }, thickness: nearestWall(under, mid(a, b), Infinity)?.thickness ?? 0.3 }
    }))
  const level: Level = { id: newId('l'), name, kind, elevation: 0, height: kind === 'floor' ? 2.7 : 2.4, walls, openings: [], rooms: [], items: [], placements: [] }
  levels.splice(at, 0, level)
  return { home: { ...home, levels: stack(levels, groundOf(home)) }, id: level.id }
}

/** The last level over the ground cannot be deleted: a basement alone would come up in its place. */
export const deleteLevel = (home: Home, id: Id): Home => {
  const left = home.levels.filter((l) => l.id !== id)
  return left.some((l) => l.kind !== 'basement') ? { ...home, levels: stack(left, groundOf(home)) } : home
}

export const patchLevel = (home: Home, id: Id, patch: Partial<Pick<Level, 'name' | 'height'>>): Home =>
  ({ ...home, levels: stack(home.levels.map((l) => (l.id === id ? { ...l, ...patch } : l)), groundOf(home)) })

// ── Reading the plan ─────────────────────────────────────────────────────────────────────────────────────────

export type Hit = Sel | { type: 'corner'; at: Pt; id: Id }

const inItem = (it: Item, p: Pt) => {
  const r = (-it.rot * Math.PI) / 180, v = sub(p, it)
  return Math.abs(v.x * Math.cos(r) - v.y * Math.sin(r)) <= it.w / 2 && Math.abs(v.x * Math.sin(r) + v.y * Math.cos(r)) <= it.d / 2
}

const DOT = 0.12
/** The devices whose dots lie on this one, itself included: a socket under its switch. */
function heap(level: Level, id: Id): Id[] {
  const at = (p?: Placement) => p && placementPose(level, p), here = at(level.placements.find((p) => p.id === id))
  return here ? level.placements.filter((p) => { const o = at(p); return o && dist(o, here) < DOT }).map((p) => p.id) : []
}
const byFar = (level: Level, p: Pt) => level.placements.flatMap((pl) => { const at = placementPose(level, pl); return at ? [{ id: pl.id, far: dist(at, p) }] : [] }).sort((a, b) => a.far - b.far)
/** The one that comes after it when the dots at `p` are tapped once more. */
export function nextInHeap(level: Level, id: Id, p: Pt): Id {
  // Those round the dot under the finger: round each of a row there would be others.
  const all = heap(level, byFar(level, p)[0]?.id ?? id)
  return all[(all.indexOf(id) + 1) % all.length] ?? id
}

/** What a tap at `p` means. `tol` is the finger's slack in metres. Small things win over the big things under them, and whatever stands on a rug over the rug. `held` is chosen already: of several on one spot it stays in the hand. */
export function hitTest(level: Level, p: Pt, tol: number, held?: Id): Hit | null {
  const dots = byFar(level, p)
  if (dots[0] && dots[0].far < Math.max(tol, DOT)) return { type: 'placement', id: held && heap(level, dots[0].id).includes(held) ? held : dots[0].id }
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
  // Of two alike the one that is drawn on top: a copy lies half on what it was made from.
  const items = level.items.filter((it) => inItem(it, p)).reverse().sort((a, b) => +AREAS.has(a.kind) - +AREAS.has(b.kind) || a.w * a.d - b.w * b.d)
  if (items[0]) return { type: 'item', id: items[0].id }
  const near = wallHit(tol)
  if (near) return near
  const c = contourAt(contours(level), p)
  return c ? { type: 'room', id: c.id } : null
}

/** Box around everything drawn on the level, or null when it is empty. */
export function bounds(level: Level): { min: Pt; max: Pt } | null {
  const pts = [...level.walls.flatMap((w) => [w.a, w.b]), ...level.placements.flatMap((p) => (p.anchor.type === 'point' ? [p.anchor] : [])), ...level.items.flatMap((i) => { const r = Math.hypot(i.w, i.d) / 2; return [{ x: i.x - r, y: i.y - r }, { x: i.x + r, y: i.y + r }] })]
  if (!pts.length) return null
  return { min: { x: Math.min(...pts.map((p) => p.x)), y: Math.min(...pts.map((p) => p.y)) }, max: { x: Math.max(...pts.map((p) => p.x)), y: Math.max(...pts.map((p) => p.y)) } }
}

export const isCatalogKind = (kind: string): kind is keyof typeof CATALOG => Object.hasOwn(CATALOG, kind)
