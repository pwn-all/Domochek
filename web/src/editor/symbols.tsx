// Plan symbols for everything in CATALOG, drawn in metres around the item's centre: back at -d/2, front at +d/2.
// Stroke width and colours come from CSS (.pe-sym), so the same drawing serves the plan and the palette.
import type { ReactNode } from 'react'
import type { ItemKind } from '../lib/catalog'
import { POND } from '../lib/geometry'
import { postSpots } from '../scene/shelter'
import { isCatalogKind } from './ops'

const box = (w: number, d: number, r = 0.03) => <rect x={-w / 2} y={-d / 2} width={w} height={d} rx={Math.min(r, w / 2, d / 2)} />
const rect = (x: number, y: number, w: number, h: number, r = 0) => <rect x={x} y={y} width={w} height={h} rx={r} />
const line = (x1: number, y1: number, x2: number, y2: number) => <line x1={x1} y1={y1} x2={x2} y2={y2} />
const oval = (cx: number, cy: number, rx: number, ry = rx) => <ellipse cx={cx} cy={cy} rx={rx} ry={ry} />
/** n lines across the box, evenly spaced; `along` 'x' draws vertical lines. */
const stripes = (w: number, d: number, n: number, along: 'x' | 'y') =>
  Array.from({ length: n }, (_, i) => {
    const t = (i + 1) / (n + 1) - 0.5
    return along === 'x' ? <line key={i} x1={t * w} y1={-d / 2} x2={t * w} y2={d / 2} /> : <line key={i} x1={-w / 2} y1={t * d} x2={w / 2} y2={t * d} />
  })
const bed = (w: number, d: number, pillows: number) => (
  <>
    {box(w, d, 0.05)}
    {Array.from({ length: pillows }, (_, i) => {
      const pw = w / pillows
      return <rect key={i} x={-w / 2 + pw * i + pw * 0.12} y={-d / 2 + 0.1} width={pw * 0.76} height={0.38} rx={0.08} />
    })}
    {line(-w / 2, -d / 2 + 0.62, w / 2, -d / 2 + 0.62)}
    <path d={`M${w / 2} ${-d / 2 + 0.62}L${w / 2 - 0.3} ${-d / 2 + 0.92}L${w / 2} ${-d / 2 + 0.92}`} />
  </>
)
const seat = (w: number, d: number, cushions: number) => {
  const arm = Math.min(0.18, w * 0.16), back = Math.min(0.22, d * 0.28)
  return (
    <>
      {box(w, d, 0.08)}
      {rect(-w / 2, -d / 2, w, back, 0.06)}
      {rect(-w / 2, -d / 2 + back, arm, d - back, 0.06)}
      {rect(w / 2 - arm, -d / 2 + back, arm, d - back, 0.06)}
      {Array.from({ length: cushions - 1 }, (_, i) => {
        const x = -w / 2 + arm + ((w - 2 * arm) * (i + 1)) / cushions
        return <line key={i} x1={x} y1={-d / 2 + back} x2={x} y2={d / 2} />
      })}
    </>
  )
}
const machine = (w: number, d: number, inner: ReactNode) => (
  <>
    {box(w, d)}
    {line(-w / 2, d / 2 - 0.08, w / 2, d / 2 - 0.08)}
    {inner}
  </>
)

