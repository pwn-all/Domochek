// Where power comes from and where it goes: solar, battery, car charger and grid meter, the house between them, and the car at its charger.
import { contourAt, dist, footprints, heading, houseWalls, labelPoint, lerp, placementPose, pointInPolygon, polygonArea, projectOnWall, roomOf, segmentHit } from '../lib/geometry'
import { charging, powerNow, powerOf } from '../lib/power'
import type { Device, Home, Id, Item, Level, Placement, Pt } from '../lib/types'
import { offsetPolygon } from './geo'
import { itemPose, itemRect, standingOn } from './pose'
import { arrayOf, roofSurface, roofTop, spotOf, type Roof } from './roof'
import type { Spot } from './runtime'
import { contoursOf, FLOW_KINDS, flowDirection, houseLoad, type FlowKind } from './scales'
import { standsOf } from './things'
import { POST, postSpots, shelterOf, toPlan } from './shelter'
import { itemOutdoors } from './yard'

export interface EnergyNode extends Spot { id: Id; kind: FlowKind; power: number; /** Panels this power comes from. */ panels?: Id }

export function energyNodes(home: Home, devices: Record<Id, Device>, roofList: Roof[]): { nodes: EnergyNode[]; hub: Spot | null; /** What measures power and is not on the plan: it has its share, only no line. */ loose: EnergyNode[]; /** What the house uses, without the car. */ load: number | null; /** How much of what comes in runs to the house. */ demand: number } {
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
  const placed = new Set(home.levels.flatMap((l) => l.placements.map((p) => p.deviceId)))
  const loose = Object.values(devices).flatMap((d) => { const power = powerOf(d); return FLOW_KINDS.includes(d.kind) && power !== null && !placed.has(d.id) ? [{ levelId: '', x: 0, h: 0, z: 0, id: d.id, kind: d.kind as FlowKind, power }] : [] })
  const level = home.levels.find((l) => l.elevation >= 0) ?? home.levels[0]
  const main = level && footprints(level).sort((a, b) => polygonArea(b) - polygonArea(a))[0]
  const c = main && labelPoint(main)
  // Counted over everything that measures, on the plan or not, like everywhere else.
  const { mute, grid, house, car } = powerNow(Object.values(devices)), load = house === null ? null : Math.max(0, house - (car ?? 0))
  // Without a main meter nobody knows how much of the sun goes out to the street, so all of it runs to the house. One that is silent will tell.
  return { load, demand: grid === null && !mute ? Math.max(load ?? 0, houseLoad([...nodes, ...loose])) : (load ?? 0), nodes, loose, hub: nodes.length && c ? { levelId: level.id, x: c.x, h: 1.3, z: c.y } : null }
}

export interface Stream { id: string; from: Spot; to: Spot; source: FlowKind; toKind: FlowKind | 'house'; power: number; /** One of its ends is not on the plan. */ unseen?: boolean }
const SOURCES: FlowKind[] = ['solar', 'battery', 'meter']
/** Who feeds whom. The sun serves the house first, then the battery, the car and the grid; what it cannot cover comes from the battery, the rest from the grid. */
export function streams(placed: EnergyNode[], hub: Spot | null, demand: number, loose: EnergyNode[] = []): Stream[] {
  // Without a house on the plan it still has its share, only no line.
  const house: Spot = hub ?? { levelId: '', x: 0, h: 0, z: 0 }
  const nodes = [...placed, ...loose], unseen = (at: Spot) => loose.includes(at as EnergyNode) || (at === house && !hub)
  const give = SOURCES.flatMap((kind) => nodes.filter((n) => n.kind === kind && flowDirection(kind, n.power) > 0)).map((n) => ({ n, left: Math.abs(n.power) }))
  const taking = (kind: FlowKind) => nodes.filter((n) => n.kind === kind && flowDirection(kind, n.power) < 0).map((n) => ({ id: n.id, at: n as Spot, kind: kind as Stream['toKind'], left: Math.abs(n.power) }))
  const take = [{ id: 'house', at: house, kind: 'house' as Stream['toKind'], left: demand }, /* What an inverter needs at night. */ ...taking('solar'), ...taking('battery'), ...taking('ev_charger'), ...taking('meter')]
  const out: Stream[] = []
  for (const g of give)
    for (const t of take) {
      const power = Math.min(g.left, t.left)
      // One inverter may feed another one, but what a battery gives is not for the next battery.
      if (power < 1 || (g.n.kind === t.kind && t.kind !== 'solar')) continue
      ;(g.left -= power), (t.left -= power)
      out.push({ id: g.n.id + '>' + t.id, from: g.n, to: t.at, source: g.n.kind, toKind: t.kind, power, ...((unseen(g.n) || unseen(t.at)) && { unseen: true }) })
    }
  return out
}

