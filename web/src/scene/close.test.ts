import * as THREE from 'three'
import { expect, test } from 'vitest'
import { before, lowerFrom, NEVER, reachFor, tiltFor, topAt, wayTo } from './close'

test('walls on the camera’s side of a room go down, the others stand', () => {
  const way = { x: 0, y: 1 }, near = new THREE.Vector4(way.x, way.y, lowerFrom(way, null, { x: 2, y: 3 }), 0.15)
  expect(topAt(near, 2.7, { x: 2, y: 1 })).toBe(2.7)
  expect(topAt(near, 2.7, { x: 2, y: 5 })).toBeCloseTo(0.15)
  // A wall already cut lower than the curb does not grow.
  expect(topAt(near, 0.1, { x: 2, y: 5 })).toBeCloseTo(0.1)
  expect(topAt(NEVER, 2.7, { x: 2, y: 5 })).toBe(2.7)
})

test('a device keeps the wall it hangs on from every side', () => {
  const room = { x: 0, y: 0 }, thing = { at: { x: 0, y: -2 }, half: { x: 0.05, y: 0.05 }, wall: true }
  for (const [x, y] of [[0, 1], [0.7, 0.7], [1, 0], [0, -1]] as const) {
    const near = new THREE.Vector4(x, y, lowerFrom({ x, y }, thing, room), 0.15)
    expect(topAt(near, 2.7, { x: 0, y: -2.1 })).toBe(2.7)
  }
  // Furniture stands by itself: from behind, its wall goes.
  const behind = new THREE.Vector4(0, -1, lowerFrom({ x: 0, y: -1 }, { at: { x: 0, y: -1.6 }, half: { x: 1, y: 0.4 }, wall: false }, room), 0.15)
  expect(before(behind, { x: 0, y: -2.3 })).toBeGreaterThan(0.25)
})

test('the camera comes from the front, and goes round or up when something is in the way', () => {
  expect(wayTo(1, 1, 1.3, true, () => 0)).toEqual({ azimuth: 1, polar: 1.3 })
  expect(wayTo(0, -2, 1.12, false, () => 0).azimuth).toBeCloseTo(-0.45)
  expect(wayTo(0, 1, 1.12, false, (w) => (Math.abs(w.azimuth) < 1 ? 1 : 0)).azimuth).toBeCloseTo(1.5)
  expect(wayTo(0, 1, 1.12, false, (w) => (w.polar > 0.8 ? 1 : 0)).polar).toBeCloseTo(0.72)
  // Nowhere a clear view: the least bad one.
  expect(wayTo(0, 1, 1.12, false, (w) => (w.polar < 0.6 ? 1 : 2)).polar).toBeCloseTo(0.52)
})

test('small things are not looked at through a microscope, large ones fit', () => {
  expect(reachFor(new THREE.Vector3(0.05, 0.05, 0.02), true)).toBe(1.25)
  const bed = new THREE.Vector3(1.8, 0.6, 2.1)
  expect(reachFor(bed, true)).toBeGreaterThan(bed.length() / 2)
  expect(tiltFor(new THREE.Vector3(6, 0.05, 4), false)).toBeLessThan(tiltFor(bed, false))
})
