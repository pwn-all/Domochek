// Devices with a body of their own size: what they look like, where they stand, and which furniture is the same thing.
import * as THREE from 'three'
import { canTurn, type ItemKind } from '../lib/catalog'
import { ahead, faceOut, hasFace, quarters } from '../lib/face'
import { deg, distToSegment, heading, placementPose, pointInPolygon, pointOnWall, projectOnWall, rad, wallLength, wallNormal } from '../lib/geometry'
import type { DeviceKind, Id, Item, Level, Opening, Placement, Pt } from '../lib/types'
import { mergeGeometries } from 'three/examples/jsm/utils/BufferGeometryUtils.js'
import { Builder, PAL } from './build'
import { itemModel } from './furniture'
import { table } from '../lib/table'

export interface Size { w: number; d: number; h: number }
interface Body extends Size { /** Drawn as this piece of furniture. */ like?: ItemKind; make?: (b: Builder) => void }
const FRONT = Math.PI / 2

/** Standing on the floor or on furniture: origin under the centre, front at +z. */
const STANDING: Partial<Record<DeviceKind, Body>> = table({
  washer: { w: 0.6, d: 0.58, h: 0.85, like: 'washing_machine' }, dryer: { w: 0.6, d: 0.6, h: 0.85, like: 'dryer' }, dishwasher: { w: 0.6, d: 0.62, h: 0.9, like: 'dishwasher' }, stove: { w: 0.6, d: 0.62, h: 0.9, like: 'stove' },
  appliance: { w: 0.55, d: 0.58, h: 0.85, like: 'fridge' }, heater: { w: 1, d: 0.1, h: 0.55, like: 'radiator' }, planter: { w: 0.42, d: 0.42, h: 0.9, like: 'plant' }, tv: { w: 1.6, d: 0.4, h: 1.3, like: 'tv' }, boiler: { w: 0.5, d: 0.45, h: 1.1, like: 'boiler' }, ac: { w: 0.8, d: 0.35, h: 0.6, like: 'heat_pump' }, heat_pump: { w: 1.1, d: 0.45, h: 1, like: 'heat_pump' },
  vacuum: { w: 0.36, d: 0.44, h: 0.12, make: (b) => b.box(0.3, 0.11, 0.07, 0, 0, -0.18, PAL.white).box(0.2, 0.035, 0.012, 0, 0.055, -0.143, PAL.dark).box(0.3, 0.008, 0.36, 0, 0, 0.03, PAL.steel) },
  dehumidifier: { w: 0.36, d: 0.24, h: 0.56, make: (b) => {
    b.box(0.36, 0.52, 0.24, 0, 0.04, 0, PAL.white).box(0.3, 0.012, 0.16, 0, 0.555, 0, PAL.dark).box(0.32, 0.05, 0.2, 0, 0, 0, PAL.dark).box(0.24, 0.15, 0.01, 0, 0.08, 0.116, PAL.glassDark)
    for (let i = 0; i < 6; i++) b.box(0.26, 0.012, 0.012, 0, 0.28 + i * 0.035, 0.118, PAL.metal)
  } },
  freshener: { w: 0.2, d: 0.2, h: 0.5, make: (b) => b.cyl(0.085, 0.1, 0.44, 0, 0, 0, PAL.linen, 24).cyl(0.06, 0.085, 0.05, 0, 0.44, 0, PAL.wood, 24).cyl(0.03, 0.03, 0.012, 0, 0.485, 0, PAL.dark, 16).cyl(0.101, 0.102, 0.02, 0, 0.08, 0, PAL.terracotta, 24) },
  feeder: { w: 0.24, d: 0.4, h: 0.4, make: (b) => {
    b.box(0.22, 0.17, 0.22, 0, 0, -0.08, PAL.white).cyl(0.1, 0.09, 0.19, 0, 0.17, -0.08, PAL.fabricWarm, 20).cyl(0.112, 0.112, 0.035, 0, 0.36, -0.08, PAL.dark, 20)
    b.box(0.09, 0.06, 0.05, 0, 0.1, 0.045, PAL.dark).cyl(0.105, 0.08, 0.05, 0, 0, 0.14, PAL.terracotta, 20).cyl(0.088, 0.088, 0.006, 0, 0.046, 0.14, 0x9a6a43, 20)
  } },
  litter_box: { w: 0.55, d: 0.58, h: 0.6, make: (b) => b.box(0.5, 0.16, 0.46, 0, 0, -0.04, PAL.linen).box(0.36, 0.05, 0.12, 0, 0, 0.24, PAL.steel).box(0.4, 0.01, 0.01, 0, 0.1, 0.195, PAL.dark) },
  mower: { w: 0.52, d: 0.86, h: 0.34, make: (b) => b.box(0.5, 0.02, 0.8, 0, 0, 0.02, PAL.dark).box(0.5, 0.3, 0.07, 0, 0, -0.385, PAL.dark).box(0.3, 0.035, 0.02, 0, 0.2, -0.345, PAL.terracotta) },
  sprinkler: { w: 0.3, d: 0.3, h: 0.34, make: (b) => b.cyl(0.07, 0.11, 0.03, 0, 0, 0, PAL.dark, 20).cyl(0.018, 0.018, 0.22, 0, 0.03, 0, PAL.metal, 12).cyl(0.045, 0.035, 0.05, 0, 0.25, 0, PAL.dark, 20).cyl(0.05, 0.05, 0.012, 0, 0.3, 0, PAL.terracotta, 20) },
  microwave: { w: 0.5, d: 0.36, h: 0.28, make: (b) => b.box(0.5, 0.27, 0.34, 0, 0.01, -0.01, PAL.steel).box(0.36, 0.21, 0.012, -0.055, 0.04, 0.165, PAL.black).box(0.09, 0.21, 0.012, 0.185, 0.04, 0.165, PAL.dark).box(0.055, 0.03, 0.006, 0.185, 0.2, 0.172, PAL.water).box(0.015, 0.17, 0.025, 0.118, 0.06, 0.18, PAL.metal) },
  coffee_machine: { w: 0.26, d: 0.36, h: 0.34, make: (b) => {
    b.box(0.26, 0.34, 0.16, 0, 0, -0.1, PAL.dark).box(0.26, 0.11, 0.2, 0, 0.23, 0.08, PAL.dark).box(0.26, 0.035, 0.2, 0, 0, 0.08, PAL.metal).box(0.16, 0.05, 0.006, 0, 0.265, 0.182, PAL.glassDark)
    b.cyl(0.02, 0.015, 0.03, 0, 0.2, 0.08, PAL.metal, 10).cyl(0.036, 0.027, 0.065, 0, 0.035, 0.08, PAL.ceramic, 16).cyl(0.031, 0.031, 0.004, 0, 0.096, 0.08, 0x5a3a22, 16).cyl(0.07, 0.06, 0.05, 0, 0.34, -0.09, PAL.glassDark, 16)
  } },
  media: { w: 0.2, d: 0.24, h: 0.75, make: (b) => b.box(0.2, 0.75, 0.24, 0, 0, 0, PAL.woodDark).box(0.18, 0.72, 0.01, 0, 0.015, 0.12, PAL.black).cyl(0.06, 0.06, 0.012, 0, 0.42, 0.122, PAL.dark, 24, [FRONT, 0, 0]).cyl(0.06, 0.06, 0.012, 0, 0.24, 0.122, PAL.dark, 24, [FRONT, 0, 0]).cyl(0.025, 0.025, 0.012, 0, 0.58, 0.122, PAL.metal, 16, [FRONT, 0, 0]) },
})
/** Hanging on a wall: origin at the anchor in the middle, back at z = 0. */
const HANGING: Partial<Record<DeviceKind, Body>> = table({
  ac: { w: 0.86, d: 0.21, h: 0.28, make: (b) => b.box(0.86, 0.26, 0.19, 0, -0.12, 0.095, PAL.white).box(0.86, 0.03, 0.15, 0, -0.145, 0.075, PAL.white).box(0.74, 0.02, 0.1, 0, -0.149, 0.115, PAL.dark).box(0.78, 0.014, 0.055, 0, -0.135, 0.19, PAL.linen, [0.7, 0, 0]).box(0.05, 0.02, 0.004, 0.34, 0.02, 0.191, PAL.terracotta) },
  tv: { w: 1.12, d: 0.06, h: 0.65, make: (b) => b.box(0.4, 0.3, 0.03, 0, -0.15, 0.015, PAL.dark).box(1.12, 0.65, 0.03, 0, -0.325, 0.045, PAL.black).box(1.09, 0.61, 0.004, 0, -0.3, 0.061, PAL.glassDark) },
  boiler: { w: 0.44, d: 0.46, h: 0.86, make: (b) => b.cyl(0.21, 0.21, 0.74, 0, -0.37, 0.24, PAL.white, 32).cyl(0.14, 0.21, 0.06, 0, 0.37, 0.24, PAL.white, 32).cyl(0.21, 0.14, 0.06, 0, -0.43, 0.24, PAL.white, 32).cyl(0.012, 0.012, 0.3, -0.07, -0.72, 0.24, PAL.metal, 8).cyl(0.012, 0.012, 0.3, 0.07, -0.72, 0.24, PAL.terracotta, 8).box(0.3, 0.05, 0.05, 0, 0.2, 0.015, PAL.metal).box(0.12, 0.34, 0.02, 0, -0.2, 0.44, PAL.glassDark) },
})
/** The same thing drawn as furniture: a device next to it moves in instead of standing beside its twin. */
const TWIN: Partial<Record<DeviceKind, ItemKind>> = table({ washer: 'washing_machine', dryer: 'dryer', dishwasher: 'dishwasher', stove: 'stove', tv: 'tv', boiler: 'boiler', heat_pump: 'heat_pump', heater: 'radiator', planter: 'plant', appliance: 'fridge' })
const SMALL: DeviceKind[] = ['microwave', 'coffee_machine', 'freshener', 'planter', 'media']
const TOPS: string[] = ['counter', 'island', 'dining_table', 'round_table', 'desk', 'coffee_table', 'nightstand', 'garden_table', 'dishwasher', 'washing_machine', 'dryer'] satisfies ItemKind[]
/** What a microwave gets to stand on when there is nothing under it. */
const CABINET = 0.9
const NEAR = 0.6
/** Where the robot rests in front of its dock, and where the globe of a cat's toilet turns. */
export const DOCKED = 0.03, GLOBE: [number, number, number] = [0, 0.36, -0.02]