/** Metres a line keeps from a wall it runs down, from a house it runs round, and from what it lies on. */
const SKIN = 0.07, ASIDE = 0.3, LIE = 0.07
/** The nearest place on each side of an outline, the nearest side first. */
const besides = (p: Pt, poly: Pt[]) => poly.map((a, i) => {
  const b = poly[(i + 1) % poly.length]!, l2 = dist(a, b) ** 2
  return { ...lerp(a, b, l2 && Math.min(1, Math.max(0, ((p.x - a.x) * (b.x - a.x) + (p.y - a.y) * (b.y - a.y)) / l2))), side: i }
}).sort((a, b) => dist(p, a) - dist(p, b))
/** Along an outline from one place to another, the shorter way. */
function along(poly: Pt[], a: Pt, b: Pt): Pt[] {
  const n = poly.length, from = besides(a, poly)[0]!, to = besides(b, poly)[0]!
  if (from.side === to.side) return [from, to]
  const on: Pt[] = [from], back: Pt[] = [from]
  for (let i = from.side; i !== to.side; i = (i + 1) % n) on.push(poly[(i + 1) % n]!)
  for (let i = from.side; i !== to.side; i = (i - 1 + n) % n) back.push(poly[i]!)
  const long = (way: Pt[]) => way.reduce((sum, p, i) => sum + (i ? dist(way[i - 1]!, p) : 0), 0)
  return [[...on, to], [...back, to]].sort((x, y) => long(x) - long(y))[0]!
}
/** Through the yard from a to b, round every house in between, the nearest one first. */
function across(a: Pt, b: Pt, rings: Pt[][]): Pt[] {
  const reach = (r: Pt[]) => Math.min(...r.map((c, i) => { const hit = segmentHit(a, b, c, r[(i + 1) % r.length]!); return hit && hit.t > 0 && hit.t < 1 && hit.u >= 0 && hit.u <= 1 ? hit.t : 1 }))
  const wall = rings.filter((r) => reach(r) < 1).sort((x, y) => reach(x) - reach(y))[0]
  if (!wall) return [a, b]
  const rest = rings.filter((r) => r !== wall), way = along(wall, a, b)
  return [...across(a, way[0]!, rest), ...way.slice(1, -1), ...across(way.at(-1)!, b, rest)]
}
/** Over the ground from a to b: along the walls of a house, straight through the yard. */
function round(a: Pt, b: Pt, houses: Pt[][]): Pt[] {
  const rings = houses.map((h) => offsetPolygon(h, ASIDE)), at = (p: Pt) => rings.find((r) => pointInPolygon(p, r))
  const near = (p: Pt, ring: Pt[]) => besides(p, ring)[0]!, own = at(a), other = at(b)
  if (own && own === other) return along(own, a, b)
  const leave = own ? near(b, own) : a, enter = other ? near(leave, other) : b
  return [...(own ? along(own, a, leave).slice(0, -1) : []), ...across(leave, enter, rings.filter((r) => r !== own && r !== other)), ...(other ? along(other, enter, b).slice(1) : [])]
}

