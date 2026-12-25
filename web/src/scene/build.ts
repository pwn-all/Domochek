// A tiny modelling kit: coloured primitives merged into one vertex-coloured geometry, so a model is one draw call.
import * as THREE from 'three'
import { mergeGeometries } from 'three/examples/jsm/utils/BufferGeometryUtils.js'

/** Muted model-maker's colours shared by furniture and devices. */
export const PAL = {
  wood: 0xc8ab88, woodDark: 0x7d6552, woodPale: 0xe2d3be,
  white: 0xf5f3f0, cream: 0xebe5de, linen: 0xe8e2da,
  fabric: 0xbdb3aa, fabricDark: 0x857a72, fabricWarm: 0xcdb8a4,
  metal: 0xb5afaa, steel: 0xd3cfcb, dark: 0x48413d, black: 0x2b2725,
  ceramic: 0xf8f7f5, water: 0xa9c4c6, stone: 0xbdb7b0, brick: 0xb08a76, terracotta: 0xd98a62,
  leaf: 0x9aa583, leafDark: 0x7d8a6a, trunk: 0x7a6556,
  car: 0xe4dfda, glassDark: 0x4d4844, rubber: 0x302c2a, pv: 0x2d2c33, pvLine: 0x7f7b80, red: 0xc9633f,
} as const

/** Euler angles in radians, applied around the primitive's anchor (its bottom centre). */
export type Rot = [rx: number, ry: number, rz: number]

const color = new THREE.Color()
const euler = new THREE.Euler()
const quat = new THREE.Quaternion()
const one = new THREE.Vector3(1, 1, 1)

/** Local frame of a model: origin on the floor under its centre, x = width, y = up, z = depth with the front at +z. */
export class Builder {
  private parts: THREE.BufferGeometry[] = []
  private base: THREE.Matrix4 | null = null

  /** `withBase` records each part's lowest y as `aBase`, which lets the wall cut drop parts that start above it. */
  constructor(private withBase = false) {}

  /** Following parts are built in a frame standing at (x, y, z), turned by ry. */
  at(x: number, y: number, z: number, ry = 0): this {
    this.base = new THREE.Matrix4().compose(new THREE.Vector3(x, y, z), new THREE.Quaternion().setFromEuler(new THREE.Euler(0, ry, 0)), one)
    return this
  }

  /** Any geometry, painted in one colour. The geometry is consumed. */
  add(geo: THREE.BufferGeometry, hex: number, x = 0, y = 0, z = 0, rot?: Rot): this {
    const g = geo.index ? geo.toNonIndexed() : geo
    g.deleteAttribute('uv')
    if (rot) g.applyMatrix4(new THREE.Matrix4().compose(new THREE.Vector3(x, y, z), quat.setFromEuler(euler.set(...rot)), one))
    else g.translate(x, y, z)
    if (this.base) g.applyMatrix4(this.base)
    color.setHex(hex)
    const n = g.getAttribute('position').count
    if (this.withBase) {
      g.computeBoundingBox()
      g.setAttribute('aBase', new THREE.BufferAttribute(new Float32Array(n).fill(g.boundingBox!.min.y), 1))
    }
    const c = new Float32Array(n * 3)
    for (let i = 0; i < n; i++) color.toArray(c, i * 3)
    g.setAttribute('color', new THREE.BufferAttribute(c, 3))
    this.parts.push(g)
    return this
  }

  /** Box of size w × h × d standing on (x, y, z): y is its bottom. */
  box(w: number, h: number, d: number, x: number, y: number, z: number, hex: number, rot?: Rot): this {
    return this.add(new THREE.BoxGeometry(w, h, d).translate(0, h / 2, 0), hex, x, y, z, rot)
  }

  /** Upright cylinder or cone (rTop ≠ rBottom) standing on (x, y, z). */
  cyl(rTop: number, rBottom: number, h: number, x: number, y: number, z: number, hex: number, segments = 12, rot?: Rot): this {
    return this.add(new THREE.CylinderGeometry(rTop, rBottom, h, segments).translate(0, h / 2, 0), hex, x, y, z, rot)
  }

  /** Faceted ellipsoid with radii rx, ry, rz centred on (x, y, z). */
  ball(rx: number, ry: number, rz: number, x: number, y: number, z: number, hex: number, detail = 1): this {
    return this.add(new THREE.IcosahedronGeometry(1, detail).scale(rx, ry, rz), hex, x, y, z)
  }

  get empty() {
    return this.parts.length === 0
  }

  build(): THREE.BufferGeometry {
    const g = mergeGeometries(this.parts)
    this.parts.forEach((p) => p.dispose())
    this.parts = []
    return g
  }
}
