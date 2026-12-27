// Procedural furniture: every catalog kind as one low-poly, vertex-coloured model that fills its w × h × d box, front at +z.
import * as THREE from 'three'
import type { ItemKind } from '../lib/catalog'
import { POND } from '../lib/geometry'
import type { Pt } from '../lib/types'
import { Builder, PAL as P } from './build'
import { POST, postSpots } from './shelter'

export interface ItemModel {
  solid: THREE.BufferGeometry
  glass?: THREE.BufferGeometry
}

type Make = (b: Builder, w: number, d: number, h: number, glass: Builder, held: string) => void

const Q = Math.PI / 2
/** Kitchen units line up on these. */
const TOP = 0.04
const PLINTH = 0.1
/** Upholstery: arm width, back thickness, foot height. */
const ARM = 0.16
const BACK = 0.2
const FOOT = 0.06

/** Rod along +z starting at (x, y, z). */
const rodZ = (b: Builder, r: number, len: number, x: number, y: number, z: number, hex: number, seg = 12) => b.cyl(r, r, len, x, y, z, hex, seg, [Q, 0, 0])

/** Rod along +x starting at (x, y, z). */
const rodX = (b: Builder, r: number, len: number, x: number, y: number, z: number, hex: number, seg = 12) => b.cyl(r, r, len, x, y, z, hex, seg, [0, 0, -Q])

/** Elliptic cylinder standing on (x, y, z); `taper` is the bottom radius relative to the top. */
const oval = (b: Builder, rx: number, rz: number, h: number, x: number, y: number, z: number, hex: number, taper = 1, seg = 12) =>
  b.add(new THREE.CylinderGeometry(1, taper, h, seg).translate(0, h / 2, 0).scale(rx, 1, rz), hex, x, y, z)

/** Side silhouette given as [z, y] points, extruded to `width` along x. */
const profile = (b: Builder, pts: [z: number, y: number][], width: number, hex: number) =>
  b.add(new THREE.ExtrudeGeometry(new THREE.Shape(pts.map(([z, y]) => new THREE.Vector2(z, y))), { depth: width, bevelEnabled: false }).translate(0, 0, -width / 2).rotateY(-Q), hex)

function legs(b: Builder, w: number, d: number, h: number, t: number, hex: number) {
  for (const sx of [-1, 1]) for (const sz of [-1, 1]) b.box(t, h, t, (sx * (w - t)) / 2, 0, (sz * (d - t)) / 2, hex)
}

/** Rectangular rim of outer size w × d and wall thickness t, standing on y. */
function frame(b: Builder, w: number, d: number, t: number, h: number, y: number, hex: number) {
  for (const s of [-1, 1]) {
    b.box(w, h, t, 0, y, (s * (d - t)) / 2, hex)
    b.box(t, h, d - 2 * t, (s * (w - t)) / 2, y, 0, hex)
  }
}

/** Soft block: a body with a smaller crown, so neighbouring cushions show a seam. */
function cushion(b: Builder, w: number, h: number, d: number, x: number, y: number, z: number, hex: number) {
  b.box(w - 0.02, h * 0.7, d - 0.02, x, y, z, hex).box(w - 0.08, h * 0.3, d - 0.08, x, y + h * 0.7, z, hex)
}

/** Door or drawer fronts in a cols × rows grid on the plane z, with shadow gaps and handles. Takes 4 cm of depth. */
function fronts(b: Builder, w: number, h: number, x: number, y: number, z: number, cols: number, rows: number, hex: number) {
  b.box(w - 0.02, h - 0.02, 0.01, x, y + 0.01, z, P.dark)
  const pw = w / cols
  const ph = h / rows
  for (let c = 0; c < cols; c++) {
    for (let r = 0; r < rows; r++) {
      const px = x - w / 2 + (c + 0.5) * pw
      const py = y + r * ph
      b.box(pw - 0.015, ph - 0.015, 0.02, px, py + 0.0075, z + 0.01, hex)
      if (ph > pw) b.box(0.02, 0.16, 0.02, px + (c < cols / 2 ? 1 : -1) * (pw / 2 - 0.05), py + Math.min(ph - 0.25, 1), z + 0.03, P.metal)
      else b.box(Math.min(0.16, pw * 0.4), 0.02, 0.02, px, py + ph - 0.07, z + 0.03, P.metal)
    }
  }
}

/** Carcass with fronts, filling w × d from y to y + h around x. */
function cabinet(b: Builder, w: number, d: number, h: number, y: number, cols: number, rows: number, body: number, front: number, x = 0) {
  b.box(w, h, d - 0.04, x, y, -0.02, body)
  fronts(b, w, h, x, y, d / 2 - 0.04, cols, rows, front)
}

/** Kitchen base unit up to `top`: recessed plinth and a carcass with fronts. */
function kitchen(b: Builder, w: number, d: number, top: number, rows: number) {
  b.box(w, PLINTH, d - 0.08, 0, 0, -0.04, P.dark)
  cabinet(b, w, d, top - PLINTH, PLINTH, Math.max(1, Math.round(w / (rows > 1 ? 0.9 : 0.5))), rows, P.white, P.white)
}

const worktop = (b: Builder, w: number, d: number, h: number) => b.box(w, TOP, d, 0, h - TOP, 0, P.stone)

/** Built-in appliance under the worktop line: plinth, body, control strip and a full door with a bar handle. */
function builtIn(b: Builder, w: number, d: number, h: number) {
  const z = d / 2 - 0.04
  b.box(w, PLINTH, d - 0.08, 0, 0, -0.04, P.dark)
  b.box(w, h - PLINTH - TOP, d - 0.04, 0, PLINTH, -0.02, P.white)
  b.box(w - 0.02, 0.1, 0.02, 0, h - TOP - 0.11, z + 0.01, P.dark)
  b.box(w - 0.02, h - PLINTH - TOP - 0.14, 0.02, 0, PLINTH + 0.01, z + 0.01, P.steel)
  b.box(w * 0.75, 0.02, 0.02, 0, h - TOP - 0.19, z + 0.03, P.metal)
}