/** Where a stream runs: down the roof and the wall below it, over the ground round the house, and up to what it feeds. */
export function wayOf(home: Home, roofList: Roof[], { from, to, toKind }: Pick<Stream, 'from' | 'to' | 'toKind'>): Spot[] {
  // Up to the panels it goes as it would come down from them.
  if (to.levelId.startsWith('roof:') && !from.levelId.startsWith('roof:')) return wayOf(home, roofList, { from: to, to: from, toKind }).reverse()
  // Between two things on one floor it stays on that floor.
  const level = home.levels.find((l) => l.id === from.levelId && l.id === to.levelId) ?? home.levels.find((l) => l.elevation >= 0) ?? home.levels[0]!
  const houses = footprints(level).map((f) => offsetPolygon(f, Math.max(0.1, ...houseWalls(level.walls).map((w) => w.thickness)) / 2))
  const flat = (s: Spot): Pt => ({ x: s.x, y: s.z }), inside = (p: Pt) => houses.some((h) => pointInPolygon(p, h))
  const lying = (p: Pt): Spot => ({ levelId: (inside(p) ? '' : 'yard:') + level.id, x: p.x, z: p.y, h: LIE })
  const out: Spot[] = [from], roof = from.levelId.startsWith('roof:') ? roofList[+from.levelId.slice(5)] : undefined, goal = flat(to)
  let foot = flat(from)
  if (roof) {
    const s = roof.shape, top = foot, hang = (p: Pt, h: number): Spot => ({ levelId: from.levelId, x: p.x, z: p.y, h })
    const walls = offsetPolygon(roof.item ? itemRect(roof.item) : s.type === 'flat' ? s.polygon : [[-1, -1], [1, -1], [1, 1], [-1, 1]].map(([u, v]) => ({ x: s.c.x + (s.dir.x * u! * s.len - s.dir.y * v! * s.span) / 2, y: s.c.y + (s.dir.y * u! * s.len + s.dir.x * v! * s.span) / 2 })), SKIN)
    // Down a post of a gazebo, or down the nearest wall that has the ground below it and not the roof of an annex.
    const toHouse = (p: Pt) => Math.min(...houses.map((h) => dist(p, besides(p, h)[0]!)))
    const sides = roof.item ? [...walls].sort((p, q) => toHouse(p) - toHouse(q)) : besides(top, walls), wall = sides.find((p) => !inside(p)) ?? sides[0]!
    // Beside the windows and doors it would cross.
    const holes = home.levels.flatMap((l) => l.openings.flatMap((o) => { const w = l.walls.find((x) => x.id === o.wallId); return w ? [{ o, w }] : [] }))
    const free = (p: Pt) => !inside(p) && holes.every(({ o, w }) => { const at = projectOnWall(w, p); return at.distance > 0.5 || Math.abs(at.offset - o.offset) > o.width / 2 + 0.2 })
    // From under the edge of the roof it goes on outwards as well.
    const l = (dist(top, wall) || 1) * (pointInPolygon(top, walls) ? 1 : -1), down = { x: (wall.x - top.x) / l, y: (wall.y - top.y) / l }, beside = (p: Pt, k: number): Pt => ({ x: p.x - down.y * k, y: p.y + down.x * k })
    const shift = roof.item ? 0 : Array.from({ length: 31 }, (_, i) => (i % 2 ? 1 : -1) * Math.ceil(i / 2) * 0.2).find((k) => dist(besides(beside(wall, k), walls)[0]!, beside(wall, k)) < 0.01 && free(beside(wall, k))) ?? 0
    const start = beside(top, shift), beyond = (k: number) => ({ x: foot.x + down.x * k, y: foot.y + down.y * k })
    foot = beside(wall, shift)
    let eave = 0
    // No roof reaches further over its wall; and a source right on the wall has no way down to follow.
    while (eave < 2 && roofSurface(roof, beyond(eave))) eave += 0.05
    const edge = beyond(eave && eave + 0.1), rim = roof.item || s.type === 'gable' ? (roofSurface(roof, beyond(eave - 0.05))?.y ?? roof.base) : roofTop(roof)
    // Over the ridge when the only free side is behind it.
    const ridge = Array.from({ length: 19 }, (_, i) => lerp(start, foot, (i + 1) / 20)).map((p) => ({ p, y: roofSurface(roof, p)?.y ?? 0 })).reduce((m, x) => (x.y > m.y ? x : m))
    out.push(hang(start, from.h), ...(ridge.y > from.h ? [hang(ridge.p, ridge.y + LIE)] : []), hang(edge, rim + LIE), hang(edge, rim - 0.3), hang(foot, rim - 0.36))
  }
  out.push(lying(foot))
  // The house it comes from and the one it goes to need not be the same.
  const within = (p: Pt) => houses.find((h) => pointInPolygon(p, h)), leaves = within(foot), enters = within(goal), beside = (p: Pt, h: Pt[]) => besides(p, offsetPolygon(h, ASIDE - 0.01))[0]!
  if (!enters || (enters !== leaves && !(toKind === 'house' && pointInPolygon(foot, offsetPolygon(enters, ASIDE))))) {
    // Into the house where it is nearest; to anything else as close to it as the outside goes.
    const start = leaves ? beside(foot, leaves) : foot
    out.push(...round(start, enters ? beside(toKind === 'house' ? start : goal, enters) : goal, houses).map(lying))
  }
  out.push(lying(goal), to)
  return out
}

