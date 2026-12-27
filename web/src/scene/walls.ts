// Walls split around their openings, and what fills the openings: frames, glass, door leaves, garage doors.
import * as THREE from 'three'
import { contoursOf, fitOpening, placementPose, pointOnWall, projectOnWall, reachOf, roomOf, same, wallDir, wallLength, wallNormal, wallOutline } from '../lib/geometry'
import type { Id, Level, Opening, Placement, Pt, Wall } from '../lib/types'
import { Builder, PAL } from './build'
import { Mesher, offsetPolygon } from './geo'
import { postsOf, runsOf } from '../lib/fence'
import { lid } from './materials'
import { coveredOpening, nearestOpening, openingOf } from './things'

const LAP = 0.006
export interface WallPiece { poly: Pt[]; y0: number; y1: number }

/** The wall's body as vertical prisms: full-height spans between openings, a piece below each sill and a lintel above. */
export function wallPieces(w: Wall, walls: Wall[], openings: Opening[], height: number): WallPiece[] {
  const L = wallLength(w)
  if (L < 0.01) return []
  const [al, a, ar, br, b, bl] = wallOutline(w, walls) as [Pt, Pt, Pt, Pt, Pt, Pt]
  const d = wallDir(w), n = wallNormal(w), half = w.thickness / 2
  const edge = (u: number, side: 1 | -1): Pt => ({ x: w.a.x + d.x * u + n.x * half * side, y: w.a.y + d.y * u + n.y * half * side })
  const span = (u0: number, u1: number): Pt[] => [
    ...(u0 <= 0 ? [al, a, ar] : [edge(u0, 1), edge(u0, -1)]),
    ...(u1 >= L ? [br, b, bl] : [edge(u1, -1), edge(u1, 1)]),
  ]
  const cuts = openings
    .filter((o) => o.wallId === w.id)
    .map((o) => ({ o, u0: Math.max(0, o.offset - o.width / 2), u1: Math.min(L, o.offset + o.width / 2) }))
    .filter((c) => c.u1 > c.u0)
    .sort((p, q) => p.u0 - q.u0)
  const out: WallPiece[] = []
  let u = 0
  for (const c of cuts) {
    const u0 = Math.max(c.u0, u)
    if (u0 > u + 1e-4) out.push({ poly: span(u, u0), y0: 0, y1: height })
    if (c.u1 > u0) {
      const sill = Math.min(c.o.sill, height), top = Math.min(c.o.sill + c.o.height, height)
      // They reach a little into the spans beside them: faces that only touch let a hairline of the inside through.
      const poly = span(u0 - LAP, c.u1 + LAP)
      if (sill > 0.01) out.push({ poly, y0: 0, y1: sill })
      if (top < height - 0.01) out.push({ poly, y0: top, y1: height })
    }
    u = Math.max(u, c.u1)
  }
  if (u < L - 1e-4) out.push({ poly: span(u, L), y0: 0, y1: height })
  return out
}

export const WALL = { ext: new THREE.Color(0xf3f0ec), int: new THREE.Color(0xf8f6f3), cap: new THREE.Color(0x4a433f), slab: new THREE.Color(0xf3f0ec) }

const near = (p: Pt, q: Pt) => Math.hypot(p.x - q.x, p.y - q.y) < 0.01
/** Whether the walls that meet this one at its end hide the face there. One that runs on in a line but is thinner leaves a step in sight. */
function isCovered(w: Wall, end: 'a' | 'b', walls: Wall[]): boolean {
  const at = w[end], d = wallDir(w), out = end === 'b' ? 1 : -1
  const others = walls.filter((o) => o !== w && (near(o.a, at) || near(o.b, at)))
  return others.length > 0 && others.every((o) => {
    const v = wallDir(o), k = near(o.a, at) ? out : -out
    return Math.abs(v.x * d.y - v.y * d.x) > 0.4 || ((v.x * d.x + v.y * d.y) * k > 0 && o.thickness > w.thickness - 0.001)
  })
}