function bed(b: Builder, w: number, d: number, h: number) {
  const top = h * 0.8
  legs(b, w - 0.06, d - 0.06, h * 0.2, 0.06, P.woodDark)
  b.box(w, h * 0.24, d, 0, h * 0.2, 0, P.wood)
  b.box(w, h, 0.06, 0, 0, -d / 2 + 0.03, P.wood)
  b.box(w - 0.08, top - h * 0.44, d - 0.12, 0, h * 0.44, 0.02, P.white)
  b.box(w - 0.02, h * 0.3, d * 0.6, 0, h * 0.58, d / 2 - 0.02 - d * 0.3, P.fabric)
  b.box(w - 0.02, h * 0.32, 0.2, 0, h * 0.58, d / 2 - 0.02 - d * 0.6 + 0.1, P.linen)
  const n = w > 1.2 ? 2 : 1
  const pw = (w - 0.16) / n
  for (let i = 0; i < n; i++) cushion(b, pw, h * 0.18, 0.38, -w / 2 + 0.08 + (i + 0.5) * pw, top, -d / 2 + 0.3, P.linen)
}

function crib(b: Builder, w: number, d: number, h: number) {
  const y = h * 0.25
  legs(b, w, d, h, 0.04, P.woodPale)
  frame(b, w, d, 0.03, 0.04, y, P.woodPale)
  frame(b, w, d, 0.03, 0.04, h - 0.04, P.woodPale)
  const nz = Math.round(d / 0.1)
  const nx = Math.round(w / 0.1)
  for (const s of [-1, 1]) {
    for (let i = 1; i < nz; i++) b.box(0.02, h - y, 0.02, s * (w / 2 - 0.015), y, -d / 2 + (i * d) / nz, P.woodPale)
    for (let i = 1; i < nx; i++) b.box(0.02, h - y, 0.02, -w / 2 + (i * w) / nx, y, s * (d / 2 - 0.015), P.woodPale)
  }
  b.box(w - 0.04, 0.03, d - 0.04, 0, y + 0.04, 0, P.woodPale)
  b.box(w - 0.07, 0.08, d - 0.07, 0, y + 0.07, 0, P.white)
  b.box(w - 0.07, 0.03, d * 0.5, 0, y + 0.15, d * 0.2, P.fabricWarm)
}

/** Chest on short legs with a top slab: nightstand, dresser. */
const chest = (cols: number, rows: number): Make => (b, w, d, h) => {
  legs(b, w - 0.04, d - 0.06, 0.1, 0.03, P.woodDark)
  cabinet(b, w, d, h - 0.13, 0.1, cols, rows, P.wood, P.wood)
  b.box(w, 0.03, d, 0, h - 0.03, 0, P.woodDark)
}

const wardrobe: Make = (b, w, d, h) => {
  b.box(w, 0.08, d - 0.08, 0, 0, -0.04, P.dark)
  cabinet(b, w, d, h - 0.08, 0.08, Math.max(2, Math.round(w / 0.55)), 1, P.linen, P.white)
}

const desk: Make = (b, w, d, h) => {
  const pw = Math.min(0.42, w * 0.3)
  b.box(w, 0.03, d, 0, h - 0.03, 0, P.wood)
  cabinet(b, pw, d - 0.06, h - 0.05, 0.02, 1, 3, P.white, P.white, w / 2 - pw / 2 - 0.03)
  b.box(pw - 0.04, 0.02, d - 0.14, w / 2 - pw / 2 - 0.03, 0, -0.02, P.dark)
  for (const s of [-1, 1]) b.box(0.04, h - 0.03, 0.04, -w / 2 + 0.05, 0, s * (d / 2 - 0.06), P.dark)
}

const officeChair: Make = (b, w, d, h) => {
  const seat = h * 0.42
  const arm = Math.min(w, d) / 2 - 0.03
  for (let i = 0; i < 5; i++) {
    const a = Q + (i * Math.PI * 2) / 5
    b.box(arm, 0.03, 0.05, (Math.cos(a) * arm) / 2, 0.05, (-Math.sin(a) * arm) / 2, P.dark, [0, a, 0])
    b.cyl(0.03, 0.03, 0.05, Math.cos(a) * arm, 0, -Math.sin(a) * arm, P.black, 8)
  }
  b.cyl(0.025, 0.025, seat - 0.11, 0, 0.08, 0, P.metal, 8)
  b.box(w - 0.04, 0.03, 0.1, 0, seat - 0.03, 0, P.dark)
  cushion(b, w * 0.8, 0.08, d * 0.76, 0, seat, 0.02, P.fabricDark)
  b.box(0.07, h * 0.3, 0.03, 0, seat - 0.03, -d / 2 + 0.075, P.dark)
  b.box(w * 0.72, h - seat - 0.14, 0.06, 0, seat + 0.14, -d / 2 + 0.03, P.fabricDark)
  for (const s of [-1, 1]) {
    b.box(0.03, 0.2, 0.03, s * (w / 2 - 0.03), seat - 0.03, 0, P.dark)
    b.box(0.06, 0.03, d * 0.4, s * (w / 2 - 0.03), seat + 0.17, 0, P.black)
  }
}

/** Sofa or armchair: one seat and one back cushion per ~0.8 m between two arms. */
const seating = (body: number, soft: number): Make => (b, w, d, h) => {
  const seat = h * 0.52
  legs(b, w - 0.1, d - 0.1, FOOT, 0.06, P.dark)
  b.box(w, seat - 0.16 - FOOT, d, 0, FOOT, 0, body)
  b.box(w, h - FOOT, BACK, 0, FOOT, -d / 2 + BACK / 2, body)
  for (const s of [-1, 1]) b.box(ARM, h * 0.72 - FOOT, d, (s * (w - ARM)) / 2, FOOT, 0, body)
  const n = Math.max(1, Math.round((w - 2 * ARM) / 0.8))
  const cw = (w - 2 * ARM) / n
  for (let i = 0; i < n; i++) {
    const x = -w / 2 + ARM + (i + 0.5) * cw
    cushion(b, cw, 0.16, d - BACK, x, seat - 0.16, BACK / 2, soft)
    cushion(b, cw, h - seat - 0.02, 0.16, x, seat, -d / 2 + BACK + 0.08, soft)
  }
}

