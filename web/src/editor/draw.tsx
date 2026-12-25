// The plan itself, in metres inside the canvas's world group. `px` is the size of one screen pixel in metres,
// for the few things (text, handles) that must not scale with the zoom.
import { motion } from 'motion/react'
import { memo } from 'react'
import {
  type Contour, contours, deg, dist, distToSegment, footprints, labelPoint, lerp, placementPose, pointInPolygon, pointOnWall,
  polygonArea, houseWalls, wallDir, wallLength, wallNormal, wallOutline,
} from '../lib/geometry'
import type { Lang } from '../i18n'
import type { Level, Opening, Pt, Wall } from '../lib/types'
import type { Sel } from './ops'
import { postsOf } from '../lib/fence'
import { metres, sqm, t } from './strings'
import { ItemSymbol } from './symbols'

export const pts = (poly: Pt[]) => poly.map((p) => `${p.x},${p.y}`).join(' ')
const add = (p: Pt, v: Pt, k = 1): Pt => ({ x: p.x + v.x * k, y: p.y + v.y * k })

/** Wall bodies as one path: mitred at the corners, cut open at doors and windows, wound one way so they merge without seams. */
function wallPath(level: Level, walls: Wall[]): string {
  const polys: Pt[][] = []
  for (const w of walls) {
    const [al, a, ar, br, b, bl] = wallOutline(w, walls) as [Pt, Pt, Pt, Pt, Pt, Pt]
    const n = wallNormal(w), h = w.thickness / 2
    const left = (o: number) => add(pointOnWall(w, o), n, h), right = (o: number) => add(pointOnWall(w, o), n, -h)
    let start: Pt[] = [al, a, ar]
    for (const o of level.openings.filter((o) => o.wallId === w.id).sort((x, y) => x.offset - y.offset)) {
      const s = o.offset - o.width / 2, e = o.offset + o.width / 2
      polys.push([...start, right(s), left(s)])
      start = [left(e), right(e)]
    }
    polys.push([...start, br, b, bl])
  }
  return polys.map((p) => 'M' + pts(polygonArea(p) < 0 ? [...p].reverse() : p) + 'Z').join('')
}

export const Walls = memo(function Walls({ level, below }: { level: Level; below?: boolean }) {
  const fences = below ? [] : level.walls.filter((w) => w.fence)
  return (
    <>
      {fences.length > 0 && <path className="pe-fence" d={wallPath(level, fences) + fences.flatMap((w) => postsOf(w, level.openings).map((u) => { const c = pointOnWall(w, u); return `M${c.x - 0.12} ${c.y - 0.12}h0.24v0.24h-0.24Z` })).join('')} />}
      <path className={below ? 'pe-below' : 'pe-wall'} d={wallPath(level, houseWalls(level.walls))} />
    </>
  )
})

const frame = (w: Wall, offset: number) => {
  const c = pointOnWall(w, offset), d = wallDir(w)
  return `translate(${c.x} ${c.y}) rotate(${deg(Math.atan2(d.y, d.x))})`
}

/** Door with its swing, window with its glass line, garage door: drawn along x, the wall's left face at -y. */
export function OpeningSymbol({ o, wall, state }: { o: Opening; wall: Wall; state?: 'ok' | 'bad' | 'selected' }) {
  const hw = o.width / 2, h = wall.thickness / 2
  const leaf = (hinge: number, len: number, dir: 1 | -1) => (
    <>
      <line x1={hinge} y1={-h} x2={hinge} y2={-h - len} className="pe-leaf" />
      <path d={`M${hinge} ${-h - len}A${len} ${len} 0 0 ${dir > 0 ? 1 : 0} ${hinge + dir * len} ${-h}`} className="pe-swing" />
    </>
  )
  return (
    <g transform={frame(wall, o.offset)} className="pe-opening" data-state={state}>
      <rect x={-hw} y={-h} width={o.width} height={h * 2} className="pe-gap" />
      {o.kind === 'window' && <line x1={-hw} y1={0} x2={hw} y2={0} />}
      {o.kind === 'garage' && <line x1={-hw} y1={0} x2={hw} y2={0} className="pe-dash" />}
      {o.kind === 'door' && <g transform={`scale(${o.hinge ?? 1} ${o.side ?? 1})`}>{o.width >= 1.4 ? <>{leaf(-hw, hw, 1)}{leaf(hw, hw, -1)}</> : leaf(-hw, o.width, 1)}</g>}
    </g>
  )
}

