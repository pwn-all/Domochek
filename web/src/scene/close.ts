// Looking at one thing or one room from near by: where the camera goes, and which walls make way for it.
import * as THREE from 'three'
import type { Pt } from '../lib/types'

/** Metres over which a wall steps down, and what is left of it: enough to see where it stands. */
export const STEP = 0.25, CURB = 0.15
/** No wall is lowered. x, y: the way to the camera on the ground; z: how far along it walls begin to go down; w: what is left of them. */
export const NEVER = new THREE.Vector4(0, 0, 1e6, 0)

const along = (p: Pt, way: Pt) => p.x * way.x + p.y * way.y
/** How far a place lies on the camera's side of what is looked at; below 0 it is behind it. */
export const before = (near: THREE.Vector4, p: Pt) => along(p, { x: near.x, y: near.y }) - near.z
/** Height at which a wall ends at a place. The shader in materials.ts does the same for every pixel. */
export const topAt = (near: THREE.Vector4, top: number, p: Pt) => top + (Math.min(top, near.w) - top) * THREE.MathUtils.smoothstep(before(near, p), 0, STEP)

/** What is looked at: its middle on the plan, half its size there, and whether a wall holds it. That wall stays, or it would hang in the air. */
export interface Thing { at: Pt; half: Pt; wall: boolean }
/** Where walls begin to go down, seen along `way`: in the middle of the room, but never before the thing itself. */
export function lowerFrom(way: Pt, thing: Thing | null, room: Pt | null): number {
  const reach = thing ? along(thing.at, way) + (thing.wall ? 0.35 : Math.abs(way.x) * thing.half.x + Math.abs(way.y) * thing.half.y - 0.05) : -Infinity
  return Math.max(reach, room ? along(room, way) + 0.05 : -Infinity)
}

export interface Way { azimuth: number; polar: number }
/** From the front if one can see it from there; otherwise further round, or further up. `blocked` weighs what is in the way: 1 for a part of the thing that is hidden. `now` is where the camera is. */
export function wayTo(front: number, now: number, polar: number, wall: boolean, blocked: (w: Way) => number): Way {
  // A thing that stands free shows more from a corner: of the two, the one the camera is on.
  const side = Math.sin(now - front) < 0 ? -1 : 1, best = wall ? 0 : 0.45
  let found: Way | null = null, least = Infinity
  for (const turn of wall ? [0, 0.5, -0.5, 1, -1, 1.35, -1.35] : [0.45, -0.45, 0, 0.9, -0.9, 1.5, -1.5, 2.3, -2.3, Math.PI])
    for (const up of [0, 0.2, 0.4, 0.6, 0.8]) {
      const way = { azimuth: front + turn * side, polar: Math.max(0.35, polar - up) }, cost = Math.abs(turn - best) * 0.15 + up * 0.35
      const n = cost < least ? cost + blocked(way) : Infinity
      if (n < least) (found = way), (least = n)
    }
  return found!
}

/** Angle from straight above: a small thing on a wall is looked in the face, a flat one from higher up. */
export const tiltFor = (size: THREE.Vector3, wall: boolean) => (wall ? 1.3 : size.y < 0.25 * Math.max(size.x, size.z) ? 0.85 : 1.12)
/** Radius of what is kept in sight: the thing with some room around it, never closer than one can make out where it is. */
export const reachFor = (size: THREE.Vector3, indoors: boolean) => Math.max(indoors ? 1.25 : 1.5, (size.length() / 2) * 1.25 + 0.4)
