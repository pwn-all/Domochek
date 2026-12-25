// Where power comes from and where it goes: solar, battery, car charger and grid meter, the house between them, and the car at its charger.
import { contourAt, footprints, heading, labelPoint, placementPose, pointInPolygon, polygonArea, segmentHit } from '../lib/geometry'
import { charging, powerOf } from '../lib/power'
import type { Device, Home, Id, Item, Level, Placement, Pt } from '../lib/types'
import { itemPose, itemRect } from './pose'
import { arrayOf, spotOf, type Roof } from './roof'
import type { Spot } from './runtime'
import { contoursOf, FLOW_KINDS, flowDirection, houseLoad, type FlowKind } from './scales'
import { itemOutdoors } from './yard'

export interface EnergyNode extends Spot { id: Id; kind: FlowKind; power: number; /** Panels this power comes from. */ panels?: Id }

export function energyNodes(home: Home, devices: Record<Id, Device>, roofList: Roof[]): { nodes: EnergyNode[]; hub: Spot | null } {
  const nodes: EnergyNode[] = []
  const drawn = home.levels.flatMap((l) => l.items.filter((i) => i.kind === 'solar').map((item) => ({ l, item })))
  const over = (item: Item, l: Level): Spot => {
    const at = itemPose(item, roofList)
    return { levelId: at.roof ? 'roof:' + roofList.indexOf(at.roof) : (itemOutdoors(l, item) ? 'yard:' : '') + l.id, x: at.position.x, z: at.position.z, h: at.position.y + 0.15 }
  }
  home.levels.forEach((level, index) => {
    for (const p of level.placements) {
      const d = p.deviceId ? devices[p.deviceId] : undefined, kind = p.kind as FlowKind
      const power = d ? powerOf(d) : null
      const spot = FLOW_KINDS.includes(p.kind) && typeof power === 'number' ? spotOf(level, index, p, roofList, home.northDeg) : null
      if (!spot) continue
      const own = arrayOf(level, index, p, roofList, home.northDeg)
      if (own) nodes.push({ ...over(own, level), id: p.id, kind, power: power!, panels: p.id })
      // An inverter on a wall: its power starts at the panels drawn on the plan, not at the box.
      // shortcut: every inverter feeds from all of them alike; split them once placements can name their panels.
      else if (kind === 'solar' && drawn.length) for (const { l, item } of drawn) nodes.push({ ...over(item, l), id: p.id + ':' + item.id, kind, power: power! / drawn.length, panels: item.id })
      else nodes.push({ ...spot, id: p.id, kind, power: power! })
    }
  })
  const level = home.levels.find((l) => l.elevation >= 0) ?? home.levels[0]
  const main = level && footprints(level).sort((a, b) => polygonArea(b) - polygonArea(a))[0]
  const c = main && labelPoint(main)
  return { nodes, hub: nodes.length && c ? { levelId: level.id, x: c.x, h: 1.3, z: c.y } : null }
}

export interface Stream { id: string; from: Spot; to: Spot; source: FlowKind; toKind: FlowKind | 'house'; power: number }
const SOURCES: FlowKind[] = ['solar', 'battery', 'meter']
/** Who feeds whom. The sun serves the house first, then the battery, the car and the grid; what it cannot cover comes from the battery, the rest from the grid. */
export function streams(nodes: EnergyNode[], hub: Spot | null): Stream[] {
  if (!hub) return []
  const give = SOURCES.flatMap((kind) => nodes.filter((n) => n.kind === kind && flowDirection(kind, n.power) > 0)).map((n) => ({ n, left: Math.abs(n.power) }))
  const taking = (kind: FlowKind) => nodes.filter((n) => n.kind === kind && flowDirection(kind, n.power) < 0).map((n) => ({ id: n.id, at: n as Spot, kind: kind as Stream['toKind'], left: Math.abs(n.power) }))
  const take = [{ id: 'house', at: hub, kind: 'house' as Stream['toKind'], left: Math.max(0, houseLoad(nodes)) }, ...taking('battery'), ...taking('ev_charger'), ...taking('meter')]
  const out: Stream[] = []
  for (const g of give)
    for (const t of take) {
      const power = Math.min(g.left, t.left)
      if (power < 1 || g.n.kind === t.kind) continue
      ;(g.left -= power), (t.left -= power)
      out.push({ id: g.n.id + '>' + t.id, from: g.n, to: t.at, source: g.n.kind, toKind: t.kind, power })
    }
  return out
}