export const CAR = { w: 1.85, d: 4.5, h: 1.5 }
/** A car may stand on these, or beneath them. */
const FLAT = new Set(['rug', 'terrace', 'canopy'])
export interface Parked { id: Id; levelId: string; /** The car on the plan it stands for. */ item: boolean; x: number; z: number; rot: number; w: number; d: number; from: Spot; /** Where the cable goes in, and how high. */ port: Pt; on: boolean }

/** No cable goes through a wall. */
const reaches = (level: Level, from: Pt, to: Pt) => !level.walls.some((w) => { const hit = segmentHit(from, to, w.a, w.b); return !!hit && hit.t > 1e-6 && hit.t < 1 && hit.u >= 0 && hit.u <= 1 })

/** Where a cable can go in: a flap is on either side of a car, or in its nose. */
const portsOf = (i: Pick<Item, 'x' | 'y' | 'rot' | 'w' | 'd'>) => {
  const look = heading(i.rot), side = { x: look.y, y: -look.x }
  return [[i.w / 2, -i.d * 0.3], [-i.w / 2, -i.d * 0.3], [0, i.d / 2]].map(([x, y]): Pt => ({ x: i.x + side.x * x! + look.x * y!, y: i.y + side.y * x! + look.y * y! }))
}
/** The nearest one that the cable gets to. */
const portFor = (level: Level, pose: Pt, i: Parameters<typeof portsOf>[0]) => portsOf(i).filter((q) => reaches(level, pose, q)).sort((a, b) => dist(a, pose) - dist(b, pose))[0]
/** To one side and the other in turn, ever farther. */
const sideways = (most: number) => Array.from({ length: 2 * Math.round(most / 0.3) + 1 }, (_, i) => (i % 2 ? 1 : -1) * Math.ceil(i / 2) * 0.3)

