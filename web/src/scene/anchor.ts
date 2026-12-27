// From a point under the pointer to a model position: wall anchors, floor anchors, snapping of furniture.
import { deg, distToSegment, houseWalls, offSides, projectOnWall, reachOf, wallLength, wallNormal, pointOnWall } from '../lib/geometry'
import { FREE, kindOf } from '../lib/catalog'
import type { DeviceKind, Item, Level, Placement, Pt, Wall } from '../lib/types'
import { contoursOf, formatLength, roomOf, t } from './scales'

export const snap = (v: number) => Math.round(v * 20) / 20
/** The foot of a small lamp is this far below its light. */
export const LAMP_FOOT = 0.34
type WallAnchor = Extract<Placement['anchor'], { type: 'wall' }>

/** Anchor on the wall face that was hit at `p`; `facing` is where that face looks on the plan. Null when no wall of the level is there. */
export function faceAnchor(level: Pick<Level, 'walls'>, p: Pt, height: number, facing: Pt): WallAnchor | null {
  let best: WallAnchor | null = null, least = 0.4
  for (const w of level.walls) {
    const at = projectOnWall(w, p), n = wallNormal(w), towards = facing.x * n.x + facing.y * n.y
    // In a corner both walls are near; the one that looks the same way is meant.
    const miss = Math.max(0, at.distance - w.thickness / 2) + 0.3 * (1 - Math.abs(towards))
    if (miss < least) (least = miss), (best = { type: 'wall', wallId: w.id, offset: snap(at.offset), height: Math.max(0.05, reachOf(w, snap(height))), side: Math.abs(towards) < 0.5 ? at.side : towards > 0 ? 1 : -1 })
  }
  return best
}

/** `at` is the surface somebody tapped; this is where a device of `kind` goes there. `cut`: the walls were cut open, so the height of the tap says nothing. */
export function adaptAnchor(level: Pick<Level, 'walls'>, at: Placement['anchor'], kind: DeviceKind, cut: boolean): Placement['anchor'] {
  const { mount, height } = kindOf(kind)
  if (kind === 'other') return at
  if (at.type === 'wall') return cut ? { ...at, height: reachOf(level.walls.find((w) => w.id === at.wallId), height) } : at
  // A deck is as good as the ground.
  if (at.on || at.height > 0.2) return kind === 'light' && !at.on ? { ...at, height: Math.round((at.height + LAMP_FOOT) * 100) / 100 } : at
  // Panels put on the ground stay there; only their inverter belongs on a wall.
  const near = mount === 'wall' && kind !== 'solar' ? wallAnchor(cut ? { walls: houseWalls(level.walls) } : level, at, height) : null
  return near && isAt(level, near, at) ? near : { ...at, height }
}
/** Whether a place is so near to a wall that the wall is meant. */
const isAt = (level: Pick<Level, 'walls'>, a: WallAnchor, p: Pt) => { const w = level.walls.find((w) => w.id === a.wallId)!; return distToSegment(p, w.a, w.b) < 0.8 }

/** Says where an anchor is: the room, the outside of a wall, the roof or the grounds. */
export function placeName(level: Level, anchor: Placement['anchor']): string {
  if (anchor.type === 'point' && anchor.on) return t('onRoof')
  if (anchor.type === 'wall' && level.walls.find((w) => w.id === anchor.wallId)?.fence) return `${t('fence')} · ${formatLength(anchor.height)}`
  const list = contoursOf(level), id = roomOf(level, list, { id: '', deviceId: null, kind: 'other', rot: 0, anchor })
  if (!id) return anchor.type === 'wall' ? `${t('outerWall')} · ${formatLength(anchor.height)}` : t('grounds')
  const room = list.find((c) => c.id === id)?.label?.name
  return [room, anchor.type === 'wall' ? t('innerWall') : anchor.height > 0.1 ? formatLength(anchor.height) : t('floor')].filter(Boolean).join(' · ')
}

/** Anchor on the face of the wall nearest to `p`, on the side `p` is on. Null on a level without walls. */
export function wallAnchor(level: Pick<Level, 'walls'>, p: Pt, height: number): WallAnchor | null {
  let best: WallAnchor | null = null, bestD = Infinity
  for (const w of level.walls) {
    if (wallLength(w) < 0.05) continue
    const hit = projectOnWall(w, p)
    if (hit.distance < bestD) (bestD = hit.distance), (best = { type: 'wall', wallId: w.id, offset: snap(hit.offset), height: reachOf(w, height), side: hit.side })
  }
  return best
}

/** Where a device dragged through an opened level goes for a pointer position `p` on the plan. What hung on a wall or a fence `before` stays on one, what stood free goes on a wall when it is brought to one, and panels do not. */
export function deviceAnchor(level: Pick<Level, 'walls'>, kind: DeviceKind, p: Pt, height = kindOf(kind).height, before?: Placement['anchor']): Placement['anchor'] {
  const hung = before?.type === 'wall', fenced = hung && level.walls.some((w) => w.id === before.wallId && w.fence)
  const onWall = hung || (kindOf(kind).mount === 'wall' && !(before && kind === 'solar')) ? wallAnchor(fenced ? level : { walls: houseWalls(level.walls) }, p, height) : null
  if (onWall && (!before || hung || isAt(level, onWall, p))) return onWall
  return { type: 'point', x: snap(p.x), y: snap(p.y), height }
}

/** Position for an item whose centre is dragged to `to`: on a 5 cm grid, with its back against a near wall if it has one. */
export function snapItem(level: Pick<Level, 'walls'>, item: Pick<Item, 'kind' | 'w' | 'd' | 'rot'>, to: Pt): { x: number; y: number; rot: number } {
  let best: { x: number; y: number; rot: number } | null = null, bestGap = 0.3, behind: Wall | undefined
  if (!FREE.has(item.kind))
    for (const w of level.walls) {
      const gap = distToSegment(to, w.a, w.b) - w.thickness / 2 - item.d / 2
      if (gap >= bestGap) continue
      const hit = projectOnWall(w, to)
      // Past the end of the wall there is no face to stand against.
      if (hit.offset <= 0 || hit.offset >= wallLength(w)) continue
      const n = wallNormal(w), c = pointOnWall(w, snap(hit.offset)), k = (w.thickness / 2 + item.d / 2) * hit.side
      bestGap = gap
      behind = w
      best = { x: c.x + n.x * k, y: c.y + n.y * k, rot: Math.round(deg(Math.atan2(-n.x * hit.side, n.y * hit.side)) + 360) % 360 }
    }
  if (!best) return { x: snap(to.x), y: snap(to.y), rot: item.rot }
  return { ...best, ...offSides(level.walls, behind!, best, item.w, item.d, to) }
}