export interface Stand {
  x: number; z: number; rot: number
  /** Height of its own origin above the floor. */
  y: number
  size: Size
  wall: boolean
  cabinet: boolean
  /** The furniture that is this device: nothing more is drawn. */
  item?: Item
}

const geometries = new Map<string, THREE.BufferGeometry>()
/** The still part of a body in its own frame, shared and never disposed. */
export function bodyOf(kind: DeviceKind, wall: boolean, cabinet = false): THREE.BufferGeometry | null {
  const body = (wall && HANGING[kind]) || STANDING[kind], key = `${kind}:${body === HANGING[kind]}:${cabinet}`
  if (!body) return null
  let g = geometries.get(key)
  if (!g) {
    if (body.like) g = itemModel(body.like, body.w, body.d, body.h).solid
    else {
      const b = new Builder()
      if (cabinet) b.box(0.6, CABINET - 0.04, 0.48, 0, -CABINET, 0, PAL.woodPale).box(0.62, 0.04, 0.5, 0, -0.04, 0, PAL.stone).box(0.28, 0.7, 0.01, -0.145, -CABINET + 0.08, 0.24, PAL.white).box(0.28, 0.7, 0.01, 0.145, -CABINET + 0.08, 0.24, PAL.white)
      body.make!(b)
      g = b.build()
    }
    geometries.set(key, g)
  }
  return g
}
const needsCabinet = (kind: DeviceKind) => kind === 'microwave' || kind === 'coffee_machine'
/** For the ghost while placing, pictures and roofs: the body as seen from an anchor `h` above the floor. */
export function bodyAt(kind: DeviceKind, h: number): THREE.BufferGeometry | null {
  if (HANGING[kind]) return bodyOf(kind, true)
  const cabinet = needsCabinet(kind) && h >= CABINET, body = bodyOf(kind, false, cabinet)
  // Here nothing moves, so the robot is at its dock and the globe on its base.
  const whole = kind === 'vacuum' || kind === 'mower' ? [body!, robotBody(kind).clone().translate(0, 0, DOCKED)] : kind === 'litter_box' ? [body!, litterGlobe().clone().translate(...GLOBE)] : body ? [body] : []
  return whole.length ? mergeGeometries(whole).translate(0, (cabinet ? CABINET : 0) - h, 0) : null
}

