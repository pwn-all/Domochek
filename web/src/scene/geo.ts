// Extrusions of plan polygons: floors, slabs, wall pieces, sectors. Plan (x, y) is (x, height, y) in 3D.
import * as THREE from 'three'
import { polygonArea } from '../lib/geometry'
import type { Pt } from '../lib/types'

type V3 = [number, number, number]
const v2 = (p: Pt) => new THREE.Vector2(p.x, p.y)

export class Mesher {
  private pos: number[] = []
  private nor: number[] = []
  private col: number[] = []
  private uv: number[] = []
  private base: number[] = []

  /** A triangle facing `n`; uv is the plan position in metres. */
  tri(a: V3, b: V3, c: V3, n: V3, color: THREE.Color, base = 0) {
    const ux = b[0] - a[0], uy = b[1] - a[1], uz = b[2] - a[2], vx = c[0] - a[0], vy = c[1] - a[1], vz = c[2] - a[2]
    const facing = (uy * vz - uz * vy) * n[0] + (uz * vx - ux * vz) * n[1] + (ux * vy - uy * vx) * n[2]
    for (const p of facing >= 0 ? [a, b, c] : [a, c, b]) {
      this.pos.push(...p)
      this.nor.push(...n)
      this.col.push(color.r, color.g, color.b)
      this.uv.push(p[0], p[2])
      this.base.push(base)
    }
  }

  /** Horizontal polygon at height y, facing up or down. */
  cap(poly: Pt[], y: number, up: boolean, color: THREE.Color, base = 0, holes: Pt[][] = []) {
    const all = [poly, ...holes].flat()
    for (const f of THREE.ShapeUtils.triangulateShape(poly.map(v2), holes.map((h) => h.map(v2)))) {
      const [a, b, c] = f.map((i) => all[i]!) as [Pt, Pt, Pt]
      this.tri([a.x, y, a.y], [b.x, y, b.y], [c.x, y, c.y], [0, up ? 1 : -1, 0], color, base)
    }
  }

  /** Vertical faces along the polygon's edges, facing out (or into a hole when `inward`). An edge without a colour gets no face. */
  sides(poly: Pt[], y0: number, y1: number, color: (mid: Pt, n: Pt) => THREE.Color | null, base = 0, inward = false) {
    const sign = Math.sign(polygonArea(poly)) * (inward ? -1 : 1)
    poly.forEach((a, i) => {
      const b = poly[(i + 1) % poly.length]!
      const l = Math.hypot(b.x - a.x, b.y - a.y)
      if (l < 1e-6) return
      const n = { x: ((b.y - a.y) / l) * sign, y: (-(b.x - a.x) / l) * sign }
      const c = color({ x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 }, n)
      if (!c) return
      const n3: V3 = [n.x, 0, n.y]
      this.tri([a.x, y0, a.y], [b.x, y0, b.y], [b.x, y1, b.y], n3, c, base)
      this.tri([a.x, y0, a.y], [b.x, y1, b.y], [a.x, y1, a.y], n3, c, base)
    })
  }

  build(): THREE.BufferGeometry {
    const g = new THREE.BufferGeometry()
    g.setAttribute('position', new THREE.Float32BufferAttribute(this.pos, 3))
    g.setAttribute('normal', new THREE.Float32BufferAttribute(this.nor, 3))
    g.setAttribute('color', new THREE.Float32BufferAttribute(this.col, 3))
    g.setAttribute('uv', new THREE.Float32BufferAttribute(this.uv, 2))
    g.setAttribute('aBase', new THREE.Float32BufferAttribute(this.base, 1))
    return g
  }
}

const WHITE = new THREE.Color(1, 1, 1)
/** A flat, upward-facing polygon with plan-metre uvs. */
export function flatGeometry(poly: Pt[], y = 0, holes: Pt[][] = []): THREE.BufferGeometry {
  const m = new Mesher()
  m.cap(poly, y, true, WHITE, 0, holes)
  return m.build()
}

/** Moves every edge outwards by d (inwards when negative), keeping corners mitred. */
export function offsetPolygon(poly: Pt[], d: number): Pt[] {
  const sign = Math.sign(polygonArea(poly)) || 1
  const normal = (a: Pt, b: Pt): Pt => {
    const l = Math.hypot(b.x - a.x, b.y - a.y) || 1
    return { x: ((b.y - a.y) / l) * sign, y: (-(b.x - a.x) / l) * sign }
  }
  return poly.map((p, i) => {
    const n1 = normal(poly[(i - 1 + poly.length) % poly.length]!, p), n2 = normal(p, poly[(i + 1) % poly.length]!)
    // The mitre lies along n1 + n2; its length keeps both edges d away (capped at sharp corners).
    const k = d / Math.max(0.25, 1 + n1.x * n2.x + n1.y * n2.y)
    return { x: p.x + (n1.x + n2.x) * k, y: p.y + (n1.y + n2.y) * k }
  })
}
