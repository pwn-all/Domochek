import { expect, test } from 'vitest'
import { ahead, faceRooms, turned } from './face'
import { heading } from './geometry'
import type { Home, Item, Level, Wall } from './types'

const wall = (id: string, ax: number, ay: number, bx: number, by: number): Wall => ({ id, a: { x: ax, y: ay }, b: { x: bx, y: by }, thickness: 0.1 })
const item = (kind: string, x: number, y: number, rot: number, w = 1.4, d = 0.7): Item => ({ id: kind, kind, x, y, rot, w, d, h: 0.75 })
/** 4 × 3 m. */
const room = (...items: Item[]): Level => ({ id: 'l', name: '', kind: 'floor', elevation: 0, height: 2.6, walls: [wall('n', 0, 0, 4, 0), wall('e', 4, 0, 4, 3), wall('s', 4, 3, 0, 3), wall('w', 0, 3, 0, 0)], openings: [], rooms: [], items, placements: [] })
const home = (l: Level) => ({ id: 'h', name: '', kind: 'house', northDeg: 0, levels: [l] }) as unknown as Home
const rots = (l: Level) => faceRooms(home(l)).levels[0]!.items.map((i) => i.rot)

test('a desk with its front at the wall is turned round, whichever wall it is', () => {
  // rot 0 looks to +y.
  expect(heading(0).y).toBeCloseTo(1)
  expect(ahead(room(), { x: 2, y: 1 }, 0)).toBeCloseTo(1.95)
  expect(rots(room(item('desk', 2, 2.6, 0)))).toEqual([180])
  expect(rots(room(item('desk', 2, 0.4, 180)))).toEqual([0])
  expect(rots(room(item('desk', 0.4, 1.5, 90)))).toEqual([270])
})
test('what stands well, and what has no front, is left as it is', () => {
  const l = room(item('desk', 2, 0.4, 0), item('sofa', 2, 1.5, 180), item('chair', 2, 2.7, 0, 0.5, 0.5), item('stairs', 3.4, 2, 0, 1, 1.8), item('rug', 2, 2.6, 0))
  expect(faceRooms(home(l)).levels[0]).toBe(l)
})
test('turning goes past the ways that show its back, and comes all the way round', () => {
  const l = room(), seen: number[] = []
  let desk = item('desk', 2, 2.6, 180)
  for (let i = 0; i < 5; i++) (desk = { ...desk, rot: turned(l, desk, 45) }), seen.push(desk.rot)
  expect(seen).toEqual([225, 270, 90, 135, 180])
  expect(turned(l, { ...desk, rot: 270 }, -45)).toBe(225)
})