export const Openings = memo(function Openings({ level }: { level: Level }) {
  return level.openings.map((o) => {
    const wall = level.walls.find((w) => w.id === o.wallId)
    return wall && <OpeningSymbol key={o.id} o={o} wall={wall} />
  })
})

/** The middle of the room when that is a good place for a label, otherwise the roomiest spot. */
function labelSpot(poly: Pt[]): Pt {
  const c = { x: poly.reduce((s, p) => s + p.x, 0) / poly.length, y: poly.reduce((s, p) => s + p.y, 0) / poly.length }
  const clear = (p: Pt) => Math.min(...poly.map((a, i) => distToSegment(p, a, poly[(i + 1) % poly.length]!)))
  const roomy = labelPoint(poly)
  return pointInPolygon(c, poly) && clear(c) > clear(roomy) * 0.7 ? c : roomy
}

/** Unnamed contours are keyed by position in the list: their ids change with every move of a wall, and a new key replays the fade-in. */
const roomKey = (c: Contour, i: number) => (c.label ? c.id : 'u' + i)

export const Rooms = memo(function Rooms({ level }: { level: Level }) {
  return contours(level).map((c, i) => (
    <motion.polygon key={roomKey(c, i)} className="pe-room" data-type={c.label?.type} points={pts(c.polygon)} initial={{ opacity: 0 }} animate={{ opacity: 1 }} transition={{ duration: 0.35 }} />
  ))
})

export const RoomLabels = memo(function RoomLabels({ level, px }: { level: Level; px: number; lang: Lang }) {
  return contours(level).map((c, i) => {
    const at = labelSpot(c.polygon)
    const xs = c.polygon.map((p) => p.x), name = c.label?.name ?? t('nameRoom')
    const room = (Math.max(...xs) - Math.min(...xs)) / px
    if (room < 44) return null
    return (
      <g key={roomKey(c, i)} transform={`translate(${at.x} ${at.y}) scale(${px})`} className="pe-label" data-unnamed={!c.label || undefined}>
        <text y={room < 72 ? 4 : -2}>{room < name.length * 7.5 ? name.slice(0, Math.max(3, Math.floor(room / 8))) + '…' : name}</text>
        {room >= 72 && <text y={13} className="pe-area">{sqm(c.area)}</text>}
      </g>
    )
  })
})

const FLAT = new Set(['rug', 'terrace', 'pool', 'pond', 'gazebo', 'canopy'])

export const Items = memo(function Items({ level }: { level: Level }) {
  // What lies on the floor is drawn first so furniture stands on it.
  const sorted = [...level.items].sort((a, b) => +FLAT.has(b.kind) - +FLAT.has(a.kind))
  return sorted.map((it) => (
    <g key={it.id} transform={`translate(${it.x} ${it.y}) rotate(${it.rot})`} data-kind={it.kind}>
      <ItemSymbol kind={it.kind} w={it.w} d={it.d} />
    </g>
  ))
})

export const Placements = memo(function Placements({ level, px }: { level: Level; px: number }) {
  return level.placements.map((p) => {
    const at = placementPose(level, p)
    return at && (
      <g key={p.id} transform={`translate(${at.x} ${at.y}) rotate(${at.rot}) scale(${px})`} className="pe-device">
        {p.kind === 'camera' && <path d="M0 0L-9 16A18 18 0 0 0 9 16Z" className="pe-cone" />}
        <circle r={4.5} />
      </g>
    )
  })
})