/** Long run along the back with an arm on the left; the return comes forward on the right. */
const sofaCorner: Make = (b, w, d, h) => {
  const seat = h * 0.52
  const run = Math.min(0.95, d * 0.55)
  const rz = -d / 2 + run / 2
  const len = d - run
  for (const [x, z] of [[-w / 2 + 0.08, -d / 2 + 0.08], [-w / 2 + 0.08, -d / 2 + run - 0.08], [w / 2 - 0.08, -d / 2 + 0.08], [w / 2 - 0.08, d / 2 - 0.08], [w / 2 - run + 0.08, d / 2 - 0.08]] as const)
    b.box(0.06, FOOT, 0.06, x, 0, z, P.dark)
  b.box(w, seat - 0.16 - FOOT, run, 0, FOOT, rz, P.fabricDark)
  b.box(run, seat - 0.16 - FOOT, len, w / 2 - run / 2, FOOT, run / 2, P.fabricDark)
  b.box(w, h - FOOT, BACK, 0, FOOT, -d / 2 + BACK / 2, P.fabricDark)
  b.box(BACK, h - FOOT, d, w / 2 - BACK / 2, FOOT, 0, P.fabricDark)
  b.box(ARM, h * 0.72 - FOOT, run, -w / 2 + ARM / 2, FOOT, rz, P.fabricDark)
  const n = Math.max(1, Math.round((w - ARM - BACK) / 0.8))
  const cw = (w - ARM - BACK) / n
  for (let i = 0; i < n; i++) {
    const x = -w / 2 + ARM + (i + 0.5) * cw
    cushion(b, cw, 0.16, run - BACK, x, seat - 0.16, rz + BACK / 2, P.fabric)
    cushion(b, cw, h - seat - 0.02, 0.16, x, seat, -d / 2 + BACK + 0.08, P.fabric)
  }
  cushion(b, run - BACK, 0.16, len, w / 2 - BACK - (run - BACK) / 2, seat - 0.16, run / 2, P.fabric)
  cushion(b, 0.16, h - seat - 0.02, len, w / 2 - BACK - 0.08, seat, run / 2, P.fabric)
}

const coffeeTable: Make = (b, w, d, h) => {
  b.box(w, 0.04, d, 0, h - 0.04, 0, P.wood)
  legs(b, w - 0.06, d - 0.06, h - 0.04, 0.04, P.woodDark)
  b.box(w - 0.12, 0.02, d - 0.12, 0, h * 0.3, 0, P.wood)
}

const tv: Make = (b, w, d, h) => {
  const stand = Math.min(0.48, h * 0.36)
  const sw = w * 0.86
  legs(b, w - 0.1, d - 0.08, 0.08, 0.04, P.dark)
  cabinet(b, w, d, stand - 0.08, 0.08, Math.max(2, Math.round(w / 0.55)), 1, P.wood, P.wood)
  b.box(w * 0.3, 0.02, d * 0.5, 0, stand, 0, P.black)
  b.box(0.1, 0.07, 0.04, 0, stand, 0, P.black)
  b.box(sw, h - stand - 0.07, 0.04, 0, stand + 0.07, 0, P.black)
  b.box(sw - 0.03, h - stand - 0.1, 0.01, 0, stand + 0.085, 0.02, P.glassDark)
}

const BOOKS = [P.fabric, P.fabricDark, P.fabricWarm, P.linen, P.brick, P.stone, P.glassDark, P.leafDark]

const bookshelf: Make = (b, w, d, h) => {
  const t = 0.03
  const n = Math.max(2, Math.round(h / 0.38))
  const step = (h - 0.08 - t) / n
  // Fixed seed: the same shelf must look the same on every build.
  let seed = 7
  const rnd = () => (seed = (seed * 16807) % 2147483647) / 2147483647
  b.box(w, h, 0.02, 0, 0, -d / 2 + 0.01, P.woodPale)
  for (const s of [-1, 1]) b.box(t, h, d, (s * (w - t)) / 2, 0, 0, P.wood)
  b.box(w, t, d, 0, h - t, 0, P.wood)
  b.box(w - 2 * t, 0.08, d - 0.03, 0, 0, 0, P.wood)
  for (let i = 0; i < n; i++) {
    const y = 0.08 + i * step
    if (i > 0) b.box(w - 2 * t, t, d - 0.02, 0, y - t, 0, P.wood)
    const end = w / 2 - t - rnd() * w * 0.3
    for (let x = -w / 2 + t + 0.01; ; ) {
      const bw = 0.03 + rnd() * 0.035
      if (x + bw > end) break
      b.box(bw - 0.005, (step - t) * (0.6 + rnd() * 0.32), d * 0.7, x + bw / 2, y, 0.01, BOOKS[Math.floor(rnd() * BOOKS.length)] ?? P.linen)
      x += bw
    }
  }
}

const fireplace: Make = (b, w, d, h) => {
  const bw = w - 0.08
  const pier = bw * 0.22
  const open = h * 0.48
  const top = h - 0.12
  b.box(w, 0.06, d, 0, 0, 0, P.stone)
  for (const s of [-1, 1]) b.box(pier, top, d - 0.06, (s * (bw - pier)) / 2, 0.06, -0.03, P.cream)
  b.box(bw - 2 * pier, top - open, d - 0.06, 0, 0.06 + open, -0.03, P.cream)
  b.box(bw, top, 0.05, 0, 0.06, -d / 2 + 0.025, P.cream)
  b.box(bw - 2 * pier, open, d - 0.3, 0, 0.06, -0.1, P.black)
  for (const [z, y] of [[0.04, 0.06], [0.11, 0.06], [0.075, 0.12]] as const) rodX(b, 0.04, (bw - 2 * pier) * 0.6, -(bw - 2 * pier) * 0.3, y + 0.04, d / 2 - 0.3 + z, P.woodDark, 6)
  b.box(w, 0.06, d, 0, h - 0.06, 0, P.woodDark)
}

