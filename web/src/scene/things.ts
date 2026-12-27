// Devices with a body of their own size: what they look like, where they stand, and which furniture is the same thing.
import * as THREE from 'three'
import { canTurn, type ItemKind } from '../lib/catalog'
import { ahead, faceOut, hasFace, quarters } from '../lib/face'
import { contourAt, contoursOf, deg, dist, distToSegment, heading, houseWalls, lerp, placementPose, pointInPolygon, pointOnWall, projectOnWall, rad, roomOf, wallLength, wallNormal } from '../lib/geometry'
import type { DeviceKind, Id, Item, Level, Opening, Placement, Pt, Wall } from '../lib/types'
import { mergeGeometries } from 'three/examples/jsm/utils/BufferGeometryUtils.js'
import { Builder, PAL } from './build'
import { itemModel } from './furniture'
import { table } from '../lib/table'
import { isShelter } from './shelter'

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
  heater: { w: 1, d: 0.1, h: 0.55, like: 'radiator' },
  tv: { w: 1.12, d: 0.06, h: 0.65, make: (b) => b.box(0.4, 0.3, 0.03, 0, -0.15, 0.015, PAL.dark).box(1.12, 0.65, 0.03, 0, -0.325, 0.045, PAL.black).box(1.09, 0.61, 0.004, 0, -0.3, 0.061, PAL.glassDark) },
  boiler: { w: 0.44, d: 0.46, h: 0.86, make: (b) => b.cyl(0.21, 0.21, 0.74, 0, -0.37, 0.24, PAL.white, 32).cyl(0.14, 0.21, 0.06, 0, 0.37, 0.24, PAL.white, 32).cyl(0.21, 0.14, 0.06, 0, -0.43, 0.24, PAL.white, 32).cyl(0.012, 0.012, 0.3, -0.07, -0.72, 0.24, PAL.metal, 8).cyl(0.012, 0.012, 0.3, 0.07, -0.72, 0.24, PAL.terracotta, 8).box(0.3, 0.05, 0.05, 0, 0.2, 0.015, PAL.metal).box(0.12, 0.34, 0.02, 0, -0.2, 0.44, PAL.glassDark) },
})
/** The same thing drawn as furniture: a device next to it moves in instead of standing beside its twin. */
export const TWIN: Partial<Record<DeviceKind, ItemKind>> = table({ washer: 'washing_machine', dryer: 'dryer', dishwasher: 'dishwasher', stove: 'stove', tv: 'tv', boiler: 'boiler', heat_pump: 'heat_pump', heater: 'radiator', planter: 'plant', appliance: 'fridge' })
const SMALL: DeviceKind[] = ['microwave', 'coffee_machine', 'freshener', 'planter', 'media']
/** One stands on the other. */
export const LAUNDRY: DeviceKind[] = ['washer', 'dryer']
const TOPS: string[] = ['counter', 'island', 'dining_table', 'round_table', 'desk', 'coffee_table', 'nightstand', 'dresser', 'garden_table', 'dishwasher', 'washing_machine', 'dryer'] satisfies ItemKind[]
/** How far down a device reaches from its point: a lamp on a table ends there and has no post through it, and without the table it stands on the floor. */
export const footOf = (level: Pick<Level, 'items'>, kind: DeviceKind, at: Pt & { height: number }) =>
  kind === 'light' && at.height <= 2 ? at.height - Math.max(0, ...level.items.flatMap((i) => (i.h > 0.2 && i.h < at.height && !isShelter(i.kind) && outsideOf(i, at) === 0 ? [i.h] : []))) : at.height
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
  /** It hangs on a wall, and comes down with it where that is cut. */
  lifted?: boolean
  cabinet: boolean
  /** The furniture that is this device: nothing more is drawn. */
  item?: Item
}

/** On a wall, and it comes down where that is cut. What is no stand is a small thing on it. */
export const hangs = (s: Stand | undefined) => !s || s.wall || !!s.lifted

