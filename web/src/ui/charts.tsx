import { useId, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { locale, strings } from '../i18n'
import './charts.css'

const t = strings({
  en: { table: 'Show as table', chart: 'Show as chart', time: 'Time', empty: 'No data for this period yet' },
  ru: { table: 'Показать таблицей', chart: 'Показать графиком', time: 'Время', empty: 'За этот период данных пока нет' },
})

function useWidth() {
  const ref = useRef<HTMLDivElement>(null)
  const [w, set] = useState(0)
  useLayoutEffect(() => {
    const o = new ResizeObserver(([e]) => set(Math.round(e!.contentRect.width)))
    o.observe(ref.current!)
    return () => o.disconnect()
  }, [])
  return [ref, w] as const
}

/** Round tick values that cover the range. */
export function ticks(min: number, max: number, count = 4): number[] {
  // Averages of the same reading may differ by less than a step can add, and sums of costs by less than any number shows.
  if (max - min <= Math.max(1, Math.abs(min), Math.abs(max)) * 1e-9) (min -= 1), (max += 1)
  const raw = (max - min) / count, mag = 10 ** Math.floor(Math.log10(raw))
  const step = [1, 2, 2.5, 5, 10].map((m) => m * mag).find((s) => s >= raw)!
  const out: number[] = []
  for (let v = Math.floor(min / step) * step; ; v += step) {
    out.push(+v.toFixed(10))
    if (v >= max - step * 1e-6) return out
  }
}

/** Lines closer than the last digit that is shown would all have the same name. */
const once = (ys: number[], i: number, format: (v: number) => string) => (i && format(ys[i - 1]!) === format(ys[i]!) ? '' : format(ys[i]!))

/** Midnights or full hours inside the range, whichever leaves room for the labels. */
function timeTicks(from: number, to: number, width: number) {
  const room = Math.max(2, Math.floor(width / 64)), hours = (to - from) / 3.6e6
  const step = [1, 2, 3, 6, 12, 24, 48, 72, 168, 720].find((h) => hours / h <= room) ?? 2160
  const out: { t: number; text: string }[] = []
  const d = new Date(from)
  d.setMinutes(0, 0, 0)
  if (step >= 24) d.setHours(0)
  else d.setHours(Math.ceil(d.getHours() / step) * step)
  for (; +d <= to; step >= 24 ? (d.setDate(d.getDate() + step / 24), d.setHours(0)) : d.setHours(d.getHours() + step))
    if (+d >= from) {
      // Where the clocks go forward at midnight, a day begins at one.
      const midnight = step >= 24 || d.getHours() === 0
      out.push({ t: +d, text: d.toLocaleString(locale(), midnight ? { day: 'numeric', month: 'short' } : { hour: '2-digit', minute: '2-digit' }) })
    }
  return out
}

const H = 200, TOP = 10, BOTTOM = 24, LEFT = 44, RIGHT = 12

export interface LinePoint { t: number; v: number; min?: number; max?: number }
export interface LineSeries { name: string; color: string; points: LinePoint[] }

/** So often the hub writes down what is measured. */
export const HALF_HOUR = 1_800_000
/** One or more quantities of the same unit over time, with the min–max range as a wash behind a single line. */
export function LineChart({ series, from, to, format, zero, label, every }: { series: LineSeries[]; from: number; to: number; /** How far apart its points are where nothing is missing. */ every?: number; format: (v: number) => string; zero?: boolean; label: string }) {
  const [ref, width] = useWidth()
  const [hover, setHover] = useState<number | null>(null)
  const [table, setTable] = useState(false)
  const shown = series.filter((s) => s.points.length)
  const all = shown.flatMap((s) => s.points)
  const ys = useMemo(() => {
    if (!all.length) return [0, 1]
    const single = shown.length === 1
    const lo = Math.min(...all.map((p) => (single ? (p.min ?? p.v) : p.v))), hi = Math.max(...all.map((p) => (single ? (p.max ?? p.v) : p.v)))
    return ticks(zero ? Math.min(0, lo) : lo, hi)
  }, [series, zero])
  const x = (v: number) => LEFT + ((v - from) / (to - from)) * (width - LEFT - RIGHT)
  const y = (v: number) => H - BOTTOM - ((v - ys[0]!) / (ys.at(-1)! - ys[0]!)) * (H - TOP - BOTTOM)
  // A pause in the data stays a gap instead of a made-up straight line.
  const runs = (points: LinePoint[]) => {
    const step = every ?? Math.min(...points.slice(1).map((p, i) => p.t - points[i]!.t))
    return points.reduce<LinePoint[][]>((acc, p, i) => (i && p.t - points[i - 1]!.t <= step * 2.5 ? acc.at(-1)!.push(p) : acc.push([p]), acc), [])
  }
  const times = useMemo(() => [...new Set(all.map((p) => p.t))].sort((a, b) => a - b), [series])
  const at = (px: number) => {
    const v = from + ((px - LEFT) / (width - LEFT - RIGHT)) * (to - from)
    return times.reduce((best, x) => (Math.abs(x - v) < Math.abs(best - v) ? x : best), times[0]!)
  }
  const rows = hover === null ? [] : shown.map((s) => ({ s, p: s.points.find((p) => p.t === hover) })).filter((r) => r.p)
  const stamp = (v: number) => new Date(v).toLocaleString(locale(), { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' })
  return (
    <figure className="chart" ref={ref}>
      {!all.length ? <p className="chart-empty">{t('empty')}</p> : table ? (
        <Table head={[t('time'), ...shown.map((s) => s.name)]} rows={times.map((v) => [stamp(v), ...shown.map((s) => { const p = s.points.find((p) => p.t === v); return p ? format(p.v) : '—' })])} />
      ) : width > 0 && (
        <div className="plot">
          <svg width={width} height={H} role="img" aria-label={label} tabIndex={0}
            onPointerMove={(e) => setHover(at(e.clientX - e.currentTarget.getBoundingClientRect().left))} onPointerDown={(e) => setHover(at(e.clientX - e.currentTarget.getBoundingClientRect().left))}
            onPointerLeave={() => setHover(null)} onBlur={() => setHover(null)}
            onKeyDown={(e) => {
              const d = e.key === 'ArrowLeft' ? -1 : e.key === 'ArrowRight' ? 1 : 0
              if (!d) return
              e.preventDefault()
              const i = hover === null ? times.length - 1 : times.indexOf(hover) + d
              setHover(times[Math.max(0, Math.min(times.length - 1, i))]!)
            }}>
            {ys.map((v, i) => <g key={v}><line className="grid" x1={LEFT} x2={width - RIGHT} y1={y(v)} y2={y(v)} /><text className="tick" x={LEFT - 8} y={y(v) + 4} textAnchor="end">{once(ys, i, format)}</text></g>)}
            {timeTicks(from, to, width - LEFT - RIGHT).map((k) => <text key={k.t} className="tick" x={Math.max(LEFT + 14, Math.min(width - RIGHT - 18, x(k.t)))} y={H - 6} textAnchor="middle">{k.text}</text>)}
            {shown.map((s) => runs(s.points).map((run, i) => (
              <g key={s.name + i} style={{ color: s.color }}>
                {shown.length === 1 && run[0]!.min !== undefined && <path className="wash" d={`M${run.map((p) => `${x(p.t)},${y(p.max!)}`).join('L')}L${[...run].reverse().map((p) => `${x(p.t)},${y(p.min!)}`).join('L')}Z`} />}
                {run.length > 1 ? <path className="line" d={`M${run.map((p) => `${x(p.t)},${y(p.v)}`).join('L')}`} /> : <circle className="dot" cx={x(run[0]!.t)} cy={y(run[0]!.v)} r={4} />}
              </g>
            )))}
            {hover !== null && <line className="cross" x1={x(hover)} x2={x(hover)} y1={TOP} y2={H - BOTTOM} />}
            {rows.map(({ s, p }) => <circle key={s.name} className="dot" style={{ color: s.color }} cx={x(p!.t)} cy={y(p!.v)} r={4.5} />)}
          </svg>
          {hover !== null && rows.length > 0 && (
            <Tip x={x(hover)} width={width} title={stamp(hover)} rows={rows.map(({ s, p }) => ({ color: s.color, name: s.name, value: format(p!.v), ...(shown.length === 1 && p!.min !== undefined && p!.min !== p!.max && { extra: `${format(p!.min)} … ${format(p!.max!)}` }) }))} />
          )}
        </div>
      )}
      {all.length > 0 && <Foot series={series.length > 1 ? shown : []} table={table} setTable={setTable} />}
    </figure>
  )
}

export interface BarSeries { name: string; color: string; /** Drawn below the baseline. */ down?: boolean; /** `NaN` where there is nothing to tell. */ values: number[] }

/** Stacked columns per period. Series marked `down` (energy sent out) hang below zero, and so does what is negative itself, such as a price. */
export function BarChart({ labels, titles, series, measured, format: say, tick = say, label, every: fixed }: { labels: string[]; /** Full names for the tooltip and table. */ titles: string[]; series: BarSeries[]; /** Something was measured, even if it comes to nothing. */ measured?: boolean; format: (v: number) => string; /** The axis, when it should be shorter. */ tick?: (v: number) => string; label: string; /** Name each n-th column; by default as many as fit. */ every?: number }) {
  const [ref, width] = useWidth()
  const [hover, setHover] = useState<number | null>(null)
  const [table, setTable] = useState(false)
  const clip = useId()
  const some = series.filter((s) => s.values.some((v) => !!v)), used = some.length || !measured ? some : series.slice(0, 1)
  const format = (v: number) => (Number.isNaN(v) ? '—' : say(v))
  /** How far the series reaches into this half of the chart. */
  const part = (s: BarSeries, i: number, down: boolean) => Math.max(0, (!!s.down === down ? s.values[i]! : -s.values[i]!) || 0)
  const sum = (i: number, down: boolean) => used.reduce((a, s) => a + part(s, i, down), 0)
  const [low, high] = [true, false].map((down) => Math.max(0, ...labels.map((_, i) => sum(i, down)))) as [number, number], ys = ticks(-low, high || (low ? 0 : 1))
  // Below zero the axis says how much was sent out, unless less than nothing is meant.
  const signed = used.some((s) => s.values.some((v) => v < 0))
  const band = (width - LEFT - RIGHT) / Math.max(1, labels.length), bar = Math.min(24, Math.max(3, band * 0.68))
  const y = (v: number) => H - BOTTOM - ((v - ys[0]!) / (ys.at(-1)! - ys[0]!)) * (H - TOP - BOTTOM)
  const every = fixed ?? Math.max(1, Math.ceil((labels.length * 40) / Math.max(1, width - LEFT - RIGHT)))
  if (!used.length) return <figure className="chart" ref={ref}><p className="chart-empty">{t('empty')}</p></figure>
  return (
    <figure className="chart" ref={ref}>
      {table ? <Table head={[t('time'), ...used.map((s) => s.name)]} rows={titles.map((l, i) => [l, ...used.map((s) => format(s.values[i]!))])} /> : width > 0 && (
        <div className="plot">
          <svg key={titles[0]! + used[0]!.name} width={width} height={H} role="group" aria-label={label} onPointerLeave={() => setHover(null)}>
            {ys.map((v, i) => <g key={v}><line className={v === 0 ? 'base' : 'grid'} x1={LEFT} x2={width - RIGHT} y1={y(v)} y2={y(v)} /><text className="tick" x={LEFT - 8} y={y(v) + 4} textAnchor="end">{once(ys, i, (v) => tick(signed ? v + 0 : Math.abs(v)))}</text></g>)}
            {labels.map((l, i) => {
              const cx = LEFT + band * (i + 0.5)
              const stack = (down: boolean) => {
                let from = 0
                const parts = used.filter((s) => part(s, i, down) > 0)
                const top = y(down ? -sum(i, true) : sum(i, false)), base = y(0), h = Math.abs(base - top)
                if (h < 0.5) return null
                // Only the data end is rounded; the clip covers the whole stack.
                const r = Math.min(4, bar / 2, h), id = `${clip}-${i}-${down}`, x0 = cx - bar / 2, x1 = cx + bar / 2, s = down ? -1 : 1
                return (
                  <g className={down ? 'grow down' : 'grow'}>
                    <clipPath id={id}><path d={`M${x0},${base}V${top + s * r}Q${x0},${top} ${x0 + r},${top}H${x1 - r}Q${x1},${top} ${x1},${top + s * r}V${base}Z`} /></clipPath>
                    <g clipPath={`url(#${id})`}>
                      {parts.map((p, k) => {
                        const a = y(down ? -from : from), b = y(down ? -(from += part(p, i, down)) : (from += part(p, i, down)))
                        const gap = k ? 2 : 0, height = Math.abs(a - b) - gap
                        return height > 0 && <rect key={p.name} x={x0} width={bar} y={down ? a + gap : b} height={height} fill={p.color} />
                      })}
                    </g>
                  </g>
                )
              }
              const rows = used.map((s) => `${s.name} ${format(s.values[i]!)}`).join(', ')
              return (
                <g key={i} className="bar" tabIndex={0} role="img" aria-label={`${titles[i]}: ${rows}`} onPointerEnter={() => setHover(i)} onPointerDown={() => setHover(i)} onFocus={() => setHover(i)} onBlur={() => setHover(null)} data-dim={hover !== null && hover !== i}>
                  <rect x={cx - band / 2} y={TOP} width={band} height={H - TOP - BOTTOM} fill="transparent" />
                  {stack(false)}{stack(true)}
                  {i % every === 0 && <text className="tick" x={cx} y={H - 6} textAnchor="middle">{l}</text>}
                </g>
              )
            })}
          </svg>
          {hover !== null && hover < labels.length && <Tip x={LEFT + band * (hover + 0.5)} width={width} title={titles[hover]!} rows={used.map((s) => ({ color: s.color, name: s.name, value: format(s.values[hover]!) }))} />}
        </div>
      )}
      {/* Where it could have been another one, even a single one has to say which it is. */}
      <Foot series={series.length > 1 && some.length ? used : []} table={table} setTable={setTable} square />
    </figure>
  )
}

const Tip = ({ x, width, title, rows }: { x: number; width: number; title: string; rows: { color: string; name: string; value: string; extra?: string }[] }) => (
  <div className="tip" style={x > width / 2 ? { right: width - x + 12 } : { left: x + 12 }}>
    <span className="tip-title">{title}</span>
    {rows.map((r) => <span key={r.name} className="tip-row"><i style={{ background: r.color }} /><b>{r.value}</b><span>{r.name}</span>{r.extra && <small>{r.extra}</small>}</span>)}
  </div>
)
const Foot = ({ series, table, setTable, square }: { series: { name: string; color: string }[]; table: boolean; setTable: (v: boolean) => void; square?: boolean }) => (
  <figcaption>
    {series.map((s) => <span key={s.name} className="legend"><i className={square ? 'sq' : ''} style={{ background: s.color }} />{s.name}</span>)}
    <button type="button" onClick={() => setTable(!table)}>{table ? t('chart') : t('table')}</button>
  </figcaption>
)
const Table = ({ head, rows }: { head: string[]; rows: string[][] }) => (
  <div className="chart-table" tabIndex={0}>
    <table><thead><tr>{head.map((h) => <th key={h} scope="col">{h}</th>)}</tr></thead><tbody>{rows.map((r, i) => <tr key={i}>{r.map((c, k) => <td key={k}>{c}</td>)}</tr>)}</tbody></table>
  </div>
)
