// One thing of the house as the camera sees it: where it is, which way it faces, and what belongs to its room.
import { contourAt, contoursOf, placementPose, roomOf, type Contour } from '../lib/geometry'
import type { Home, Id, Pt } from '../lib/types'
import type { HouseSceneProps } from './api'
import { itemPose } from './pose'
import { isShelter } from './shelter'
import { roofs, settleOnRoofs, spotOf } from './roof'
import { isOutdoors, itemOutdoors, zoneOf } from './yard'

/** `spot` and `rot` say where it is when it has no body of its own. */
export interface Look { id: Id; spot: { x: number; y: number; z: number }; rot: number; /** It hangs on a wall. */ wall: boolean; /** Level it is on when it is indoors. */ levelId: Id | null; rooms: Contour[]; room: Id | null; /** What a camera watches. It belongs in the picture. */ zone?: Pt[] | null }

/** Null for a room, and when the thing has gone. */
export function lookAt(plan: Home, thing: HouseSceneProps['selected']): Look | null {
  const roofList = roofs(plan), home = settleOnRoofs(plan, roofList)
  for (const [i, l] of home.levels.entries()) {
    const rooms = contoursOf(l), p = thing?.type === 'placement' && l.placements.find((p) => p.id === thing.id), item = thing?.type === 'item' && l.items.find((x) => x.id === thing.id)
    if (item) {
      // A canopy or a gazebo loses its roof when its level is opened.
      const out = itemOutdoors(l, item) || isShelter(item.kind) || itemPose(item, roofList).roof
      return { id: item.id, spot: { x: item.x, y: l.elevation + item.h / 2, z: item.y }, rot: item.rot, wall: false, levelId: out ? null : l.id, rooms, room: out ? null : (contourAt(rooms, item)?.id ?? null) }
    }
    const pose = p && placementPose(l, p), at = p && spotOf(l, i, p, roofList, home.northDeg)
    if (!p || !pose || !at) continue
    const out = isOutdoors(l, p)
    return { id: p.id, spot: { x: at.x, y: at.h + (at.levelId.startsWith('roof:') ? 0 : l.elevation), z: at.z }, rot: pose.rot, wall: p.anchor.type === 'wall', levelId: out ? null : l.id, rooms, room: out ? null : (roomOf(l, rooms, p) ?? null), zone: zoneOf(l, p) }
  }
  return null
}