/** A point seen from a thing: x to its left-right, y towards its front. */
const within = (i: { x: number; y: number; rot: number }, p: Pt): Pt => {
  const f = heading(i.rot), v = { x: p.x - i.x, y: p.y - i.y }
  return { x: v.x * f.y - v.y * f.x, y: v.x * f.x + v.y * f.y }
}
const outsideOf = (i: Item, p: Pt) => {
  const v = within(i, p)
  return Math.hypot(Math.max(0, Math.abs(v.x) - i.w / 2), Math.max(0, Math.abs(v.y) - i.d / 2))
}

/** Where every device with a body stands on this level: in the furniture it is, on the furniture under it, or on the floor with its back to the wall. */
export function standsOf(level: Level): Map<Id, Stand> {
  const out = new Map<Id, Stand>(), taken = new Set<Id>()
  for (const p of level.placements) {
    const pose = placementPose(level, p), size = STANDING[p.kind]
    if (!pose || !size || (p.anchor.type === 'point' && p.anchor.on)) continue
    const at = { x: pose.x, y: pose.y }
    const twin = level.items.filter((i) => i.kind === TWIN[p.kind] && !taken.has(i.id) && outsideOf(i, at) < NEAR).sort((a, b) => outsideOf(a, at) - outsideOf(b, at))[0]
    if (twin) {
      taken.add(twin.id)
      out.set(p.id, { x: twin.x, z: twin.y, rot: twin.rot, y: 0, size: twin, wall: false, cabinet: false, item: twin })
      continue
    }
    const onWall = p.anchor.type === 'wall', hanging = onWall && HANGING[p.kind]
    if (hanging) { out.set(p.id, { x: at.x, z: at.y, rot: pose.rot, y: pose.height, size: hanging, wall: true, cabinet: false }); continue }
    const under = SMALL.includes(p.kind) ? level.items.find((i) => TOPS.includes(i.kind) && outsideOf(i, at) === 0) : undefined
    if (under) {
      const ways = quarters({ ...at, rot: p.rot || under.rot })
      // A table has no front: there it has its back to the nearest wall.
      if (!p.rot && !hasFace(under.kind)) ways.sort((a, b) => ahead(level, at, a.rot + 180) - ahead(level, at, b.rot + 180))
      out.set(p.id, { x: at.x, z: at.y, rot: faceOut(level, size.d, ways).rot, y: under.h, size, wall: false, cabinet: false })
      continue
    }
    const cabinet = needsCabinet(p.kind), deep = cabinet ? 0.5 : size.d, broad = cabinet ? 0.6 : size.w
    let { x, y } = at, rot = pose.rot
    if (onWall) {
      const f = heading(pose.rot)
      ;(x += f.x * (deep / 2 + 0.01)), (y += f.y * (deep / 2 + 0.01))
    } else {
      // Nobody turned it: it backs against the wall it was put next to, in a corner against the one that leaves room before it.
      const near = level.walls.map((w) => ({ w, ...projectOnWall(w, at) })).map((n) => ({ ...n, gap: n.distance - n.w.thickness / 2 })).filter((n) => n.gap < deep / 2 + 0.45 && n.offset > 0 && n.offset < wallLength(n.w)).sort((a, b) => a.gap - b.gap)
      // Nobody puts a thing in front of a door.
      const free = near.filter((o) => !level.openings.some((x) => x.wallId === o.w.id && x.kind !== 'window' && Math.abs(x.offset - o.offset) < (x.width + broad) / 2))
      const backs = free.map((o) => {
        const n = wallNormal(o.w), c = pointOnWall(o.w, o.offset), k = o.side * (o.w.thickness / 2 + deep / 2 + 0.01)
        return { x: c.x + n.x * k, y: c.y + n.y * k, rot: deg(Math.atan2(-n.x * o.side, n.y * o.side)) }
      })
      ;({ x, y, rot } = faceOut(level, deep, p.rot ? quarters(pose) : [...backs, ...quarters(backs[0] ?? { ...at, rot: 0 })]))
      if (!p.rot) {
        // Its side stays off the other wall of the corner.
        for (const o of near) {
          const n = wallNormal(o.w), f = heading(rot), off = o.w.thickness / 2 + broad / 2 + 0.01, d = projectOnWall(o.w, { x, y })
          if (Math.abs(n.x * f.x + n.y * f.y) < 0.1 && d.distance < off) (x += n.x * d.side * (off - d.distance)), (y += n.y * d.side * (off - d.distance))
        }
      }
    }
    out.set(p.id, { x, z: y, rot, y: cabinet ? CABINET : 0, size, wall: false, cabinet })
  }
  return out
}

