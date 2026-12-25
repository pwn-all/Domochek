// What belongs to the yard and not to a floor, and how much ground it takes.
import { contourAt, contoursOf, heading, houseWalls, placementPose, roomOf, visibility } from '../lib/geometry'
import type { Spot } from '../lib/catalog'
import type { Home, Item, Level, Placement, Pt } from '../lib/types'

/** It hangs on a fence, so it stays with the grounds whatever the house does. */
export const onFence = (level: Pick<Level, 'walls'>, p: Placement) => { const a = p.anchor; return a.type === 'wall' && !!level.walls.find((w) => w.id === a.wallId)?.fence }
/** In the yard or on the outside of the house. What guards a door or a window belongs to its floor, whichever face it is on. */
export const isOutdoors = (level: Level, p: Placement) => onFence(level, p) ||
  !(p.anchor.type === 'wall' && (p.kind === 'contact' || p.kind === 'lock')) && contoursOf(level).length > 0 && !roomOf(level, contoursOf(level), p)
/** What a dot has been put on. */
export function spotOf(level: Level, p: Placement): Spot {
  if (onFence(level, p)) return 'fence'
  if (p.anchor.type === 'point' && p.anchor.on) return 'roof'
  const wall = p.anchor.type === 'wall'
  return isOutdoors(level, p) ? (wall ? 'facade' : 'ground') : wall ? 'wall' : 'floor'
}
export const itemOutdoors = (level: Level, i: Pick<Item, 'x' | 'y'>) => contoursOf(level).length > 0 && !contourAt(contoursOf(level), i)

/** The ground a camera watches; null for anything else. */
export function zoneOf(level: Level, p: Placement): Pt[] | null {
  const pose = p.kind === 'camera' ? placementPose(level, p) : null
  if (!pose) return null
  const cam = p.camera ?? { fov: 90, range: 8, tiltDeg: 15 }
  // From a roof or an upper facade no wall is in the way, and what it sees is the ground.
  return visibility(level.elevation > 0 && isOutdoors(level, p) ? { ...level, walls: [] } : level, pose, pose.rot, cam.fov, cam.range)
}

/** Metres of yard round the walls, round what stands further out, and the most it grows: one stray tap must not shrink the house to a dot. */
const AROUND = 3, BESIDE = 1, REACH = 15, FENCED = 60

export interface Lot { x0: number; y0: number; x1: number; y1: number }
/** The yard: some ground round the house, and more where something was put outside. An apartment has none. */
export function lotOf(home: Home): Lot | null {
  const ends = home.levels.flatMap((l) => houseWalls(l.walls).flatMap((w) => [w.a, w.b])), fences = home.levels.flatMap((l) => l.walls.filter((w) => w.fence).flatMap((w) => [w.a, w.b]))
  if (home.kind !== 'house' || !ends.length) return null
  const things = home.levels.flatMap((l) => [
    ...l.items.filter((i) => itemOutdoors(l, i)).map((i) => ({ x: i.x, y: i.y, r: Math.max(i.w, i.d) / 2 + BESIDE })),
    ...l.placements.filter((p) => isOutdoors(l, p)).flatMap((p) => {
      const at = placementPose(l, p)
      if (!at) return []
      // What a camera watches is yard too, unless a fence says where that ends.
      const seen = p.kind === 'camera' && p.camera && !fences.length ? [-0.5, 0, 0.5].map((k) => heading(at.rot + k * p.camera!.fov)).map((h) => ({ x: at.x + h.x * p.camera!.range, y: at.y + h.y * p.camera!.range, r: 0 })) : []
      return [{ x: at.x, y: at.y, r: BESIDE }, ...seen]
    }),
  ])
  const side = (axis: 'x' | 'y', sign: 1 | -1) => {
    const wall = Math.max(...ends.map((p) => p[axis] * sign))
    // A fence says where the grounds end, so they are shown whole.
    return Math.max(Math.min(wall + REACH, Math.max(wall + AROUND, ...things.map((t) => t[axis] * sign + t.r))), Math.min(wall + FENCED, ...(fences.length ? [Math.max(...fences.map((p) => p[axis] * sign + 0.6))] : [-Infinity]))) * sign
  }
  return { x0: side('x', -1), y0: side('y', -1), x1: side('x', 1), y1: side('y', 1) }
}

/** A tap near the horizon is hundreds of metres away: nothing lands further out than one more strip of yard. */
export function nearHome(home: Home, p: Pt): Pt {
  const lot = lotOf(home), within = (v: number, from: number, to: number) => Math.min(to + AROUND, Math.max(from - AROUND, v))
  return lot ? { x: within(p.x, lot.x0, lot.x1), y: within(p.y, lot.y0, lot.y1) } : p
}

/** Metres a mower goes to each side of its dock: enough to see it at work. */
const LAWN = 6
/** The part of the yard a mower at `dock` looks after; null when there is no yard, or it stands outside it. */
export function lawnAt(home: Home, dock: Pt): Pt[] | null {
  const lot = lotOf(home)
  if (!lot || dock.x < lot.x0 || dock.x > lot.x1 || dock.y < lot.y0 || dock.y > lot.y1) return null
  const x0 = Math.max(lot.x0, dock.x - LAWN), x1 = Math.min(lot.x1, dock.x + LAWN), y0 = Math.max(lot.y0, dock.y - LAWN), y1 = Math.min(lot.y1, dock.y + LAWN)
  return [{ x: x0, y: y0 }, { x: x1, y: y0 }, { x: x1, y: y1 }, { x: x0, y: y1 }]
}