const piano: Make = (b, w, d, h) => {
  const cd = d * 0.5
  const kd = d - cd
  const ky = h * 0.55
  const kz = d / 2 - kd / 2
  const kw = w - 0.1
  b.box(w, h, cd, 0, 0, -d / 2 + cd / 2, P.woodDark)
  b.box(w, 0.07, kd, 0, ky, kz, P.woodDark)
  for (const s of [-1, 1]) {
    b.box(0.05, 0.16, kd, (s * (w - 0.05)) / 2, ky, kz, P.woodDark)
    b.box(0.06, ky, 0.06, (s * (w - 0.06)) / 2, 0, d / 2 - 0.05, P.woodDark)
    b.box(0.03, 0.02, 0.1, s * 0.07, 0.03, -d / 2 + cd + 0.05, P.steel)
  }
  b.box(kw, 0.025, 0.15, 0, ky + 0.07, d / 2 - 0.075, P.ceramic)
  const n = Math.round(kw / 0.047)
  for (let i = 0; i < n - 1; i++) if (i % 7 !== 2 && i % 7 !== 6) b.box((kw / n) * 0.5, 0.015, 0.09, -kw / 2 + ((i + 1) * kw) / n, ky + 0.095, d / 2 - 0.105, P.black)
  b.box(w * 0.4, 0.02, 0.05, 0, ky + 0.27, -d / 2 + cd + 0.025, P.woodDark)
  b.box(0.34, 0.24, 0.01, 0, ky + 0.29, -d / 2 + cd + 0.04, P.cream, [-0.12, 0, 0])
}

const rug: Make = (b, w, d, h) => {
  b.box(w, h / 2, d, 0, 0, 0, P.fabricDark).box(w - 0.2, h * 0.75, d - 0.2, 0, 0, 0, P.linen).box(w - 0.36, h, d - 0.36, 0, 0, 0, P.fabric)
}

const plant: Make = (b, w, d, h) => {
  const y = h * 0.25
  oval(b, w * 0.36, d * 0.36, y, 0, 0, 0, P.terracotta, 0.72, 10)
  oval(b, w * 0.31, d * 0.31, 0.01, 0, y, 0, P.trunk, 1, 10)
  for (let i = 0; i < 9; i++) {
    const tilt = 0.1 + 0.045 * i
    const len = Math.min((h - y) * (1 - 0.07 * (i % 4)), (Math.min(w, d) / 2 - 0.02) / Math.sin(tilt))
    b.add(new THREE.IcosahedronGeometry(1, 1).scale(0.02, len / 2, 0.055).translate(0, len / 2, 0), i % 2 ? P.leaf : P.leafDark, 0, y, 0, [0, i * 2.4, tilt])
  }
}

const diningTable: Make = (b, w, d, h) => {
  b.box(w, 0.04, d, 0, h - 0.04, 0, P.wood)
  frame(b, w - 0.12, d - 0.12, 0.03, 0.08, h - 0.12, P.wood)
  legs(b, w - 0.08, d - 0.08, h - 0.04, 0.06, P.wood)
}

const roundTable: Make = (b, w, d, h) => {
  oval(b, w / 2, d / 2, 0.04, 0, h - 0.04, 0, P.wood, 1, 16)
  b.cyl(0.05, 0.07, h - 0.08, 0, 0.04, 0, P.woodDark, 8)
  oval(b, w * 0.18, d * 0.18, 0.04, 0, 0, 0, P.woodDark, 1.5)
}

const chair: Make = (b, w, d, h) => {
  const seat = h * 0.5
  const t = 0.035
  for (const s of [-1, 1]) {
    b.box(t, seat, t, (s * (w - t)) / 2, 0, (d - t) / 2, P.wood)
    b.box(t, h, t, (s * (w - t)) / 2, 0, -(d - t) / 2, P.wood)
  }
  b.box(w, 0.03, d, 0, seat - 0.03, 0, P.wood)
  b.box(w - 0.04, 0.02, d - 0.08, 0, seat, 0.02, P.linen)
  b.box(w - 2 * t, h * 0.2, 0.02, 0, h * 0.8, -(d - t) / 2, P.wood)
  b.box(w - 2 * t, 0.04, 0.02, 0, seat + (h - seat) * 0.3, -(d - t) / 2, P.wood)
}

const counter = (rows: number): Make => (b, w, d, h) => {
  kitchen(b, w, d, h - TOP, rows)
  worktop(b, w, d, h)
}

const sink: Make = (b, w, d, h) => {
  // The basin is sunk for real and the tap stands in it: nothing may rise above the worktop line.
  const depth = 0.15
  kitchen(b, w, d, h - TOP - depth, 1)
  frame(b, w, d, 0.1, depth, h - TOP - depth, P.white)
  frame(b, w, d, 0.1, TOP, h - TOP, P.stone)
  b.box(w - 0.2, 0.01, d - 0.2, 0, h - TOP - depth, 0, P.steel)
  b.cyl(0.03, 0.03, 0.01, 0, h - TOP - depth + 0.005, 0, P.dark, 8)
  b.cyl(0.02, 0.02, 0.17, 0, h - 0.19, -d / 2 + 0.13, P.metal, 8)
  rodZ(b, 0.018, 0.14, 0, h - 0.02, -d / 2 + 0.13, P.metal, 8)
}

const stove: Make = (b, w, d, h) => {
  builtIn(b, w, d, h)
  b.box(w * 0.66, (h - PLINTH - TOP) * 0.42, 0.01, 0, PLINTH + (h - PLINTH - TOP) * 0.18, d / 2 - 0.015, P.glassDark)
  for (let i = 0; i < 4; i++) rodZ(b, 0.022, 0.03, (i - 1.5) * w * 0.2, h - TOP - 0.06, d / 2 - 0.03, P.steel, 8)
  b.box(w, TOP - 0.01, d, 0, h - TOP, 0, P.black)
  for (const sx of [-1, 1]) {
    for (const sz of [-1, 1]) {
      const r = sx * sz > 0 ? 0.095 : 0.075
      b.cyl(r, r, 0.005, sx * w * 0.23, h - 0.01, sz * d * 0.2 - 0.01, P.metal, 12).cyl(r - 0.02, r - 0.02, 0.01, sx * w * 0.23, h - 0.01, sz * d * 0.2 - 0.01, P.dark, 12)
    }
  }
}

const dishwasher: Make = (b, w, d, h) => {
  builtIn(b, w, d, h)
  worktop(b, w, d, h)
}