/** One geometry for the level's walls; faces looking outdoors get the facade colour, tops the section colour. `bare` walls have the sky above, see roof.ts. */
export function wallsGeometry(level: Pick<Level, 'walls' | 'openings' | 'height'>, inside: (p: Pt) => boolean, m = new Mesher(), bare: Id[] = []): THREE.BufferGeometry {
  for (const w of level.walls) {
    const d = wallDir(w), n = wallNormal(w), half = w.thickness / 2, L = wallLength(w)
    const outline = wallOutline(w, level.walls), middle = (i: number): Pt => ({ x: (outline[i]!.x + outline[i + 1]!.x) / 2, y: (outline[i]!.y + outline[i + 1]!.y) / 2 })
    const unseen = [...(isCovered(w, 'a', level.walls) ? [middle(0), middle(1)] : []), ...(isCovered(w, 'b', level.walls) ? [middle(3), middle(4)] : [])]
    for (const piece of wallPieces(w, level.walls, level.openings, level.height)) {
      m.sides(piece.poly, piece.y0, piece.y1, (mid, out) => {
        // Where two pieces meet there is nothing to see, and a face there would show as a hairline on the facade.
        const u = (mid.x - w.a.x) * d.x + (mid.y - w.a.y) * d.y
        if (Math.abs(out.x * d.x + out.y * d.y) > 0.99 && u > 0.01 && u < L - 0.01) return null
        if (unseen.some((e) => near(e, mid))) return null
        return inside({ x: mid.x + out.x * 0.06, y: mid.y + out.y * 0.06 }) ? WALL.int : WALL.ext
      }, piece.y0)
      // The top is drawn a hair smaller, and marked: under a closed roof it is left out, or its rim shines through the facade.
      const top = piece.y1 >= level.height - 0.01
      m.cap(top ? offsetPolygon(piece.poly, -0.004) : piece.poly, piece.y1, true, top ? WALL.cap : WALL.int, top && !bare.includes(w.id) ? lid(piece.y0) : piece.y0)
      if (piece.y0 > 0) m.cap(piece.poly, piece.y0, false, WALL.int, piece.y0)
    }
    // The sides of each opening, between its sill and its lintel.
    for (const o of level.openings) {
      if (o.wallId !== w.id) continue
      const y0 = Math.min(o.sill, level.height), y1 = Math.min(o.sill + o.height, level.height)
      for (const end of [-1, 1]) {
        const u = o.offset + (end * o.width) / 2
        const p = (side: number, y: number): [number, number, number] => [w.a.x + d.x * u + n.x * half * side, y, w.a.y + d.y * u + n.y * half * side]
        const facing: [number, number, number] = [-end * d.x, 0, -end * d.y]
        m.tri(p(-1, y0), p(1, y0), p(1, y1), facing, WALL.int, y0)
        m.tri(p(-1, y0), p(1, y1), p(-1, y1), facing, WALL.int, y0)
      }
    }
  }
  return m.build()
}

/** The door or window each contact sensor, lock or gate drive belongs to: the nearest one within reach on its level. */
export function watchedOpenings(level: Level): Map<Id, Id[]> {
  const out = new Map<Id, Id[]>()
  for (const p of level.placements) {
    if (!['contact', 'lock', 'cover', 'gate'].includes(p.kind)) continue
    const pose = placementPose(level, p)
    if (!pose) continue
    const { kind, anchor } = p, best = kind === 'cover' ? coveredOpening(level, p)?.opening
      // The motor of a gate may stand a step aside.
      : kind === 'gate' ? nearestOpening(level, pose, 1.5, (o) => o.kind !== 'window' && (anchor.type !== 'wall' || o.wallId === anchor.wallId))?.opening
      // And nobody locks a window.
      : openingOf(level, p, pose, 0.65, (o) => kind !== 'lock' || o.kind !== 'window')?.opening
    // Blinds hang in front of their window; only the cover of a gate moves the gate itself.
    if (best && (kind !== 'cover' || best.kind === 'garage')) out.set(best.id, [...(out.get(best.id) ?? []), p.id])
  }
  return out
}