/** Where a device looks that stands or lies somewhere: cameras and panels where they were turned, everything else away from the wall. */
export function looksTo(level: Level, p: Placement, pose: Pt & { rot: number }): number {
  if (p.anchor.type === 'wall' || p.anchor.on || canTurn(p)) return pose.rot
  return standsOf({ ...level, placements: [p] }).get(p.id)?.rot ?? faceOut(level, 0.1, quarters(pose)).rot
}

/** The window, door or gate that blinds and shutters belong to, and the side of the wall they are on. */
export function coveredOpening(level: Level, p: Placement): { opening: Opening; x: number; z: number; rot: number } | null {
  const pose = p.kind === 'cover' ? placementPose(level, p) : null
  if (!pose) return null
  let best: ReturnType<typeof coveredOpening> = null, bestD = 0.8
  for (const o of level.openings) {
    const w = level.walls.find((w) => w.id === o.wallId)
    if (!w) continue
    const c = pointOnWall(w, o.offset), gap = Math.hypot(c.x - pose.x, c.y - pose.y) - o.width / 2
    if (gap >= bestD) continue
    const side = p.anchor.type === 'wall' ? p.anchor.side : projectOnWall(w, pose).side, n = wallNormal(w), k = side * (w.thickness / 2 + 0.04)
    ;(bestD = gap), (best = { opening: o, x: c.x + n.x * k, z: c.y + n.y * k, rot: deg(Math.atan2(-n.x * side, n.y * side)) })
  }
  return best
}