const fridge: Make = (b, w, d, h) => {
  const split = h * 0.36
  const z = d / 2 - 0.035
  b.box(w, h, d - 0.05, 0, 0, -0.025, P.metal)
  b.box(w, split - 0.07, 0.03, 0, 0.06, z, P.steel)
  b.box(w, h - split - 0.01, 0.03, 0, split + 0.01, z, P.steel)
  b.box(0.025, 0.2, 0.02, -w / 2 + 0.06, split - 0.25, d / 2 - 0.01, P.metal)
  b.box(0.025, 0.45, 0.02, -w / 2 + 0.06, split + 0.06, d / 2 - 0.01, P.metal)
}

const bathtub: Make = (b, w, d, h) => {
  const rim = h - 0.06
  frame(b, w, d, 0.07, rim, 0, P.ceramic)
  b.box(w - 0.14, 0.03, d - 0.14, 0, rim * 0.25, 0, P.white)
  b.cyl(0.025, 0.025, 0.01, -w * 0.32, rim * 0.25 + 0.03, 0, P.metal, 8)
  b.box(0.16, 0.06, 0.04, -w * 0.32, rim, -d / 2 + 0.035, P.metal)
  rodZ(b, 0.018, 0.12, -w * 0.32, h - 0.02, -d / 2 + 0.035, P.metal, 8)
}

const toilet: Make = (b, w, d, h) => {
  const seat = h * 0.5
  const rz = (d - 0.16) / 2
  b.box(w, h - seat - 0.02, 0.18, 0, seat + 0.02, -d / 2 + 0.09, P.ceramic)
  rodZ(b, 0.03, 0.01, 0, h - 0.08, -d / 2 + 0.18, P.steel, 8)
  b.box(w * 0.55, seat + 0.02, 0.3, 0, 0, -d / 2 + 0.15, P.ceramic)
  oval(b, w / 2 - 0.01, rz - 0.01, seat - 0.04, 0, 0, d / 2 - rz, P.ceramic, 0.75)
  oval(b, w / 2, rz, 0.04, 0, seat - 0.04, d / 2 - rz, P.linen)
}

const washbasin: Make = (b, w, d, h) => {
  const rim = h - 0.1
  legs(b, w - 0.06, d - 0.1, 0.15, 0.03, P.metal)
  cabinet(b, w, d, rim - 0.27, 0.15, 2, 1, P.wood, P.wood)
  frame(b, w, d, 0.05, 0.12, rim - 0.12, P.ceramic)
  b.box(w - 0.1, 0.03, d - 0.1, 0, rim - 0.12, 0, P.ceramic)
  b.cyl(0.02, 0.02, 0.01, 0, rim - 0.09, 0, P.metal, 8)
  b.cyl(0.018, 0.018, 0.1, 0, rim, -d / 2 + 0.025, P.metal, 8)
  rodZ(b, 0.016, 0.13, 0, h - 0.018, -d / 2 + 0.025, P.metal, 8)
}

const shower: Make = (b, w, d, h, glass) => {
  const t = 0.08
  const e = 0.015
  frame(b, w, d, 0.05, t, 0, P.ceramic)
  b.box(w - 0.1, t - 0.03, d - 0.1, 0, 0, 0, P.white)
  b.cyl(0.04, 0.04, 0.005, 0, t - 0.03, 0, P.metal, 8)
  for (const [x, z] of [[w / 2 - e, d / 2 - e], [-w / 2 + e, d / 2 - e], [w / 2 - e, -d / 2 + e]] as const) b.box(0.03, h - t, 0.03, x, t, z, P.steel)
  b.box(w, 0.03, 0.03, 0, h - 0.03, d / 2 - e, P.steel).box(0.03, 0.03, d, w / 2 - e, h - 0.03, 0, P.steel)
  b.box(0.02, 0.3, 0.03, -w * 0.15, h * 0.45, d / 2 - e, P.metal)
  glass.box(w - 0.06, h - t - 0.03, 0.01, 0, t, d / 2 - e, P.water).box(0.01, h - t - 0.03, d - 0.06, w / 2 - e, t, 0, P.water)
  b.box(0.14, 0.05, 0.05, 0, h * 0.5, -d / 2 + 0.025, P.metal)
  b.box(0.025, h * 0.43, 0.025, 0, h * 0.5, -d / 2 + 0.02, P.metal)
  rodZ(b, 0.0125, 0.28, 0, h * 0.93, -d / 2 + 0.02, P.metal, 6)
  b.cyl(0.1, 0.1, 0.02, 0, h * 0.93 - 0.03, -d / 2 + 0.3, P.metal, 10)
}

/** Washing machine or dryer: they differ by the door ring. */
const laundry = (ring: number): Make => (b, w, d, h) => {
  const z = d / 2 - 0.03
  b.box(w, h, d - 0.03, 0, 0, -0.015, P.white)
  b.box(w - 0.04, 0.05, 0.01, 0, 0.01, z, P.dark)
  b.box(w - 0.04, 0.1, 0.01, 0, h - 0.12, z, P.steel)
  b.box(w * 0.3, 0.07, 0.016, -w * 0.28, h - 0.105, z + 0.002, P.white)
  rodZ(b, 0.03, 0.03, w * 0.25, h - 0.07, z, P.metal, 8)
  rodZ(b, w * 0.36, 0.02, 0, h * 0.44, z, ring)
  rodZ(b, w * 0.27, 0.03, 0, h * 0.44, z, P.glassDark)
}

const boiler: Make = (b, w, d, h) => {
  const y = h * 0.22
  for (let i = 0; i < 4; i++) b.cyl(0.02, 0.02, y, (i - 1.5) * w * 0.2, 0, 0, P.metal, 8)
  b.box(w, h - y, d - 0.02, 0, y, -0.01, P.white)
  b.box(w * 0.5, 0.1, 0.01, 0, y + 0.1, d / 2 - 0.015, P.dark)
  for (const s of [-1, 1]) rodZ(b, 0.025, 0.02, s * w * 0.14, y + 0.15, d / 2 - 0.02, P.steel, 8)
}