/** Which opening each device on a wall belongs to. */
const belongings = (level: Level) => {
  const watched = [...watchedOpenings(level)]
  return new Map(level.placements.flatMap((p) => { const id = watched.find(([, by]) => by.includes(p.id))?.[0] ?? coveredOpening(level, p)?.opening.id; return id ? [[p.id, id] as const] : [] }))
}

/** On another wall it looks into the room it was in before, or else in or out as before: which side that is depends on how the wall was drawn. */
function facing(level: Level, was: Placement, next: Placement): Placement {
  if (next.anchor.type !== 'wall') return next
  const list = contoursOf(level), room = (p: Placement) => roomOf(level, list, { ...p, roomId: undefined }), old = room(was)
  const both = ([next.anchor.side, -next.anchor.side] as (1 | -1)[]).map((side) => ({ ...next, anchor: { ...next.anchor, side } }) as Placement)
  return both.find((p) => room(p) === old) ?? both.find((p) => !room(p) === !old) ?? next
}

/** How far along the line of another wall something hangs; null if they are not in one line. */
function onLine(walls: Wall[], a: { wallId: Id; offset: number }, id: Id): number | null {
  const own = walls.find((w) => w.id === a.wallId), other = walls.find((w) => w.id === id)
  if (!own || !other) return null
  const d = wallDir(other), n = wallNormal(other), along = (p: Pt) => (p.x - other.a.x) * d.x + (p.y - other.a.y) * d.y
  if ([own.a, own.b].some((p) => Math.abs((p.x - other.a.x) * n.x + (p.y - other.a.y) * n.y) > 0.05)) return null
  return along(own.a) + (along(own.b) - along(own.a)) * (a.offset / wallLength(own))
}

/** The devices of `level` when its openings have made way like this. What hangs beside one goes along with it: a contact left behind would watch the window next to it.
 *  `before`: where they hung before the walls were changed. */
export function along(level: Level, openings: Opening[], before = level): Placement[] {
  if (openings.every((o) => level.openings.includes(o))) return level.placements
  const owner = belongings(before), by = new Map(openings.map((o) => [o.id, o]))
  const move = (p: Placement, near: boolean): Placement => {
    const a = p.anchor, o = a.type === 'wall' && level.openings.find((o) => o.id === owner.get(p.id)), to = o && by.get(o.id)
    if (!to || (to === o && !near)) return p
    // It may hang on the next piece of a wall that goes straight on.
    const at = o.wallId === a.wallId ? a.offset : onLine(level.walls, a, o.wallId)
    if (at === null || (o.wallId !== a.wallId && !near && to.wallId === o.wallId && Math.abs(to.offset - o.offset) < 0.01)) return p
    const w = level.walls.find((w) => w.id === to.wallId), aside = at - o.offset, most = near ? to.width / 2 - 0.05 : Infinity
    if (!w) return p
    const next = { ...p, anchor: { ...a, wallId: w.id, height: reachOf(w, a.height), offset: Math.max(0, Math.min(wallLength(w), to.offset + Math.max(-most, Math.min(most, aside)))) } }
    return w.id === a.wallId ? next : facing(level, p, next)
  }
  const placements = level.placements.map((p) => move(p, false)), now = belongings({ ...level, openings, placements })
  // Where the next window is closer now, it goes onto its own.
  return placements.map((p, i) => (now.get(p.id) === owner.get(p.id) ? p : move(level.placements[i]!, true)))
}

/** The gate that is drawn for a gate drive where it is; null where there is no room for one. */
export function gateFor(level: Level, p: Placement, id: Id): Opening | null {
  const a = p.anchor, w = p.kind === 'gate' && a.type === 'wall' ? level.walls.find((w) => w.id === a.wallId) : undefined
  return w && a.type === 'wall' ? fitOpening(level, { id, wallId: w.id, kind: 'garage', offset: a.offset, sill: 0, ...(w.fence ? { width: 3, height: Math.max(1, w.fence - 0.15) } : { width: 2.5, height: 2.1 }) }) : null
}