const SYMBOLS: Record<ItemKind, (w: number, d: number) => ReactNode> = {
  bed_double: (w, d) => bed(w, d, 2),
  bed_single: (w, d) => bed(w, d, 1),
  crib: (w, d) => <>{box(w, d, 0.06)}{rect(-w / 2 + 0.06, -d / 2 + 0.06, w - 0.12, d - 0.12, 0.04)}{rect(-w * 0.25, -d / 2 + 0.14, w * 0.5, 0.22, 0.06)}</>,
  nightstand: (w, d) => <>{box(w, d)}{oval(0, 0, Math.min(w, d) * 0.28)}{oval(0, 0, 0.02)}</>,
  wardrobe: (w, d) => <>{box(w, d, 0)}{line(-w / 2, -d / 2, w / 2, d / 2)}{line(-w / 2, d / 2, w / 2, -d / 2)}{line(0, -d / 2, 0, d / 2)}</>,
  dresser: (w, d) => <>{box(w, d)}{line(-w / 2, d / 2 - 0.07, w / 2, d / 2 - 0.07)}{line(0, d / 2 - 0.07, 0, d / 2)}{oval(-w / 4, d / 2 - 0.035, 0.015)}{oval(w / 4, d / 2 - 0.035, 0.015)}</>,
  desk: (w, d) => <>{box(w, d)}{rect(-w / 2 + 0.08, -d / 2 + 0.08, w * 0.3, d * 0.5, 0.02)}{line(w / 2 - 0.38, -d / 2, w / 2 - 0.38, d / 2)}</>,
  office_chair: (w, d) => <>{oval(0, 0.03, w * 0.38, d * 0.38)}<path d={`M${-w * 0.42} ${-d * 0.12}A${w * 0.45} ${d * 0.42} 0 0 1 ${w * 0.42} ${-d * 0.12}`} />{line(-w * 0.45, 0, -w * 0.45, d * 0.25)}{line(w * 0.45, 0, w * 0.45, d * 0.25)}</>,
  sofa: (w, d) => seat(w, d, 3),
  sofa_corner: (w, d) => {
    const s = Math.min(0.95, d * 0.55, w * 0.45), x0 = -w / 2, y0 = -d / 2, b = 0.22
    return (
      // The return comes forward on the right, as in the house.
      <g transform="scale(-1 1)">
        <path d={`M${x0} ${y0}H${w / 2}V${y0 + s}H${x0 + s}V${d / 2}H${x0}Z`} strokeLinejoin="round" />
        <path d={`M${w / 2} ${y0 + b}H${x0 + b}V${d / 2}`} className="pe-nofill" />
        {line(x0 + s, y0 + b, x0 + s, y0 + s)}
        {line(x0 + s + (w - s) / 2, y0 + b, x0 + s + (w - s) / 2, y0 + s)}
        {line(x0 + b, y0 + s + (d - s) / 2, x0 + s, y0 + s + (d - s) / 2)}
      </g>
    )
  },
  armchair: (w, d) => seat(w, d, 1),
  coffee_table: (w, d) => <>{box(w, d, 0.08)}{rect(-w / 2 + 0.07, -d / 2 + 0.07, w - 0.14, d - 0.14, 0.04)}</>,
  tv: (w, d) => <>{box(w, d)}{rect(-w * 0.42, -0.03, w * 0.84, 0.06, 0.02)}{line(0, -d / 2, 0, -0.03)}</>,
  bookshelf: (w, d) => <>{box(w, d, 0)}{stripes(w, d, 3, 'x')}{line(-w / 2, -d / 2 + 0.04, w / 2, -d / 2 + 0.04)}</>,
  fireplace: (w, d) => <>{box(w, d, 0)}<path d={`M${-w * 0.3} ${d / 2}L${-w * 0.2} ${-d * 0.2}H${w * 0.2}L${w * 0.3} ${d / 2}`} /><path className="pe-nofill" d={`M${-w * 0.08} ${d * 0.3}Q0 ${-d * 0.2} ${w * 0.03} ${d * 0.05}Q${w * 0.1} ${d * 0.15} ${w * 0.08} ${d * 0.3}`} /></>,
  piano: (w, d) => <>{box(w, d)}{rect(-w / 2 + 0.06, d / 2 - 0.2, w - 0.12, 0.16)}<g transform={`translate(0 ${d / 2 - 0.12})`}>{stripes(w - 0.12, 0.16, 13, 'x')}</g></>,
  rug: (w, d) => <>{box(w, d, 0.02)}<rect className="pe-dash" x={-w / 2 + 0.12} y={-d / 2 + 0.12} width={w - 0.24} height={d - 0.24} /></>,
  plant: (w, d) => (
    <>
      {oval(0, 0, w * 0.2, d * 0.2)}
      <path className="pe-nofill" d={Array.from({ length: 6 }, (_, i) => {
        const a = (i * Math.PI) / 3, x = Math.cos(a) * w * 0.5, y = Math.sin(a) * d * 0.5
        const n = a + 0.7, cx = Math.cos(n) * w * 0.32, cy = Math.sin(n) * d * 0.32
        return `M0 0Q${cx} ${cy} ${x} ${y}Q${cx * 0.5 + x * 0.3} ${cy * 0.5 + y * 0.3} 0 0`
      }).join('')} />
    </>
  ),
  dining_table: (w, d) => box(w, d, 0.06),
  round_table: (w, d) => <>{oval(0, 0, w / 2, d / 2)}{oval(0, 0, 0.04)}</>,
  chair: (w, d) => <>{rect(-w / 2, -d / 2 + 0.06, w, d - 0.06, 0.07)}{rect(-w / 2, -d / 2, w, 0.09, 0.04)}</>,
  counter: (w, d) => <>{box(w, d, 0)}{line(-w / 2, d / 2 - 0.04, w / 2, d / 2 - 0.04)}</>,
  island: (w, d) => <>{box(w, d, 0.02)}{rect(-w / 2 + 0.05, -d / 2 + 0.05, w - 0.1, d - 0.1)}</>,
  sink: (w, d) => <>{box(w, d, 0)}{rect(-w * 0.36, -d * 0.24, w * 0.72, d * 0.56, 0.06)}{oval(0, d * 0.04, 0.03)}{line(0, -d * 0.4, 0, -d * 0.12)}</>,
  stove: (w, d) => <>{box(w, d, 0)}{oval(-w / 4, -d / 4.4, 0.09)}{oval(w / 4, -d / 4.4, 0.07)}{oval(-w / 4, d / 5, 0.07)}{oval(w / 4, d / 5, 0.09)}{line(-w / 2, d / 2 - 0.06, w / 2, d / 2 - 0.06)}</>,
  fridge: (w, d) => <>{box(w, d)}{line(-w / 2, d / 2 - 0.07, w / 2, d / 2 - 0.07)}{line(-w / 2 + 0.06, d / 2 - 0.035, -w / 2 + 0.2, d / 2 - 0.035)}<path className="pe-nofill" d={`M0 ${-d * 0.3}V${d * 0.1}M${-w * 0.17} ${-d * 0.2}L${w * 0.17} 0M${w * 0.17} ${-d * 0.2}L${-w * 0.17} 0`} /></>,
  dishwasher: (w, d) => machine(w, d, <>{oval(0, -0.04, w * 0.3)}{line(-w * 0.3, -0.04, w * 0.3, -0.04)}{line(0, -0.04 - w * 0.3, 0, -0.04 + w * 0.3)}</>),
  bathtub: (w, d) => <>{box(w, d)}{rect(-w / 2 + 0.07, -d / 2 + 0.07, w - 0.14, d - 0.14, Math.min(w, d) * 0.3)}{oval(-w / 2 + 0.3, 0, 0.035)}</>,
  shower: (w, d) => <>{box(w, d, 0)}{line(-w / 2, -d / 2, w / 2, d / 2)}{line(-w / 2, d / 2, w / 2, -d / 2)}{oval(0, 0, 0.06)}</>,
  toilet: (w, d) => <>{rect(-w / 2, -d / 2, w, d * 0.28, 0.03)}{oval(0, d * 0.11, w * 0.45, d * 0.36)}{oval(0, d * 0.13, w * 0.28, d * 0.24)}</>,
  washbasin: (w, d) => <>{box(w, d, 0.05)}{oval(0, d * 0.06, w * 0.34, d * 0.3)}{oval(0, -d * 0.32, 0.025)}{oval(0, d * 0.06, 0.02)}</>,
  washing_machine: (w, d) => machine(w, d, <>{oval(0, -0.04, w * 0.32)}{oval(0, -0.04, w * 0.2)}</>),
  dryer: (w, d) => machine(w, d, <>{oval(0, -0.04, w * 0.32)}<path className="pe-nofill" d={`M${-w * 0.2} -0.04q${w * 0.1} ${-w * 0.14} ${w * 0.2} 0t${w * 0.2} 0`} /></>),
  boiler: (w, d) => <>{box(w, d, 0.04)}{oval(0, 0, Math.min(w, d) * 0.32)}<path className="pe-nofill" d={`M0 ${d * 0.2}C${-w * 0.2} ${d * 0.05} ${-w * 0.02} ${-d * 0.05} 0 ${-d * 0.2}C${w * 0.02} ${-d * 0.05} ${w * 0.2} ${d * 0.05} 0 ${d * 0.2}`} /></>,
  radiator: (w, d) => <>{box(w, d, 0.02)}{stripes(w, d, Math.max(3, Math.round(w / 0.1) - 1), 'x')}</>,
  stairs: (w, d) => (
    <>
      {box(w, d, 0)}
      {stripes(w, d, Math.max(3, Math.round(d / 0.27) - 1), 'y')}
      <path className="pe-nofill" d={`M0 ${d / 2 - 0.15}V${-d / 2 + 0.2}M${-w * 0.18} ${-d / 2 + 0.2 + w * 0.2}L0 ${-d / 2 + 0.2}L${w * 0.18} ${-d / 2 + 0.2 + w * 0.2}`} />
    </>
  ),
  car: (w, d) => (
    <>
      {box(w, d, w * 0.28)}
      <path d={`M${-w * 0.4} ${d * 0.16}Q0 ${d * 0.24} ${w * 0.4} ${d * 0.16}L${w * 0.36} ${d * 0.02}H${-w * 0.36}Z`} />
      <path d={`M${-w * 0.38} ${-d * 0.26}Q0 ${-d * 0.31} ${w * 0.38} ${-d * 0.26}L${w * 0.35} ${-d * 0.17}H${-w * 0.35}Z`} />
      {line(-w * 0.36, d * 0.02, -w * 0.35, -d * 0.17)}{line(w * 0.36, d * 0.02, w * 0.35, -d * 0.17)}
      {rect(-w / 2 - 0.1, d * 0.1, 0.1, 0.16, 0.04)}{rect(w / 2, d * 0.1, 0.1, 0.16, 0.04)}
    </>
  ),
  tree: (w, d) => {
    const n = 9, r = w / 2
    const edge = Array.from({ length: n }, (_, i) => {
      const a = (i / n) * 2 * Math.PI, b = ((i + 0.5) / n) * 2 * Math.PI, c = ((i + 1) / n) * 2 * Math.PI
      return `${i ? '' : `M${Math.cos(a) * r * 0.9} ${Math.sin(a) * (d / 2) * 0.9}`}Q${Math.cos(b) * r * 1.12} ${Math.sin(b) * (d / 2) * 1.12} ${Math.cos(c) * r * 0.9} ${Math.sin(c) * (d / 2) * 0.9}`
    }).join('')
    return <><path d={edge + 'Z'} />{oval(0, 0, w * 0.06)}<path className="pe-nofill" d={`M0 0L${r * 0.5} ${-d * 0.2}M0 0L${-r * 0.45} ${-d * 0.12}M0 0L${r * 0.1} ${d * 0.28}`} /></>
  },
  bush: (w, d) => <>{oval(-w * 0.14, d * 0.06, w * 0.36, d * 0.36)}{oval(w * 0.16, -d * 0.08, w * 0.34, d * 0.34)}{oval(0, d * 0.14, w * 0.3, d * 0.3)}</>,
  pool: (w, d) => (
    <>
      {box(w, d, 0.25)}
      {rect(-w / 2 + 0.25, -d / 2 + 0.25, w - 0.5, d - 0.5, 0.15)}
      <path className="pe-nofill" d={[-0.2, 0.2].map((y) => `M${-w * 0.25} ${y * d}q${w * 0.06} ${-d * 0.06} ${w * 0.125} 0t${w * 0.125} 0t${w * 0.125} 0t${w * 0.125} 0`).join('')} />
      {line(w / 2 - 0.25, -0.3, w / 2 + 0.05, -0.3)}{line(w / 2 - 0.25, 0.3, w / 2 + 0.05, 0.3)}
    </>
  ),
  pond: (w, d) => (
    <>
      <polygon points={POND.map((p) => `${p.x * w},${p.y * d}`).join(' ')} />
      <path className="pe-nofill" d={[-0.14, 0.12].map((y) => `M${-w * 0.2} ${y * d}q${w * 0.05} ${-d * 0.06} ${w * 0.1} 0t${w * 0.1} 0t${w * 0.1} 0t${w * 0.1} 0`).join('')} />
    </>
  ),
  fountain: (w, d) => <>{oval(0, 0, w / 2, d / 2)}{oval(0, 0, w * 0.4, d * 0.4)}{oval(0, 0, w * 0.17, d * 0.17)}{oval(0, 0, w * 0.04, d * 0.04)}</>,
  terrace: (w, d) => <>{box(w, d, 0)}{stripes(w, d, Math.max(3, Math.round(d / 0.3) - 1), 'y')}</>,
  gazebo: (w, d) => <>{box(w, d, 0)}{postSpots(w, d).map((p, i) => <g key={i}>{rect(p.x - 0.07, p.y - 0.07, 0.14, 0.14)}</g>)}<path className="pe-nofill pe-dash" d={w >= d ? `M${-w / 2} 0H${w / 2}` : `M0 ${-d / 2}V${d / 2}`} /></>,
  canopy: (w, d) => <>{box(w, d, 0)}{postSpots(w, d).map((p, i) => <g key={i}>{rect(p.x - 0.07, p.y - 0.07, 0.14, 0.14)}</g>)}<path className="pe-nofill pe-dash" d={`M${-w / 2} ${-d / 2}L${w / 2} ${d / 2}M${-w / 2} ${d / 2}L${w / 2} ${-d / 2}`} /></>,
  garden_table: (w, d) => <>{rect(-w / 2, -d * 0.3, w, d * 0.6, 0.04)}{rect(-w / 2 + 0.05, -d / 2, w - 0.1, d * 0.14, 0.03)}{rect(-w / 2 + 0.05, d / 2 - d * 0.14, w - 0.1, d * 0.14, 0.03)}</>,
  solar: (w, d) => <>{box(w, d, 0)}{stripes(w, d, Math.max(1, Math.round(w / 1.13) - 1), 'x')}{stripes(w, d, 5, 'y')}</>,
  battery: (w, d) => <>{box(w, d)}<path className="pe-nofill" d={`M${-w * 0.32} 0h${w * 0.16}M${-w * 0.24} ${-d * 0.25}v${d * 0.5}M${w * 0.16} 0h${w * 0.16}`} />{line(0, -d / 2, 0, d / 2)}</>,
  inverter: (w, d) => <>{box(w, d)}<path className="pe-nofill" d={`M${-w * 0.3} 0q${w * 0.075} ${-d * 0.7} ${w * 0.15} 0t${w * 0.15} 0t${w * 0.15} 0t${w * 0.15} 0`} /></>,
  ev_charger: (w, d) => <>{box(w, d)}{oval(0, 0, Math.min(w, d) * 0.3)}<path className="pe-nofill" d={`M${w * 0.2} ${d / 2}c0 ${d * 0.9} ${w * 0.5} ${d * 0.9} ${w * 0.5} ${d * 0.2}`} /></>,
  heat_pump: (w, d) => {
    const r = Math.min(w * 0.3, d * 0.42)
    return <>{box(w, d)}{oval(-w * 0.14, 0, r)}<path className="pe-nofill" d={`M${-w * 0.14 - r} 0h${2 * r}M${-w * 0.14} ${-r}v${2 * r}`} />{stripes(w * 0.2, d, 2, 'x').map((l, i) => <g key={i} transform={`translate(${w * 0.36} 0)`}>{l}</g>)}</>
  },
  electric_panel: (w, d) => <>{box(w, d, 0)}<path className="pe-nofill" d={`M${w * 0.06} ${-d * 0.4}L${-w * 0.1} ${d * 0.05}H${w * 0.08}L${-w * 0.06} ${d * 0.4}`} /></>,
}

/** The symbol for an item kind; kinds the catalogue does not know (a newer backend) get a plain box. */
export function ItemSymbol({ kind, w, d }: { kind: string; w: number; d: number }) {
  return <g className="pe-sym">{isCatalogKind(kind) ? SYMBOLS[kind](w, d) : box(w, d)}</g>
}