// ── The robot vacuum's way ──────────────────────────────────────────────────

const CELL = 0.34, RADIUS = 0.17
/** Robots drive over these. */
const FLAT: string[] = ['rug', 'terrace'] satisfies ItemKind[]
type Cell = [i: number, j: number]
const keyOf = (c: Cell) => c.join()

export interface Track { /** From the dock over the whole floor and back. */ loop: Pt[]; /** The shortest way to the dock. */ home: (from: Pt) => Pt[] }
/** Row by row over everything the robot can reach; null where it cannot leave its dock. `closed` keeps a mower out of the house and off the fences. */
export function trackOf(room: Pt[], level: Pick<Level, 'items'>, others: Stand[], dock: Pt, closed: Pt[][] = [], radius = RADIUS): Track | null {
  const x0 = Math.min(...room.map((p) => p.x)), y0 = Math.min(...room.map((p) => p.y))
  const place = ([i, j]: Cell): Pt => ({ x: x0 + (i + 0.5) * CELL, y: y0 + (j + 0.5) * CELL })
  const things = [...level.items.filter((i) => !FLAT.includes(i.kind)).map((i) => ({ x: i.x, y: i.y, rot: i.rot, w: i.w, d: i.d })), ...others.filter((s) => !s.wall && !s.item).map((s) => ({ x: s.x, y: s.z, rot: s.rot, w: s.size.w, d: s.size.d }))]
  const clear = (p: Pt, shape: Pt[]) => shape.every((a, i) => distToSegment(p, a, shape[(i + 1) % shape.length]!) > radius + 0.17)
  const free = (p: Pt) => pointInPolygon(p, room) && clear(p, room) && closed.every((c) => !pointInPolygon(p, c) && clear(p, c))
    && things.every((t) => { const v = within(t, p); return Math.abs(v.x) > t.w / 2 + radius || Math.abs(v.y) > t.d / 2 + radius })
  const open = new Map<string, Cell>()
  // shortcut: at most 60 × 60 cells, about 20 m a side; make the cells grow with the room if there are bigger halls.
  for (let j = 0; j < 60; j++) for (let i = 0; i < 60; i++) if (free(place([i, j]))) open.set(keyOf([i, j]), [i, j])
  const closest = (p: Pt) => [...open.values()].reduce<Cell | null>((a, c) => (a && Math.hypot(place(a).x - p.x, place(a).y - p.y) <= Math.hypot(place(c).x - p.x, place(c).y - p.y) ? a : c), null)
  const start = closest(dock)
  if (!start) return null
  /** Every cell that can be reached from `from`, with the one it was reached through. */
  const flood = (from: Cell, to?: Cell) => {
    const via = new Map<string, Cell | null>([[keyOf(from), null]]), queue = [from]
    for (const c of queue) {
      if (to && keyOf(c) === keyOf(to)) break
      for (const [di, dj] of [[1, 0], [-1, 0], [0, 1], [0, -1]] as const) {
        const n = open.get(keyOf([c[0] + di, c[1] + dj]))
        if (n && !via.has(keyOf(n))) via.set(keyOf(n), c), queue.push(n)
      }
    }
    return via
  }
  const way = (from: Cell, to: Cell): Cell[] => {
    const via = flood(from, to), out: Cell[] = []
    for (let c: Cell | null | undefined = to; c; c = via.get(keyOf(c))) out.unshift(c)
    return out
  }
  const reach = flood(start)
  const rows = [...open.values()].filter((c) => reach.has(keyOf(c))).sort((a, b) => a[1] - b[1] || (a[1] % 2 ? b[0] - a[0] : a[0] - b[0]))
  const cells: Cell[] = [start]
  for (const c of rows) cells.push(...way(cells.at(-1)!, c).slice(1))
  cells.push(...way(cells.at(-1)!, start).slice(1))
  return {
    loop: [dock, ...cells.map(place), dock],
    home: (from) => {
      const near = [...reach.keys()].map((k) => open.get(k)!).reduce((a, c) => (Math.hypot(place(a).x - from.x, place(a).y - from.y) <= Math.hypot(place(c).x - from.x, place(c).y - from.y) ? a : c))
      return [from, ...way(near, start).map(place), dock]
    },
  }
}