/** The gate that was drawn for a gate drive, but not one that somebody has changed or that another device is on. */
export function drawnGate(level: Level, p: Placement): Opening | undefined {
  if (p.kind !== 'gate') return
  const taken = watchedOpenings({ ...level, placements: level.placements.filter((x) => x !== p) })
  return level.openings.find((o) => {
    const g = o.id.replace(/\.+$/, '') === 'o' + p.id && !taken.has(o.id) && gateFor(level, p, o.id)
    return g && Math.abs(g.offset - o.offset) < 0.01 && same({ ...g, offset: 0 }, { ...o, offset: 0 })
  })
}

/** The level when a device has been taken to another place, and with it the gate that was drawn for it. */
export function withoutDevice(level: Level, id: Id): Level {
  const p = level.placements.find((p) => p.id === id)
  if (!p) return level
  const gate = drawnGate(level, p)
  return { ...level, placements: level.placements.filter((x) => x !== p), openings: level.openings.filter((o) => o !== gate) }
}

/** The level with a device where it is put, be it new there or moved. A gate drive brings the gate that it opens, unless there is one. */
export function withDevice(level: Level, p: Placement): Level {
  const { openings } = withoutDevice(level, p.id), known = level.placements.some((x) => x.id === p.id)
  const next = { ...level, openings, placements: known ? level.placements.map((x) => (x.id === p.id ? p : x)) : [...level.placements, p] }
  let id = 'o' + p.id
  while (openings.some((o) => o.id === id)) id += '.'
  const gate = watchedOpenings({ ...next, placements: [p] }).size ? null : gateFor(next, p, id)
  if (!gate) return next
  const all = [...openings, gate]
  return { ...next, openings: all, placements: along(next, all) }
}

const FRAME = 0x4a4440, DOOR = 0xd2bb9f, FRONT_DOOR = 0xd9703f, LINING = 0xebe7e2
const AJAR = 0.24

/** A moving part, built around its hinge: the mesh sits at (x, 0, z) and turns by ry + angle. A gate goes up instead. */
export interface Leaf {
  openingId: Id
  x: number
  z: number
  ry: number
  /** Angle when closed or untouched, and when a contact sensor reports it open. */
  rest: number
  open: number
  /** The whole way a sliding gate goes. */
  slide?: Pt
  /** Height of a gate; `rest` and `open` then say how far up it is, 0…1. */
  lift?: number
  solid: THREE.BufferGeometry
  glass?: THREE.BufferGeometry
}
/** The leaf that takes a lock along when its door opens. On the frame beside it a lock stays. */
export function leafUnder<L extends Leaf>(level: Level, leaves: L[], p: Placement): L | undefined {
  const pose = placementPose(level, p), id = [...watchedOpenings({ ...level, placements: [p] }).keys()][0], o = level.openings.find((o) => o.id === id), w = level.walls.find((w) => w.id === o?.wallId)
  if (!pose || !o || !w || Math.abs(projectOnWall(w, pose).offset - o.offset) > o.width / 2 - 0.03) return
  const far = (l: Leaf) => Math.hypot(l.x - pose.x, l.z - pose.y)
  return leaves.filter((l) => l.openingId === o.id && !l.lift && !l.slide).sort((a, b) => far(a) - far(b))[0]
}
/** Where a point of a leaf is once that has turned by `angle` about its hinge, as three.js turns. */
export const swung = (leaf: Leaf, p: Pt, angle: number): Pt => {
  const x = p.x - leaf.x, z = p.y - leaf.z, c = Math.cos(angle), s = Math.sin(angle)
  return { x: leaf.x + x * c + z * s, y: leaf.z + z * c - x * s }
}
const LEAF = 0.04
/** The same spot on the leaf itself, which is thinner than its wall and stands in the middle of it. */
export const ontoLeaf = (leaf: Leaf, p: Pt): Pt => {
  const flat = swung(leaf, p, -leaf.ry), off = flat.y - leaf.z
  return swung(leaf, { x: flat.x, y: leaf.z + Math.sign(off) * Math.min(Math.abs(off), LEAF / 2) }, leaf.ry)
}
/** A sheet in the window plane that glows when the room behind it is lit. */
export interface Pane { geometry: THREE.BufferGeometry; a: Pt; b: Pt }

