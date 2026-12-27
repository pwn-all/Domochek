// Where an item stands: on its level's floor, on a roof following the pitch, or on a tilted stand.
import * as THREE from 'three'
import { covers, heading, rad, type Floor } from '../lib/geometry'
import type { Home, Item, Level, Pt } from '../lib/types'
import { Builder, PAL } from './build'
import { arrayOf, layOn, roofSurface, type Roof } from './roof'

const Y = new THREE.Vector3(0, 1, 0), X = new THREE.Vector3(1, 0, 0)
/** Air under the lower edge of a stand, on the ground and on a flat roof, and how steep one is on a flat roof. */
const CLEAR = 0.45, LOW = 0.12, SHALLOW = 12

export interface ItemPose {
  position: THREE.Vector3
  quaternion: THREE.Quaternion
  /** Set for panels lying on a roof: `position.y` is then absolute instead of above the level's floor. */
  roof: Roof | null
  /** Tilt of a stand in radians; 0 for everything else. */
  rack: number
  /** How high the middle of that stand is above what it stands on. */
  lift: number
}

/** Plan corners of an item's footprint. */
export function itemRect(i: Pick<Item, 'x' | 'y' | 'w' | 'd' | 'rot'>, grow = 0): Pt[] {
  const f = heading(i.rot), r = { x: f.y, y: -f.x }
  return [[-1, -1], [1, -1], [1, 1], [-1, 1]].map(([sx, sy]) => ({
    x: i.x + r.x * sx! * (i.w / 2 + grow) + f.x * sy! * (i.d / 2 + grow),
    y: i.y + r.y * sx! * (i.w / 2 + grow) + f.y * sy! * (i.d / 2 + grow),
  }))
}

/** What the stairs of the level below cut out of a floor. Where they do not lie in it as a whole, it stays closed. */
export const wells = (below: Level | undefined, floor: Floor): Pt[][] =>
  (below?.items ?? []).filter((i) => i.kind === 'stairs').map((i) => itemRect(i, -0.02)).filter((h) => h.every((p) => covers(floor, p)))

/** What stands on the floors and on the ground of a level, the panels of its solar devices with it. Those up on a roof are in nobody's way. */
export const standingOn = (home: Home, index: number, roofList: Roof[]): Item[] => {
  const level = home.levels[index]!
  return [...level.items, ...level.placements.flatMap((p) => arrayOf(level, index, p, roofList, home.northDeg) ?? [])].filter((i) => !itemPose(i, roofList).roof)
}

export function itemPose(item: Item, roofList: Roof[]): ItemPose {
  const yaw = new THREE.Quaternion().setFromAxisAngle(Y, -rad(item.rot))
  if (item.kind !== 'solar') return { position: new THREE.Vector3(item.x, 0, item.y), quaternion: yaw, roof: null, rack: 0, lift: 0 }
  const stand = (x: number, y: number, z: number, tilt: number, clear: number, roof: Roof | null): ItemPose => {
    const lift = clear + (item.d / 2) * Math.sin(tilt)
    return { position: new THREE.Vector3(x, y + lift, z), quaternion: yaw.multiply(new THREE.Quaternion().setFromAxisAngle(X, tilt)), roof, rack: tilt, lift }
  }
  const roof = item.mount === 'ground' ? undefined : roofList.find((r) => roofSurface(r, item))
  if (!roof) return stand(item.x, 0, item.y, rad(item.energy?.tiltDeg ?? 30), CLEAR, null)
  const at = layOn(roof, item), s = roofSurface(roof, at)!
  if (roof.shape.type === 'flat') return stand(at.x, s.y, at.y, rad(Math.min(SHALLOW, item.energy?.tiltDeg ?? SHALLOW)), LOW, roof)
  const slope = new THREE.Quaternion().setFromAxisAngle(new THREE.Vector3(s.dir.x, 0, s.dir.y), s.tilt)
  return { position: new THREE.Vector3(at.x, s.y, at.y), quaternion: slope.multiply(yaw), roof, rack: 0, lift: 0 }
}

/** The stand under tilted panels, in the panels' own frame: upright posts on rails, with a strut behind each pair. */
export function rackGeometry(w: number, d: number, tilt: number, lift: number): THREE.BufferGeometry {
  const b = new Builder(), run = Math.cos(tilt), rise = Math.sin(tilt), reach = d / 2 - 0.12, n = Math.max(2, Math.round(w / 1.8) + 1)
  // Built standing upright with the panels' middle at the origin, then leaned back with them.
  for (let i = 0; i < n; i++) {
    const x = -w / 2 + 0.2 + ((w - 0.4) * i) / (n - 1), front = lift - reach * rise, back = lift + reach * rise
    b.box(0.09, 0.05, 2 * reach * run + 0.3, x, -lift, 0, PAL.dark)
    b.box(0.05, front, 0.05, x, -lift, reach * run, PAL.metal).box(0.05, back, 0.05, x, -lift, -reach * run, PAL.metal)
    const strut = Math.hypot(reach * run, back - 0.1)
    if (back > 0.6) b.box(0.035, strut, 0.035, x, -lift + 0.05, 0, PAL.metal, [-Math.atan2(reach * run, back - 0.1), 0, 0])
  }
  for (const s of [-1, 1]) b.box(w - 0.1, 0.05, 0.05, 0, -s * reach * rise - 0.05, s * reach * run, PAL.metal)
  return b.build().rotateX(-tilt)
}
