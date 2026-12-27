// Gazebos and canopies: a roof of their own, on wooden posts or on walls that close no room.
import { catalogEntry } from '../lib/catalog'
import { contourAt, deg, distToSegment, footprints, houseWalls, lerp, pointInPolygon, rad, wallDir, wallNormal } from '../lib/geometry'
import type { Id, Item, Level, Pt, Wall } from '../lib/types'
import { contoursOf } from './scales'

export const isShelter = (kind: string) => kind === 'gazebo' || kind === 'canopy'

export const POST = 0.12
const SPAN = 3.4
/** Posts round the edge in the item's own frame: at the corners, and between them where the way is long. */
export function postSpots(w: number, d: number): Pt[] {
  const x = w / 2 - POST / 2, y = d / 2 - POST / 2, nx = Math.ceil(w / SPAN) || 1, ny = Math.ceil(d / SPAN) || 1
  const along = (half: number, n: number) => Array.from({ length: n + 1 }, (_, i) => -half + (2 * half * i) / n)
  return [...along(x, nx).flatMap((u) => [{ x: u, y: -y }, { x: u, y }]), ...along(y, ny).slice(1, -1).flatMap((v) => [{ x: -x, y: v }, { x, y: v }])]
}
type Pose = Pick<Item, 'x' | 'y' | 'rot'>
export const toPlan = (i: Pose, p: Pt): Pt => { const c = Math.cos(rad(i.rot)), s = Math.sin(rad(i.rot)); return { x: i.x + p.x * c - p.y * s, y: i.y + p.x * s + p.y * c } }
const toItem = (i: Pose, p: Pt): Pt => { const c = Math.cos(rad(i.rot)), s = Math.sin(rad(i.rot)), v = { x: p.x - i.x, y: p.y - i.y }; return { x: v.x * c + v.y * s, y: v.y * c - v.x * s } }

/** The walls of the house that close no room: three sides of a gazebo, a screen in the yard. */
export function looseWalls(level: Level): Wall[] {
  const list = contoursOf(level)
  return houseWalls(level.walls).filter((w) => {
    const c = lerp(w.a, w.b, 0.5), n = wallNormal(w), k = w.thickness / 2 + 0.1
    return [k, -k].every((k) => !contourAt(list, { x: c.x + n.x * k, y: c.y + n.y * k }))
  })
}

export interface Shelter {
  /** What carries the roof ends this high above the level's floor. */
  height: number
  /** It lies on walls that stand by themselves, so it is as high as they are. */
  onWalls: boolean
  /** One digit for each of `postSpots`: 1 where a wall stands and no post is needed. */
  held: string
}
export function shelterOf(level: Level, item: Item): Shelter {
  const spots = postSpots(item.w, item.d).map((p) => toPlan(item, p))
  const over = (walls: Wall[]) => spots.map((p) => Number(walls.some((w) => distToSegment(p, w.a, w.b) < w.thickness / 2 + 0.2)))
  const onWalls = over(looseWalls(level)).filter(Boolean).length > 1
  return { onWalls, height: onWalls ? level.height : item.h, held: over(houseWalls(level.walls)).join('') }
}

/** A roof over a wall that stands by itself and the ones it is joined to. Null when it is covered already, part of the house or under the ground. */
export function coverWalls(level: Level, wallId: Id): Omit<Item, 'id'> | null {
  const loose = looseWalls(level), first = loose.find((w) => w.id === wallId)
  if (!first || level.elevation < 0) return null
  const run = new Set([first])
  for (const w of run) for (const o of loose) if ([o.a, o.b].some((p) => distToSegment(p, w.a, w.b) < 0.2) || [w.a, w.b].some((p) => distToSegment(p, o.a, o.b) < 0.2)) run.add(o)
  const d = wallDir(first), n = wallNormal(first), ends = [...run].flatMap((w) => [w.a, w.b])
  const us = ends.map((p) => p.x * d.x + p.y * d.y), vs = ends.map((p) => p.x * n.x + p.y * n.y)
  const u0 = Math.min(...us), u1 = Math.max(...us), v0 = Math.min(...vs)
  // One wall alone gets a lean-to.
  const v1 = Math.max(...vs) - v0 < 0.5 ? v0 + 2.5 : Math.max(...vs), u = (u0 + u1) / 2, v = (v0 + v1) / 2
  const cm = (x: number) => Math.round(x * 100) / 100
  const at = { x: cm(u * d.x + v * n.x), y: cm(u * d.y + v * n.y) }
  if (u1 - u0 < 0.5 || level.items.some((i) => isShelter(i.kind) && under(i, at))) return null
  return { kind: 'canopy', ...at, w: cm(u1 - u0), d: cm(v1 - v0), h: catalogEntry('canopy')!.h, rot: Math.round(deg(Math.atan2(d.y, d.x)) + 360) % 180 }
}

/** How far the eaves of any roof reach over what carries it. */
export const OVERHANG = 0.45
export const eavesOf = (kind: string) => (kind === 'canopy' ? 0.25 : OVERHANG)
/** Beneath its roof, eaves included. */
export const under = (i: Item, p: Pt) => { const q = toItem(i, p), over = eavesOf(i.kind); return Math.abs(q.x) < i.w / 2 + over && Math.abs(q.y) < i.d / 2 + over }

/** Whether what lies there is on its roof. Where only the eaves reach over the house, it lies on that. */
export const bears = (level: Level, i: Item, p: Pt) => { const q = toItem(i, p); return under(i, p) && ((Math.abs(q.x) <= i.w / 2 && Math.abs(q.y) <= i.d / 2) || !footprints(level).some((f) => pointInPolygon(p, f))) }

/** Whatever lies on the roof of a shelter goes where the shelter goes. */
export function carry(level: Level, from: Item, to: Item): Level {
  if (!isShelter(from.kind) || (from.x === to.x && from.y === to.y && from.rot === to.rot)) return level
  const moved = (p: Pt) => { const at = toPlan(to, toItem(from, p)); return { x: at.x, y: at.y } }, turn = to.rot - from.rot + 360
  return {
    ...level,
    items: level.items.map((i) => (i.mount === 'roof' && bears(level, from, i) ? { ...i, ...moved(i), rot: (i.rot + turn) % 360 } : i)),
    placements: level.placements.map((p) => (p.anchor.type === 'point' && p.anchor.on && bears(level, from, p.anchor) ? { ...p, anchor: { ...p.anchor, ...moved(p.anchor) }, ...(p.kind === 'camera' && { rot: (p.rot + turn) % 360 }) } : p)),
  }
}