function doorLeaf(b: Builder, width: number, height: number, dir: 1 | -1, color: number) {
  b.box(width, height - 0.04, LEAF, (dir * width) / 2, 0.01, 0, color)
  // The gate of a low fence ends below the usual height.
  for (const z of [-0.035, 0.035]) b.box(0.12, 0.025, 0.03, dir * (width - 0.1), Math.min(1, height - 0.2), z, PAL.metal)
}

function windowSash(b: Builder, g: Builder, width: number, height: number, sill: number) {
  const bar = 0.045, depth = 0.05
  b.box(width, bar, depth, width / 2, sill, 0, FRAME).box(width, bar, depth, width / 2, sill + height - bar, 0, FRAME)
  for (const x of [bar / 2, width - bar / 2]) b.box(bar, height, depth, x, sill, 0, FRAME)
  const panes = width > 2.2 ? 3 : width > 1.2 ? 2 : 1
  for (let i = 1; i < panes; i++) b.box(0.035, height, depth, (width * i) / panes, sill, 0, FRAME)
  g.box(width - bar, height - bar, 0.012, width / 2, sill + bar / 2, 0, PAL.water)
}

/** Boards from `a` to `b` along local x, up to `height`. */
function slats(b: Builder, a: number, to: number, height: number, z: number) {
  const n = Math.max(2, Math.round((height - 0.08) / 0.2)), step = (height - 0.08) / n
  for (let i = 0; i < n; i++) b.box(to - a, step - 0.025, 0.03, (a + to) / 2, 0.08 + i * step, z, PAL.wood)
}

/** Posts and boards of the level's fences; null when it has none. */
export function fenceGeometry(level: Pick<Level, 'walls' | 'openings'>): THREE.BufferGeometry | null {
  const b = new Builder(true)
  for (const w of level.walls) {
    if (!w.fence) continue
    const d = wallDir(w)
    b.at(w.a.x, 0, w.a.y, Math.atan2(-d.y, d.x))
    for (const [from, to] of runsOf(w, level.openings)) slats(b, from, to, w.fence, 0)
    for (const u of postsOf(w, level.openings)) b.box(0.1, w.fence + 0.05, 0.1, u, 0, 0, PAL.dark)
  }
  return b.empty ? null : b.build()
}