const radiator: Make = (b, w, d, h) => {
  const n = Math.max(2, Math.round(w / 0.08))
  const rw = w / n
  for (let i = 0; i < n; i++) b.box(rw - 0.025, h - 0.1, d, -w / 2 + (i + 0.5) * rw, 0.1, 0, P.white)
  for (const y of [0.14, h - 0.05]) b.box(w - rw, 0.05, d * 0.5, 0, y - 0.025, 0, P.linen)
  for (const s of [-1, 1]) b.box(0.03, 0.12, d * 0.6, s * (w / 2 - rw * 1.5), 0, 0, P.metal)
}

const stairs: Make = (b, w, d, h) => {
  const n = Math.max(2, Math.round(h / 0.17))
  const r = h / n
  const t = d / n
  const x = w / 2 - 0.025
  // The rail may not rise above h, so it ends where the upper floor's balustrade takes over.
  const last = (h - 0.9) / r - 1
  for (let i = 0; i < n; i++) {
    const z = d / 2 - (i + 0.5) * t
    const y = Math.max(0, i - 1) * r
    b.box(w, (i + 1) * r - 0.03 - y, t, 0, y, z, P.white).box(w, 0.03, t, 0, (i + 1) * r - 0.03, z, P.wood)
    if (i % 3 === 0 && i <= last) b.box(0.03, 0.84, 0.03, x, (i + 1) * r, z, P.dark)
  }
  if (last > 0) b.box(0.05, 0.04, last * Math.hypot(r, t) + 0.1, x, r + 0.84 + (last * r) / 2, d / 2 - t / 2 - (last * t) / 2, P.woodDark, [Math.atan2(r, t), 0, 0])
}

const car: Make = (b, w, d, h) => {
  const D = d / 2
  const bw = w - 0.12
  const cw = bw - 0.16
  const r = h * 0.22
  const belt = h * 0.62
  const axle = D * 0.6
  profile(b, [[-D + 0.08, h * 0.16], [-D + 0.02, h * 0.3], [-D + 0.02, h * 0.56], [-D + 0.06, belt], [D * 0.44, belt], [D - 0.14, h * 0.5], [D - 0.02, h * 0.44], [D - 0.02, h * 0.26], [D - 0.1, h * 0.16]], bw, P.car)
  profile(b, [[-D + 0.05, belt], [-D + 0.32, h - 0.04], [D * 0.1, h - 0.04], [D * 0.44, belt]], cw, P.glassDark)
  profile(b, [[-D + 0.27, h - 0.07], [-D + 0.36, h], [D * 0.06, h], [D * 0.14, h - 0.07]], cw + 0.02, P.car)
  for (const z of [-D * 0.06, -D * 0.56]) b.box(cw + 0.02, h - 0.06 - belt, 0.1, 0, belt, z, P.car)
  b.box(bw + 0.01, 0.08, 2 * axle - 2 * r - 0.2, 0, h * 0.16, 0, P.dark)
  for (const z of [axle, -axle]) {
    for (const s of [-1, 1]) {
      const x = s > 0 ? bw / 2 - 0.2 : -bw / 2 - 0.04
      rodX(b, r + 0.05, 0.22, s > 0 ? bw / 2 - 0.21 : -bw / 2 - 0.01, r + 0.05, z, P.dark)
      rodX(b, r, 0.24, x, r, z, P.rubber)
      rodX(b, r * 0.55, 0.26, x - 0.01, r, z, P.steel, 8)
    }
  }
  for (const s of [-1, 1]) {
    b.box(0.34, 0.1, 0.04, s * (bw / 2 - 0.22), h * 0.36, D - 0.02, P.ceramic)
    b.box(0.3, 0.12, 0.04, s * (bw / 2 - 0.2), h * 0.45, -D + 0.02, P.red)
    b.box(0.08, 0.07, 0.1, s * (w / 2 - 0.04), belt, D * 0.36, P.car)
  }
  b.box(bw * 0.45, 0.09, 0.03, 0, h * 0.27, D - 0.02, P.dark)
}

const BLOBS = [[0, 0.62, 0, 0.36, 0.22], [0.2, 0.56, 0.12, 0.28, 0.17], [-0.2, 0.6, -0.1, 0.28, 0.18], [0.03, 0.8, -0.04, 0.28, 0.2], [-0.08, 0.52, 0.2, 0.26, 0.15], [0.05, 0.5, -0.22, 0.25, 0.14]] as const

const tree: Make = (b, w, d, h) => {
  b.cyl(w * 0.035, w * 0.06, h * 0.55, 0, 0, 0, P.trunk, 8)
  BLOBS.forEach(([x, y, z, r, ry], i) => b.ball(w * r, h * ry, d * r, w * x, h * y, d * z, i % 2 ? P.leafDark : P.leaf))
}

const bush: Make = (b, w, d, h) => {
  b.ball(w * 0.34, h * 0.34, d * 0.34, -w * 0.14, h * 0.34, d * 0.06, P.leafDark)
  b.ball(w * 0.32, h * 0.5, d * 0.34, w * 0.16, h * 0.5, -d * 0.12, P.leaf)
  b.ball(w * 0.28, h * 0.3, d * 0.28, w * 0.04, h * 0.3, d * 0.2, P.leaf)
}

const pool: Make = (b, w, d, h) => {
  frame(b, w, d, 0.3, h, 0, P.stone)
  frame(b, w - 0.6, d - 0.6, 0.08, h * 0.8, 0, P.ceramic)
  b.box(w - 0.76, h * 0.6, d - 0.76, 0, 0, 0, P.water)
}

/** The water itself is drawn by Water.tsx, over the bed. */
const pond: Make = (b, w, d, h) => {
  b.add(new THREE.ExtrudeGeometry(new THREE.Shape(POND.map((p) => new THREE.Vector2(p.x * (w - 0.2), p.y * (d - 0.2)))), { depth: 0.03, bevelEnabled: false }).rotateX(Q).translate(0, 0.03, 0), P.water)
  // Stones along the shore, no two alike.
  for (const [i, p] of POND.entries()) {
    const r = 0.1 + 0.07 * (((i * 7) % 5) / 4)
    b.ball(r * 1.25, Math.min(h, r * 0.9) / 2, r, p.x * (w - 2.5 * r), Math.min(h, r * 0.9) / 2, p.y * (d - 2.5 * r), i % 3 ? P.stone : P.steel, 0)
  }
  b.ball(0.12, h / 2, 0.12, POND[4]!.x * (w - 0.3), h / 2, POND[4]!.y * (d - 0.3), P.stone, 0)
  for (const [x, z] of [[-0.22, 0.12], [-0.14, 0.2], [0.2, -0.16]] as const) b.cyl(0.16, 0.16, 0.012, x * w, 0.055, z * d, P.leaf, 9)
}