/** A dimension line from a to b, pushed `off` metres aside along `n`. */
function Dim({ a, b, n, off, px, strong }: { a: Pt; b: Pt; n: Pt; off: number; px: number; strong?: boolean }) {
  const p = add(a, n, off), q = add(b, n, off), m = lerp(p, q, 0.5)
  let ang = deg(Math.atan2(q.y - p.y, q.x - p.x))
  if (ang > 90 || ang <= -90) ang += 180
  const u = { x: (q.x - p.x) / (dist(p, q) || 1), y: (q.y - p.y) / (dist(p, q) || 1) }
  const tick = (c: Pt) => {
    const s = { x: (u.x + n.x) * 4 * px, y: (u.y + n.y) * 4 * px }
    return <line x1={c.x - s.x} y1={c.y - s.y} x2={c.x + s.x} y2={c.y + s.y} />
  }
  return (
    <g className="pe-dim" data-strong={strong || undefined}>
      <line x1={p.x} y1={p.y} x2={q.x} y2={q.y} />
      {tick(p)}{tick(q)}
      <text transform={`translate(${m.x} ${m.y}) rotate(${ang}) scale(${px})`} y={-5}>{metres(dist(a, b))}</text>
    </g>
  )
}

/** Overall sizes along the outside of each building, and the length of the selected wall. */
export const Dims = memo(function Dims({ level, px, wallId }: { level: Level; px: number; wallId?: string; lang: Lang }) {
  const wall = level.walls.find((w) => w.id === wallId)
  // Opposite sides of a box say the same thing: each length is written once per direction.
  const seen = new Set<string>()
  return (
    <>
      {footprints(level).flatMap((poly, k) =>
        poly.map((a, i) => {
          const b = poly[(i + 1) % poly.length]!, l = dist(a, b)
          const key = `${Math.round(l * 100)}/${(Math.round(deg(Math.atan2(b.y - a.y, b.x - a.x))) + 360) % 180}`
          if (l / px < 64 || seen.has(key)) return null
          const n = { x: (b.y - a.y) / l, y: -(b.x - a.x) / l }
          const out = pointInPolygon(add(lerp(a, b, 0.5), n, 0.05), poly) ? { x: -n.x, y: -n.y } : n
          // The selected wall gets its own, stronger line; do not write the same length twice.
          if (wall && distToSegment(a, wall.a, wall.b) < 0.01 && distToSegment(b, wall.a, wall.b) < 0.01) return null
          seen.add(key)
          return <Dim key={`${k}-${i}`} a={a} b={b} n={out} off={0.2 + 26 * px} px={px} />
        }))}
      {wall && wallLength(wall) / px > 40 && <Dim a={wall.a} b={wall.b} n={wallNormal(wall)} off={wall.thickness / 2 + 14 * px} px={px} strong />}
    </>
  )
})

/** Outline and handles of whatever is selected. */
export function Selection({ level, sel, px }: { level: Level; sel: Sel; px: number }) {
  switch (sel.type) {
    case 'wall': {
      const w = level.walls.find((w) => w.id === sel.id)
      return w && (
        <g className="pe-sel">
          <polygon points={pts(wallOutline(w, level.walls))} />
          <circle className="pe-handle" cx={w.a.x} cy={w.a.y} r={6 * px} />
          <circle className="pe-handle" cx={w.b.x} cy={w.b.y} r={6 * px} />
        </g>
      )
    }
    case 'opening': {
      const o = level.openings.find((o) => o.id === sel.id), w = o && level.walls.find((w) => w.id === o.wallId)
      return o && w && <OpeningSymbol o={o} wall={w} state="selected" />
    }
    case 'item': {
      const it = level.items.find((i) => i.id === sel.id)
      return it && (
        <g className="pe-sel" transform={`translate(${it.x} ${it.y}) rotate(${it.rot})`}>
          <rect x={-it.w / 2} y={-it.d / 2} width={it.w} height={it.d} />
          <line x1={0} y1={it.d / 2} x2={0} y2={it.d / 2 + ROTATE_ARM * px} />
          <circle className="pe-handle" cx={0} cy={it.d / 2 + ROTATE_ARM * px} r={7 * px} />
        </g>
      )
    }
    case 'placement': {
      const p = level.placements.find((p) => p.id === sel.id), at = p && placementPose(level, p)
      return at && <circle className="pe-sel" cx={at.x} cy={at.y} r={10 * px} />
    }
    case 'room': {
      const c = contours(level).find((c) => c.id === sel.id)
      return c && <polygon className="pe-sel pe-sel-room" points={pts(c.polygon)} />
    }
  }
}

/** Screen pixels from an item's front edge to its rotate handle. */
export const ROTATE_ARM = 26