/** What stays free round a car: more than half a post. */
const GAP = Math.max(0.1, POST / 2)
/** A place for the car beside its charger: along the wall or nose first, where neither walls nor things are in the way. */
export function parkAt(level: Level, p: Placement): Pick<Item, 'x' | 'y' | 'rot'> | null {
  const pose = placementPose(level, p)
  if (!pose) return null
  const rooms = contoursOf(level), here = roomOf(level, rooms, p)
  // Under a roof on posts there is room between them.
  const posts = level.items.flatMap((o) => { if (o.kind !== 'canopy') return []; const { held } = shelterOf(level, o); return postSpots(o.w, o.d).filter((_, i) => held[i] !== '1').map((q) => toPlan(o, q)) })
  const free = (i: Pick<Item, 'x' | 'y' | 'rot'>) => {
    // The cable of one in the yard does not go through the wall.
    if (contourAt(rooms, i)?.id !== here || !portFor(level, pose, { ...i, ...CAR })) return false
    const box = itemRect({ ...i, ...CAR }, GAP)
    const meets = (c: Pt, d: Pt, all = box) => pointInPolygon(c, all) || pointInPolygon(d, all) || all.some((a, k) => { const hit = segmentHit(a, all[(k + 1) % 4]!, c, d); return !!hit && hit.t >= 0 && hit.t <= 1 && hit.u >= 0 && hit.u <= 1 })
    // Of a wall there is only the line along its middle.
    if (level.walls.some((w) => meets(w.a, w.b, itemRect({ ...i, ...CAR }, Math.max(GAP, w.thickness / 2 + 0.02)))) || posts.some((q) => pointInPolygon(q, box))) return false
    return !level.items.some((o) => { const r = itemRect(o); return !FLAT.has(o.kind) && o.kind !== 'ev_charger' && (r.some((c, k) => meets(c, r[(k + 1) % 4]!)) || pointInPolygon(box[0]!, r)) })
  }
  const ways = p.anchor.type === 'wall' ? [pose.rot] : [0, 90, 180, 270].map((a) => pose.rot + a)
  const all = ways.flatMap((rot) => {
    const f = heading(rot), r = { x: f.y, y: -f.x }, at = (out: number, along: number, turn: number) => ({ x: pose.x + f.x * out + r.x * along, y: pose.y + f.y * out + r.y * along, rot: (rot + turn + 360) % 360 })
    return [...sideways(2.4).map((k) => at(0.55 + CAR.w / 2, k, 90)), ...[0.6, 0.3].flatMap((gap) => sideways(1.5).map((k) => at(gap + CAR.d / 2, k, 180)))]
  })
  return all.find(free) ?? null
}

/** Every charger with the car it charges: one drawn on the plan nearby, or one that comes while it charges. */
export function parked(home: Home, devices: Record<Id, Device>, roofList: Roof[]): Parked[] {
  return home.levels.flatMap((level, index) => { const guests: Item[] = [], taken = new Set<Id>(); return level.placements.flatMap((p) => {
    const from = p.kind === 'ev_charger' ? spotOf(level, index, p, roofList) : null, pose = from && placementPose(level, p)
    if (!from || !pose || from.levelId.startsWith('roof:')) return []
    const here = roomOf(level, contoursOf(level), p)
    const own = level.items.filter((i) => i.kind === 'car' && !taken.has(i.id) && contourAt(contoursOf(level), i)?.id === here && !!portFor(level, pose, i) && Math.hypot(i.x - pose.x, i.y - pose.y) < 6).sort((a, b) => Math.hypot(a.x - pose.x, a.y - pose.y) - Math.hypot(b.x - pose.x, b.y - pose.y))[0]
    // What is no furniture on the plan takes its place all the same: a washing machine in the garage.
    const bodies = () => [...standsOf(level)].flatMap(([id, s]): Item[] => (s.item || s.wall || s.lifted || level.placements.find((x) => x.id === id)?.kind === 'ev_charger' ? [] : [{ ...s.size, id, kind: 'cabinet', x: s.x, y: s.z, rot: s.rot }]))
    const at = own ?? parkAt({ ...level, items: [...standingOn(home, index, roofList), ...guests, ...bodies()] }, p)
    if (!at) return []
    const device = devices[p.deviceId ?? ''], on = !!device && charging(device)
    // Nobody else charges this one.
    if (on) own ? taken.add(own.id) : guests.push({ ...at, ...CAR, id: p.id, kind: 'car' })
    const { w, d } = own ?? CAR, port = portFor(level, pose, { ...at, w, d })!
    return [{ id: p.id, levelId: (itemOutdoors(level, at) ? 'yard:' : '') + level.id, item: !!own, x: at.x, z: at.y, rot: at.rot, w, d, from, port, on }]
  }) })
}