const fountain: Make = (b, w, d, h) => {
  const rim = h * 0.26
  oval(b, w / 2, d / 2, rim, 0, 0, 0, P.stone, 1.0, 28)
  oval(b, w * 0.44, d * 0.44, 0.012, 0, rim - 0.006, 0, P.water, 1, 28)
  oval(b, w * 0.06, d * 0.06, h * 0.62, 0, 0, 0, P.stone, 1.5, 12)
  oval(b, w * 0.2, d * 0.2, h * 0.09, 0, h * 0.6, 0, P.stone, 0.35, 20)
  oval(b, w * 0.17, d * 0.17, 0.012, 0, h * 0.69 - 0.004, 0, P.water, 1, 20)
  oval(b, w * 0.035, d * 0.035, h * 0.3, 0, h * 0.69, 0, P.stone, 1.6, 10)
}

const terrace: Make = (b, w, d, h) => {
  const n = Math.max(1, Math.round(d / 0.14))
  b.box(w - 0.04, h * 0.7, d - 0.04, 0, 0, 0, P.woodDark)
  for (let i = 0; i < n; i++) b.box(w, h * 0.3, d / n - 0.015, 0, h * 0.7, -d / 2 + ((i + 0.5) * d) / n, P.wood)
}

/** Posts with a beam round their tops, braced at the corners. The roof on them is a roof like any other: see roof.ts. */
const canopy: Make = (b, w, d, h, _, held) => {
  postSpots(w, d).forEach((p, i) => { if (held[i] !== '1') b.box(POST, h, POST, p.x, 0, p.y, P.wood) })
  frame(b, w, d, POST, 0.14, h - 0.14, P.wood)
  for (const sx of [-1, 1]) for (const sz of [-1, 1]) {
    const x = sx * (w / 2 - POST / 2), z = sz * (d / 2 - POST / 2), i = postSpots(w, d).findIndex((p) => Math.abs(p.x - x) < 0.01 && Math.abs(p.y - z) < 0.01)
    if (held[i] === '1') continue
    b.box(0.06, 0.62, 0.06, x - sx * 0.46, h - 0.56, z, P.woodDark, [0, 0, sx * Math.PI / 4]).box(0.06, 0.62, 0.06, x, h - 0.56, z - sz * 0.46, P.woodDark, [-sz * Math.PI / 4, 0, 0])
  }
}
/** On a deck, with a railing and a bench on every side but the front. */
const gazebo: Make = (b, w, d, h, g, held) => {
  terrace(b, w, d, 0.07, g, '')
  canopy(b, w, d, h, g, held)
  const spots = postSpots(w, d).map((p, i) => ({ ...p, held: held[i] === '1' })), top = 0.92
  const side = (of: (p: Pt) => boolean, along: (p: Pt) => number, box: (u: number, y: number, long: number, high: number, deep: number) => void) => {
    const row = spots.filter(of).sort((p, q) => along(p) - along(q))
    row.slice(1).forEach((q, i) => {
      const p = row[i]!, a = along(p) + POST / 2, long = along(q) - POST / 2 - a, n = Math.min(12, Math.round(long / 0.22))
      if (p.held && q.held) return
      box(a + long / 2, top - 0.05, long, 0.05, 0.07)
      box(a + long / 2, 0.2, long, 0.04, 0.05)
      for (let k = 1; k < n; k++) box(a + (long * k) / n, 0.24, 0.03, top - 0.29, 0.03)
    })
  }
  side((p) => p.y < -d / 2 + 0.1, (p) => p.x, (u, y, long, high, deep) => b.box(long, high, deep, u, y, -d / 2 + POST / 2, P.woodPale))
  for (const s of [-1, 1]) side((p) => p.x * s > w / 2 - 0.1, (p) => p.y, (u, y, long, high, deep) => b.box(deep, high, long, s * (w / 2 - POST / 2), y, u, P.woodPale))
  b.box(w - 0.3, 0.05, 0.38, 0, 0.45, -d / 2 + 0.32, P.woodPale)
  for (const x of [-0.4, 0, 0.4]) b.box(0.06, 0.38, 0.32, x * w, 0.07, -d / 2 + 0.32, P.woodDark)
}

const gardenTable: Make = (b, w, d, h) => {
  const n = Math.max(1, Math.round(d / 0.11))
  for (let i = 0; i < n; i++) b.box(w, 0.025, d / n - 0.015, 0, h - 0.025, -d / 2 + ((i + 0.5) * d) / n, P.woodPale)
  frame(b, w - 0.1, d - 0.1, 0.03, 0.04, h - 0.065, P.dark)
  legs(b, w - 0.1, d - 0.1, h - 0.065, 0.04, P.dark)
}

const solar: Make = (b, w, d, h) => {
  const cols = Math.max(1, Math.round(w / 1.13))
  const rows = Math.max(1, Math.round(d / 1.75))
  const pw = w / cols - 0.06
  const pd = d / rows - 0.06
  const nz = Math.max(1, Math.round((pd / pw) * 6))
  b.box(w, h * 0.8, d, 0, 0, 0, P.steel)
  for (let c = 0; c < cols; c++) {
    for (let r = 0; r < rows; r++) {
      const x = -w / 2 + ((c + 0.5) * w) / cols
      const z = -d / 2 + ((r + 0.5) * d) / rows
      b.box(pw, h * 0.15, pd, x, h * 0.8, z, P.pv)
      for (let i = 1; i < 6; i++) b.box(0.015, h * 0.2, pd, x - pw / 2 + (i * pw) / 6, h * 0.8, z, P.pvLine)
      for (let i = 1; i < nz; i++) b.box(pw, h * 0.2, 0.015, x, h * 0.8, z - pd / 2 + (i * pd) / nz, P.pvLine)
    }
  }
}