const geometries = new Map<string, THREE.BufferGeometry>()
/** The still part of a body in its own frame, shared and never disposed. */
export function bodyOf(kind: DeviceKind, wall: boolean, cabinet = false): THREE.BufferGeometry | null {
  const body = (wall && HANGING[kind]) || STANDING[kind], key = `${kind}:${body === HANGING[kind]}:${cabinet}`
  if (!body) return null
  let g = geometries.get(key)
  if (!g) {
    if (body.like) g = itemModel(body.like, body.w, body.d, body.h).solid
    if (g && body === HANGING[kind]) g = g.clone().translate(0, -body.h / 2, body.d / 2)
    if (!g) {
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
  // A new heater is put near the floor; only later somebody hangs it higher.
  if (HANGING[kind] && kind !== 'heater') return bodyOf(kind, true)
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
  const out = new Map<Id, Stand>(), taken = new Set<Id>(), stacked: [Id, Id][] = []
  for (const p of level.placements) {
    const pose = placementPose(level, p), size = STANDING[p.kind]
    if (!pose || !size || (p.anchor.type === 'point' && p.anchor.on)) continue
    const at = { x: pose.x, y: pose.y }, room = roomOf(level, contoursOf(level), p)
    const beside = (i: Item) => contourAt(contoursOf(level), i)?.id === room
    const twin = level.items.filter((i) => i.kind === TWIN[p.kind] && !taken.has(i.id) && outsideOf(i, at) < NEAR && beside(i)).sort((a, b) => outsideOf(a, at) - outsideOf(b, at))[0]
    if (twin) {
      taken.add(twin.id)
      out.set(p.id, { x: twin.x, z: twin.y, rot: twin.rot, y: 0, size: twin, wall: false, cabinet: false, item: twin })
      continue
    }
    const onWall = p.anchor.type === 'wall', hanging = onWall && HANGING[p.kind]
    if (hanging) { out.set(p.id, { x: at.x, z: at.y, rot: pose.rot, y: Math.max(hanging.h / 2, pose.height), size: hanging, wall: true, cabinet: false }); continue }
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
    // On brackets, once somebody has said that it hangs higher than a unit on the ground is tall.
    const lifted = onWall && p.kind === 'heat_pump' && pose.height > 1.2
    // One of them may stand on the other. The height alone says little: it may be that of a tap on the wall behind.
    const high = pose.height - size.h > 0.3
    // Put right on the top of the other one, it is meant to stand there.
    const near = (away: number, h: number) => (high ? away < 0.3 : !onWall && away === 0 && pose.height > h - 0.1)
    const machine = LAUNDRY.includes(p.kind) ? level.items.find((i) => LAUNDRY.some((k) => TWIN[k] === i.kind) && near(outsideOf(i, at), i.h) && beside(i)) : undefined
    // It stands where that one does, however far from the wall.
    if (machine && !onWall) ({ x, y } = machine), (rot = p.rot ? rot : machine.rot)
    // What was put on a machine stands above one that was only tapped onto the wall, however high that was.
    const rank = (o: Placement, h: number) => (o.anchor.type === 'point' && h - STANDING[o.kind]!.h > 0.3 ? 100 : 0) + h
    const other = !high || !LAUNDRY.includes(p.kind) ? undefined : level.placements.flatMap((o) => { const q = o !== p && LAUNDRY.includes(o.kind) && roomOf(level, contoursOf(level), o) === room ? placementPose(level, o) : null; return q && rank(o, q.height) < rank(p, pose.height) && dist(q, at) < 0.5 ? [{ o, away: dist(q, at) }] : [] }).sort((a, b) => a.away - b.away)[0]?.o
    if (other && !onWall && !machine) stacked.push([p.id, other.id])
    const beneath = [...(machine ? [machine.h] : []), ...(other ? [STANDING[other.kind]!.h] : [])]
    const above = beneath.length ? Math.max(...beneath, pose.height - size.h) : 0
    out.set(p.id, { x, z: y, rot, y: cabinet ? CABINET : lifted ? pose.height - size.h / 2 : above, size, wall: false, cabinet, lifted })
  }
  // It stands where that one does. Which way it looks somebody may have said.
  for (const [id, below] of stacked) {
    const s = out.get(id)!, b = out.get(below)
    if (b) out.set(id, { ...s, x: b.x, z: b.z, rot: level.placements.find((p) => p.id === id)!.rot ? s.rot : b.rot })
  }
  return out
}

/** Where a device looks that stands or lies somewhere: cameras and panels where they were turned, everything else away from the wall. */
export function looksTo(level: Level, p: Placement, pose: Pt & { rot: number }): number {
  if (p.anchor.type === 'wall' || p.anchor.on || canTurn(p)) return pose.rot
  return standsOf({ ...level, placements: [p] }).get(p.id)?.rot ?? faceOut(level, 0.1, quarters(pose)).rot
}

/** The opening next to a place. The way to it ends at its edge: counted from its middle, a wide garage door would win over the small one that a sensor sits on. */
export function nearestOpening(level: Level, at: Pt, reach: number, may: (o: Opening) => boolean = () => true): { opening: Opening; wall: Wall } | null {
  let best: ReturnType<typeof nearestOpening> = null
  for (const o of level.openings) {
    const w = level.walls.find((w) => w.id === o.wallId)
    if (!w || !may(o)) continue
    const away = distToSegment(at, pointOnWall(w, o.offset - o.width / 2), pointOnWall(w, o.offset + o.width / 2))
    if (away < reach) (reach = away), (best = { opening: o, wall: w })
  }
  return best
}

/** On the wall itself a device belongs to what it hangs at, however near the door in the next wall is. */
export const openingOf = (level: Level, { anchor: a }: Placement, at: Pt, reach: number, may: (o: Opening) => boolean = () => true) =>
  nearestOpening(level, at, reach, (o) => may(o) && a.type === 'wall' && o.wallId === a.wallId && Math.abs(o.offset - a.offset) <= o.width / 2) ?? nearestOpening(level, at, reach, may)

/** The window, door or gate that blinds and shutters belong to, and the side of the wall they are on. */
export function coveredOpening(level: Level, p: Placement): { opening: Opening; x: number; z: number; rot: number } | null {
  const pose = p.kind === 'cover' ? placementPose(level, p) : null
  if (!pose) return null
  const near = openingOf(level, p, pose, 0.8)
  if (!near) return null
  const { opening, wall: w } = near, c = pointOnWall(w, opening.offset)
  const side = p.anchor.type === 'wall' && p.anchor.wallId === w.id ? p.anchor.side : projectOnWall(w, pose).side, n = wallNormal(w), k = side * (w.thickness / 2 + 0.04)
  return { opening, x: c.x + n.x * k, z: c.y + n.y * k, rot: deg(Math.atan2(-n.x * side, n.y * side)) }
}

// ── The robot vacuum's way ──────────────────────────────────────────────────

const CELL = 0.34, RADIUS = 0.17
/** Robots drive over these. */
const FLAT: string[] = ['rug', 'terrace'] satisfies ItemKind[]
/** What a robot keeps from the middle of a wall, besides its own half width. */
const OFF = 0.17
type Cell = [i: number, j: number]
const keyOf = (c: Cell) => c.join()

/** The walls between the doors in them, a little short at each end: round a corner a robot goes closer. */
export const barriers = (level: Level): Pt[][] => houseWalls(level.walls).flatMap((w) => {
  const doors = level.openings.filter((o) => o.wallId === w.id && o.kind !== 'window').sort((a, b) => a.offset - b.offset)
  const ends = [0, ...doors.flatMap((o) => [o.offset - o.width / 2, o.offset + o.width / 2]), wallLength(w)]
  return ends.flatMap((from, i) => { const l = ends[i + 1]! - from, k = Math.min(OFF, l / 2); return i % 2 || l < 0.01 ? [] : [[pointOnWall(w, from + k), pointOnWall(w, from + l - k)]] })
})

export interface Track { /** From the dock over the whole floor and back. */ loop: Pt[]; /** The shortest way to the dock. */ home: (from: Pt) => Pt[] }
/** Row by row over everything the robot can reach; null where it cannot leave its dock. `closed` keeps it off the walls inside, and a mower out of the house and off the fences. */
export function trackOf(room: Pt[], level: Pick<Level, 'items'>, others: Stand[], dock: Pt, closed: Pt[][] = [], radius = RADIUS): Track | null {
  const xs = room.map((p) => p.x), ys = room.map((p) => p.y), x0 = Math.min(...xs), y0 = Math.min(...ys)
  // In a hall or on a big lawn the rows are wider, but never more than 60.
  const cell = Math.max(CELL, (Math.max(...xs) - x0) / 60, (Math.max(...ys) - y0) / 60)
  const place = ([i, j]: Cell): Pt => ({ x: x0 + (i + 0.5) * cell, y: y0 + (j + 0.5) * cell })
  const things = [...level.items.filter((i) => !FLAT.includes(i.kind)).map((i) => ({ x: i.x, y: i.y, rot: i.rot, w: i.w, d: i.d })), ...others.filter((s) => !s.wall && !s.item).map((s) => ({ x: s.x, y: s.z, rot: s.rot, w: s.size.w, d: s.size.d }))]
  const clear = (p: Pt, shape: Pt[]) => shape.every((a, i) => distToSegment(p, a, shape[(i + 1) % shape.length]!) > radius + OFF)
  const free = (p: Pt) => pointInPolygon(p, room) && clear(p, room) && closed.every((c) => !pointInPolygon(p, c) && clear(p, c))
    && things.every((t) => { const v = within(t, p); return Math.abs(v.x) > t.w / 2 + radius || Math.abs(v.y) > t.d / 2 + radius })
  const open = new Map<string, Cell>()
  for (let j = 0; j < 60; j++) for (let i = 0; i < 60; i++) if (free(place([i, j]))) open.set(keyOf([i, j]), [i, j])
  /** How far a place is from each wall and each thing; less than nothing inside a thing. */
  const gaps = (p: Pt) => [...[room, ...closed].flatMap((shape) => shape.map((a, i) => distToSegment(p, a, shape[(i + 1) % shape.length]!))), ...things.map((t) => { const v = within(t, p); return Math.max(Math.abs(v.x) - t.w / 2, Math.abs(v.y) - t.d / 2) })]
  // It leaves its dock straight and goes through nothing but what the dock stands under. It may squeeze past a corner, or a dock between two things would hold it.
  const least = gaps(dock).map((g) => (g > 0 ? Math.min(radius, g) / 2 : -Infinity)), far = (c: Cell) => dist(place(c), dock)
  const straight = (c: Cell) => {
    for (let k = 0.05; k < far(c); k += 0.05) if (gaps(lerp(dock, place(c), k / far(c))).some((g, i) => g < least[i]!)) return false
    return true
  }
  const start = [...open.values()].sort((a, b) => far(a) - far(b)).find(straight)
  if (!start) return null
  // Where the rows are further apart, something may stand between two of them.
  const cuts = Math.ceil(cell / (2 * radius)), asked = new Map<string, boolean>()
  const passes = (a: Cell, b: Cell) => {
    const key = a[0] + b[0] + ',' + (a[1] + b[1]), known = asked.get(key) ?? Array.from({ length: cuts - 1 }, (_, k) => lerp(place(a), place(b), (k + 1) / cuts)).every(free)
    asked.set(key, known)
    return known
  }
  /** Every cell that can be reached from `from`, with the one it was reached through. */
  const flood = (from: Cell, to?: Cell) => {
    const via = new Map<string, Cell | null>([[keyOf(from), null]]), queue = [from]
    for (const c of queue) {
      if (to && keyOf(c) === keyOf(to)) break
      for (const [di, dj] of [[1, 0], [-1, 0], [0, 1], [0, -1]] as const) {
        const n = open.get(keyOf([c[0] + di, c[1] + dj]))
        if (n && !via.has(keyOf(n)) && passes(c, n)) via.set(keyOf(n), c), queue.push(n)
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
/** Unit square of slats hanging from y = 0 down to y = -1. */
export const slats = part((b) => {
  for (let i = 0; i < SLATS; i++) b.box(1, 0.8 / SLATS, 0.012, 0, i / SLATS - 1, 0, i % 2 ? PAL.linen : PAL.cream, [0.12, 0, 0])
  b.box(1.01, 0.03, 0.026, 0, -1, 0, PAL.woodPale)
})
export const facing = (rot: number) => -rad(rot)