/** Parts that move by themselves. */
const part = (make: (b: Builder) => void) => {
  let g: THREE.BufferGeometry | undefined
  return () => {
    if (!g) { const b = new Builder(); make(b); g = b.build() }
    return g
  }
}
const vacuumBody = part((b) => b.cyl(RADIUS, RADIUS, 0.075, 0, 0.012, 0, PAL.white, 32).cyl(0.15, 0.165, 0.008, 0, 0.087, 0, PAL.dark, 32).cyl(0.05, 0.05, 0.022, 0, 0.095, -0.05, PAL.black, 20).box(0.05, 0.004, 0.02, 0, 0.095, 0.08, PAL.terracotta).box(0.26, 0.04, 0.02, 0, 0.025, 0.155, PAL.dark))
const mowerBody = part((b) => {
  b.ball(0.26, 0.12, 0.37, 0, 0.145, 0, PAL.terracotta, 4).ball(0.17, 0.1, 0.25, 0, 0.195, -0.03, PAL.dark, 3).box(0.3, 0.05, 0.04, 0, 0.09, 0.32, PAL.dark).cyl(0.04, 0.04, 0.02, 0, 0.285, -0.08, PAL.red, 16)
  for (const s of [-1, 1]) b.cyl(0.105, 0.105, 0.06, s * 0.29, 0.105, -0.17, PAL.rubber, 20, [0, 0, s * FRONT]).cyl(0.045, 0.045, 0.03, s * 0.19, 0.045, 0.24, PAL.rubber, 14, [0, 0, s * FRONT])
})
/** What leaves its dock: a vacuum or a mower. */
export const robotBody = (kind: DeviceKind) => (kind === 'mower' ? mowerBody() : vacuumBody())
/** Half as wide as a mower is. */
export const MOWER = 0.28
export const litterGlobe = part((b) => b.ball(0.25, 0.25, 0.25, 0, 0, 0, PAL.white, 4).add(new THREE.TorusGeometry(0.17, 0.02, 10, 36), PAL.terracotta, 0, 0.02, 0.182).cyl(0.165, 0.165, 0.012, 0, 0.02, 0.183, PAL.black, 32, [FRONT, 0, 0]).box(0.02, 0.36, 0.02, 0.236, -0.18, -0.04, PAL.steel))
export const cat = part((b) => {
  const fur = 0x5b4a40
  b.ball(0.085, 0.12, 0.09, 0, 0.12, 0, fur, 2).ball(0.068, 0.06, 0.06, 0, 0.27, 0.035, fur, 2).ball(0.05, 0.085, 0.03, 0, 0.13, 0.066, PAL.cream, 2)
  for (const s of [-1, 1]) b.cyl(0, 0.022, 0.05, s * 0.038, 0.31, 0.03, fur, 4).ball(0.022, 0.018, 0.035, s * 0.04, 0.018, 0.08, PAL.cream, 1).ball(0.009, 0.011, 0.006, s * 0.026, 0.28, 0.09, 0xd8b25a, 1)
  b.add(new THREE.TorusGeometry(0.08, 0.018, 8, 16, Math.PI), fur, 0.09, 0.03, -0.02, [FRONT, 0, 0.4])
})
export const valveBody = (b: Builder) => b.cyl(0.014, 0.014, 0.34, -0.17, 0, 0.045, PAL.steel, 12, [0, 0, -FRONT]).cyl(0.026, 0.026, 0.12, -0.06, 0, 0.045, PAL.metal, 12, [0, 0, -FRONT]).box(0.085, 0.12, 0.05, 0, -0.045, 0.05, PAL.white)
export const valvePipe = part(valveBody)
/** The lever of a water valve: along the pipe while the water runs. */
export const LEVER: [number, number, number] = [0, 0.03, 0.075]
export const leverBody = (b: Builder, x = 0, y = 0, z = 0) => b.cyl(0.018, 0.018, 0.02, x, y, z, PAL.metal, 14, [FRONT, 0, 0]).box(0.12, 0.024, 0.012, x + 0.045, y - 0.012, z + 0.018, PAL.terracotta)
export const lever = part((b) => leverBody(b))
export const lockKnob = part((b) => b.box(0.022, 0.075, 0.022, 0, -0.0375, 0, PAL.metal))
const SLATS = 14
/** Unit square of slats hanging from y = 1 down to y = 0. */
export const slats = part((b) => {
  for (let i = 0; i < SLATS; i++) b.box(1, 0.8 / SLATS, 0.012, 0, i / SLATS, 0, i % 2 ? PAL.linen : PAL.cream, [0.12, 0, 0])
  b.box(1.01, 0.03, 0.026, 0, 0, 0, PAL.woodPale)
})
export const facing = (rot: number) => -rad(rot)