const battery: Make = (b, w, d, h) => {
  b.box(w * 0.9, 0.06, d * 0.8, 0, 0, 0, P.dark)
  b.box(w, h - 0.06, d - 0.035, 0, 0.06, -0.0175, P.metal)
  b.box(w - 0.05, h - 0.12, 0.03, 0, 0.09, d / 2 - 0.02, P.white)
  b.box(0.025, h * 0.18, 0.01, w * 0.36, h * 0.62, d / 2 - 0.005, P.leaf)
}

const inverter: Make = (b, w, d, h) => {
  b.box(w, h, d - 0.035, 0, 0, -0.0175, P.metal)
  b.box(w - 0.04, h * 0.58, 0.03, 0, h * 0.38, d / 2 - 0.02, P.white)
  b.box(w * 0.34, h * 0.14, 0.01, 0, h * 0.68, d / 2 - 0.005, P.dark)
  rodZ(b, 0.04, 0.035, -w * 0.26, h * 0.19, d / 2 - 0.035, P.dark, 8)
  for (let i = 0; i < 3; i++) b.box(0.02, h * 0.22, 0.02, w * (0.1 + i * 0.12), h * 0.08, d / 2 - 0.025, P.steel)
}

const evCharger: Make = (b, w, d, h) => {
  const y = h * 0.6
  b.box(w * 0.9, 0.03, d, 0, 0, 0, P.dark)
  b.box(w * 0.4, y, d * 0.5, 0, 0, -d * 0.1, P.metal)
  b.box(w, h - y, d - 0.02, 0, y, -0.01, P.white)
  b.box(w * 0.7, (h - y) * 0.3, 0.02, 0, y + (h - y) * 0.55, d / 2 - 0.01, P.dark)
  b.add(new THREE.TorusGeometry(w * 0.36, 0.015, 6, 12, Math.PI).scale(1, 2.4, 1), P.black, 0, y, d / 2 - 0.02, [0, 0, Math.PI])
}

const heatPump: Make = (b, w, d, h) => {
  const z = d / 2 - 0.03
  const r = Math.min(h - 0.08, w * 0.7) * 0.4
  const cx = -w * 0.14
  const cy = 0.08 + (h - 0.08) / 2
  for (const s of [-1, 1]) b.box(0.08, 0.08, d * 0.9, s * w * 0.35, 0, 0, P.dark)
  b.box(w, h - 0.08, d - 0.03, 0, 0.08, -0.015, P.white)
  rodZ(b, r, 0.015, cx, cy, z, P.steel, 16)
  rodZ(b, r - 0.03, 0.02, cx, cy, z, P.dark, 16)
  rodZ(b, r * 0.25, 0.03, cx, cy, z, P.metal, 8)
  for (let i = 0; i < 4; i++) b.add(new THREE.BoxGeometry(2 * r - 0.06, 0.015, 0.008), P.metal, cx, cy, z + 0.024, [0, 0, (i * Math.PI) / 4])
  for (let i = 0; i < 5; i++) b.box(w * 0.14, 0.02, 0.01, w * 0.36, cy - 0.15 + i * 0.07, z + 0.005, P.metal)
}

const electricPanel: Make = (b, w, d, h) => {
  const eh = Math.min(0.7, h * 0.5)
  const y = h - eh
  b.box(w * 0.3, y, d * 0.5, 0, 0, -d * 0.25, P.metal)
  b.box(w, eh, d - 0.025, 0, y, -0.0125, P.steel)
  b.box(w - 0.04, eh - 0.04, 0.02, 0, y + 0.02, d / 2 - 0.015, P.white)
  b.box(w * 0.6, eh * 0.14, 0.01, 0, y + eh * 0.6, d / 2 - 0.005, P.glassDark)
  b.box(0.02, 0.06, 0.01, w / 2 - 0.05, y + eh * 0.4, d / 2 - 0.005, P.dark)
}

const MODELS: Record<ItemKind, Make> = {
  bed_double: bed,
  bed_single: bed,
  crib,
  nightstand: chest(1, 2),
  wardrobe,
  dresser: chest(2, 3),
  desk,
  office_chair: officeChair,
  sofa: seating(P.fabricDark, P.fabric),
  sofa_corner: sofaCorner,
  armchair: seating(P.fabricWarm, P.linen),
  coffee_table: coffeeTable,
  tv,
  bookshelf,
  fireplace,
  piano,
  rug,
  plant,
  dining_table: diningTable,
  round_table: roundTable,
  chair,
  counter: counter(1),
  island: counter(3),
  sink,
  stove,
  fridge,
  dishwasher,
  bathtub,
  shower,
  toilet,
  washbasin,
  washing_machine: laundry(P.steel),
  dryer: laundry(P.dark),
  boiler,
  radiator,
  stairs,
  car,
  tree,
  bush,
  pool,
  pond,
  fountain,
  terrace,
  gazebo,
  canopy,
  garden_table: gardenTable,
  solar,
  battery,
  inverter,
  ev_charger: evCharger,
  heat_pump: heatPump,
  electric_panel: electricPanel,
}

const cache = new Map<string, ItemModel>()

/** Cached by kind and size: same kind + same w/d/h returns the same object (geometries are shared). Unknown kinds get a plain box. */
export function itemModel(kind: string, w: number, d: number, h: number, /** Posts that walls stand in for, see `Shelter`. */ held = ''): ItemModel {
  // The largest the editor allows: a bookshelf of a kilometre would keep every browser of the home busy with its books.
  ;[w, d, h] = [Math.min(w, 60), Math.min(d, 60), Math.min(h, 10)]
  const key = `${kind}:${w}:${d}:${h}:${held}`
  let model = cache.get(key)
  if (!model) {
    // Every step of a size makes a new one. What is still shown is sent to the graphics card again.
    if (cache.size > 300) cache.forEach((old) => (old.solid.dispose(), old.glass?.dispose())), cache.clear()
    const b = new Builder()
    const glass = new Builder()
    if (Object.hasOwn(MODELS, kind)) MODELS[kind as ItemKind](b, w, d, h, glass, held)
    else b.box(w, h, d, 0, 0, 0, P.stone)
    model = glass.empty ? { solid: b.build() } : { solid: b.build(), glass: glass.build() }
    cache.set(key, model)
  }
  return model
}
