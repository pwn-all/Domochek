// Which way things look. In a home nothing is used from behind: what has a front turns it to where a person can stand.
import { FREE } from './catalog'
import { heading, segmentHit } from './geometry'
import type { Home, Item, Level, Pt } from './types'

type Walls = Pick<Level, 'walls'>
/** Metres somebody needs in front of a thing to use it. */
const PERSON = 0.5
/** Further than any room is long. */
const FAR = 30

/** Metres from a place to the wall it looks at. */
export function ahead({ walls }: Walls, at: Pt, rot: number): number {
  const h = heading(rot), end = { x: at.x + h.x * FAR, y: at.y + h.y * FAR }
  return Math.min(FAR, ...walls.map((w) => { const hit = segmentHit(at, end, w.a, w.b); return hit && hit.t >= 0 && hit.t <= 1 && hit.u >= 0 && hit.u <= 1 ? hit.t * FAR - w.thickness / 2 : FAR }))
}

export type Way = Pt & { rot: number }
/** The first of `ways` that leaves room for a person in front of a thing `deep` metres deep, or the one that leaves most. */
export function faceOut<T extends Way>(level: Walls, deep: number, ways: T[]): T {
  const room = (w: Way) => ahead(level, w, w.rot) - deep / 2
  return ways.find((w) => room(w) >= PERSON) ?? ways.reduce((a, b) => (room(b) > room(a) + 0.05 ? b : a))
}
/** All ways it can stand square to where it looks now, that one first. */
export const quarters = ({ x, y, rot }: Way): Way[] => [0, 180, 90, -90].map((by) => ({ x, y, rot: rot + by }))

/** Furniture with a front and a back. Chairs look at their table, stairs lead where they lead. */
export const hasFace = (kind: string) => kind === 'armchair' || kind === 'island' || (kind !== 'stairs' && !FREE.has(kind))
/** Turned round it takes the same place, so nothing else has to move. */
const facing = (level: Walls, i: Item) => (hasFace(i.kind) ? faceOut(level, i.d, [i, { ...i, rot: (i.rot + 180) % 360 }]).rot : i.rot)

/** Turns furniture round that looks into a wall. Levels where nothing does stay the same object. */
export const faceRooms = (home: Home): Home => ({
  ...home,
  levels: home.levels.map((l) => {
    const items = l.items.map((i) => { const rot = facing(l, i); return rot === i.rot ? i : { ...i, rot } })
    return items.some((i, n) => i !== l.items[n]) ? { ...l, items } : l
  }),
})

/** Where furniture looks after a turn by `step` degrees: past every way that would show its back. */
export function turned(level: Walls, item: Item, step: number): number {
  let rot = item.rot
  for (let i = 0; i < 24; i++) {
    rot = (((rot + step) % 360) + 360) % 360
    if (facing(level, { ...item, rot }) === rot) return rot
  }
  return item.rot
}