export const CAR = { w: 1.85, d: 4.5, h: 1.5 }
/** A car may stand on these, or beneath them. */
const FLAT = new Set(['rug', 'terrace', 'canopy'])
export interface Parked { id: Id; levelId: string; /** The car on the plan it stands for. */ item: boolean; x: number; z: number; rot: number; w: number; d: number; from: Spot; /** Where the cable goes in, and how high. */ port: Pt; on: boolean }

/** A place for the car beside its charger: along the wall or nose first, where neither walls nor things are in the way. */
export function parkAt(level: Level, p: Placement): Pick<Item, 'x' | 'y' | 'rot'> | null {
  const pose = placementPose(level, p)
  if (!pose) return null
  const free = (i: Pick<Item, 'x' | 'y' | 'rot'>) => {
    const box = itemRect({ ...i, ...CAR }, 0.1), sides = box.map((a, k) => [a, box[(k + 1) % 4]!] as const)
    if (level.walls.some((w) => pointInPolygon(w.a, box) || pointInPolygon(w.b, box) || sides.some(([a, b]) => { const hit = segmentHit(a, b, w.a, w.b); return !!hit && hit.t >= 0 && hit.t <= 1 && hit.u >= 0 && hit.u <= 1 }))) return false
    return !level.items.some((o) => !FLAT.has(o.kind) && o.kind !== 'ev_charger' && (o.kind !== 'solar' || o.mount === 'ground') && (pointInPolygon(o, box) || itemRect(o).some((c) => pointInPolygon(c, box)) || box.some((c) => pointInPolygon(c, itemRect(o)))))
  }
  const ways = p.anchor.type === 'wall' ? [pose.rot] : [0, 90, 180, 270].map((a) => pose.rot + a)
  const all = ways.flatMap((rot) => {
    const f = heading(rot), r = { x: f.y, y: -f.x }, at = (out: number, along: number, turn: number) => ({ x: pose.x + f.x * out + r.x * along, y: pose.y + f.y * out + r.y * along, rot: (rot + turn + 360) % 360 })
    return [...[0, 1.2, -1.2, 2.2, -2.2].map((k) => at(0.55 + CAR.w / 2, k, 90)), ...[0, 1.2, -1.2].map((k) => at(0.6 + CAR.d / 2, k, 180))]
  })
  return all.find(free) ?? null
}

/** Every charger with the car it charges: one drawn on the plan nearby, or one that comes while it charges. */
export function parked(home: Home, devices: Record<Id, Device>, roofList: Roof[]): Parked[] {
  return home.levels.flatMap((level, index) => level.placements.flatMap((p) => {
    const from = p.kind === 'ev_charger' ? spotOf(level, index, p, roofList) : null, pose = from && placementPose(level, p)
    if (!from || !pose || from.levelId.startsWith('roof:')) return []
    const f = heading(pose.rot), here = contourAt(contoursOf(level), { x: pose.x + f.x * 0.2, y: pose.y + f.y * 0.2 })?.id
    const own = level.items.filter((i) => i.kind === 'car' && contourAt(contoursOf(level), i)?.id === here && Math.hypot(i.x - pose.x, i.y - pose.y) < 6).sort((a, b) => Math.hypot(a.x - pose.x, a.y - pose.y) - Math.hypot(b.x - pose.x, b.y - pose.y))[0]
    const at = own ?? parkAt({ ...level, items: [...level.items, ...level.placements.flatMap((q) => arrayOf(level, index, q, roofList, home.northDeg) ?? [])] }, p)
    if (!at) return []
    const { w, d } = own ?? CAR, look = heading(at.rot), side = { x: look.y, y: -look.x }
    // The flap is on whichever side of the car is nearer, or in its nose.
    const port = [[w / 2, -d * 0.3], [-w / 2, -d * 0.3], [0, d / 2]].map(([x, y]) => ({ x: at.x + side.x * x! + look.x * y!, y: at.y + side.y * x! + look.y * y! })).sort((a, b) => Math.hypot(a.x - pose.x, a.y - pose.y) - Math.hypot(b.x - pose.x, b.y - pose.y))[0]!
    const device = devices[p.deviceId ?? '']
    return [{ id: p.id, levelId: from.levelId, item: !!own, x: at.x, z: at.y, rot: at.rot, w, d, from, port, on: !!device && charging(device) }]
  }))
}