/** Everything in the level's openings. Leaves watched by a contact sensor come back separately so they can swing. */
export function openingParts(level: Pick<Level, 'walls' | 'openings' | 'height'>, inside: (p: Pt) => boolean, watched: Set<Id>) {
  const fixed = new Builder(true), fixedGlass = new Builder(true)
  const leaves: Leaf[] = [], panes: Pane[] = []
  for (const o of level.openings) {
    const w = level.walls.find((w) => w.id === o.wallId)
    if (!w) continue
    const c = pointOnWall(w, o.offset), d = wallDir(w), n = wallNormal(w)
    const ry = Math.atan2(-d.y, d.x), t = w.thickness, height = Math.min(o.height, (w.fence ?? level.height) - o.sill)
    // Its sill lies above the ceiling: nothing of it is left.
    if (height < 0.1) continue
    const probe = (side: 1 | -1) => inside({ x: c.x + n.x * (t / 2 + 0.1) * side, y: c.y + n.y * (t / 2 + 0.1) * side })
    const exterior = !probe(1) || !probe(-1)
    // Local z runs against the wall normal, so a positive turn swings towards the normal's side.
    const inwards = probe(1) ? 1 : -1
    const leaf = (hinge: number, rest: number, open: number, build: (b: Builder, g: Builder) => void) => {
      const x = c.x + d.x * hinge, z = c.y + d.y * hinge
      if (watched.has(o.id)) {
        const b = new Builder(true), g = new Builder(true)
        build(b, g)
        leaves.push({ openingId: o.id, x, z, ry, rest, open, solid: b.build(), ...(!g.empty && { glass: g.build() }) })
      } else build(fixed.at(x, 0, z, ry + rest), fixedGlass.at(x, 0, z, ry + rest))
    }
    fixed.at(c.x, 0, c.y, ry)
    if (o.kind === 'window') {
      const bar = 0.05, depth = Math.min(t, 0.1)
      fixed.box(o.width, bar, depth, 0, o.sill, 0, FRAME).box(o.width, bar, depth, 0, o.sill + height - bar, 0, FRAME)
      for (const s of [-1, 1]) fixed.box(bar, height, depth, (s * (o.width - bar)) / 2, o.sill, 0, FRAME)
      leaf(-o.width / 2 + bar, 0, 0.6 * inwards, (b, g) => windowSash(b, g, o.width - 2 * bar, height - 2 * bar, o.sill + bar))
      const m = new Mesher()
      const p = (s: number, y: number): [number, number, number] => [c.x + (d.x * s * o.width) / 2, y, c.y + (d.y * s * o.width) / 2]
      m.tri(p(-1, o.sill), p(1, o.sill), p(1, o.sill + height), [n.x, 0, n.y], WALL.int)
      m.tri(p(-1, o.sill), p(1, o.sill + height), p(-1, o.sill + height), [n.x, 0, n.y], WALL.int)
      const off = t / 2 + 0.15
      panes.push({ geometry: m.build(), a: { x: c.x + n.x * off, y: c.y + n.y * off }, b: { x: c.x - n.x * off, y: c.y - n.y * off } })
    } else if (o.kind === 'door') {
      if (!w.fence) {
        for (const s of [-1, 1]) fixed.box(0.03, height, t + 0.02, s * (o.width / 2 - 0.015), 0, 0, LINING)
        fixed.box(o.width, 0.03, t + 0.02, 0, height - 0.03, 0, LINING)
      }
      const swing = o.side ?? 1, color = exterior ? FRONT_DOOR : DOOR, rest = exterior || watched.has(o.id) ? 0 : AJAR * swing
      const hang = (end: 1 | -1, width: number) => leaf(-end * (o.width / 2 - 0.03), rest * end, 1.3 * swing * end, (b) => doorLeaf(b, width, height - 0.03, end, color))
      if (o.width >= 1.4) for (const end of [1, -1] as const) hang(end, o.width / 2 - 0.035)
      else hang(o.hinge ?? 1, o.width - 0.06)
    } else if (w.fence) {
      // It runs along the inside of the fence: there is nothing over it to roll up under.
      const b = new Builder(true)
      slats(b, -o.width / 2, o.width / 2, height, 0)
      for (const s of [-1, 0, 1]) b.box(0.07, height - 0.06, 0.06, s * (o.width / 2 - 0.035), 0.05, 0, PAL.dark)
      const k = o.offset > wallLength(w) / 2 ? -1 : 1
      leaves.push({ openingId: o.id, x: c.x - n.x * 0.12, z: c.y - n.y * 0.12, ry, rest: 0, open: 1, slide: { x: d.x * k * o.width * 0.92, y: d.y * k * o.width * 0.92 }, solid: b.build() })
    } else {
      const rows = Math.max(3, Math.round(height / 0.5)), b = new Builder(true)
      for (let i = 0; i < rows; i++) b.box(o.width - 0.02, height / rows - 0.02, 0.05, 0, (i * height) / rows, 0, PAL.steel)
      leaves.push({ openingId: o.id, x: c.x, z: c.y, ry, rest: 0, open: 1, lift: height, solid: b.build() })
      for (const s of [-1, 1]) fixed.box(0.05, height, 0.09, s * (o.width / 2 - 0.025), 0, 0, FRAME)
    }
  }
  return { fixed: fixed.empty ? null : fixed.build(), glass: fixedGlass.empty ? null : fixedGlass.build(), leaves, panes }
}
