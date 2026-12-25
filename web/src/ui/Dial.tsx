import { Minus, Plus } from 'lucide-react'
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { strings } from '../i18n'
import './dial.css'

const t = strings({ en: { more: 'More', less: 'Less' }, ru: { more: 'Больше', less: 'Меньше' } })
const TICKS = 37, W = 260, CX = W / 2, CY = 128

/** A half-round scale of ticks for one value: turned with a finger, the keyboard, or the two buttons under it. */
export function Dial({ label, value, min, max, step, text, note, onChange }: {
  label: string; value: number; min: number; max: number; step: number; text: (v: number) => string; note?: ReactNode; onChange: (v: number) => void
}) {
  const [draft, setDraft] = useState<number | null>(null)
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined)
  const due = useRef<(() => void) | null>(null)
  const shown = draft ?? value
  // What the hub reports back takes over from the draft.
  useEffect(() => setDraft(null), [value])
  const send = () => {
    clearTimeout(timer.current)
    due.current?.()
    due.current = null
  }
  // Whoever closes the panel at once has still seen the new value.
  useEffect(() => send, [])
  const fit = (v: number) => Math.min(max, Math.max(min, Math.round(v / step) * step))
  /** Waits for the last of several quick steps before sending. */
  const set = (v: number, wait = 500) => {
    const next = fit(v)
    setDraft(next)
    clearTimeout(timer.current)
    due.current = () => onChange(next)
    timer.current = setTimeout(send, wait)
  }
  /** The finger was only scrolling the page. */
  const drop = () => {
    clearTimeout(timer.current)
    due.current = null
    setDraft(null)
  }
  const turn = (e: React.PointerEvent<SVGSVGElement>) => {
    const box = e.currentTarget.getBoundingClientRect(), k = W / box.width
    const x = (e.clientX - box.left) * k - CX, y = CY - (e.clientY - box.top) * k
    set(min + (1 - Math.min(Math.PI, Math.max(0, Math.atan2(Math.max(0, y), x))) / Math.PI) * (max - min), 250)
  }
  const at = (shown - min) / (max - min || 1)
  return (
    <div className="dial">
      <svg
        viewBox={`0 0 ${W} ${CY + 6}`} role="slider" tabIndex={0} aria-label={label} aria-valuemin={min} aria-valuemax={max} aria-valuenow={shown} aria-valuetext={text(shown)}
        onPointerCancel={drop} onPointerDown={(e) => { e.currentTarget.setPointerCapture(e.pointerId); turn(e) }} onPointerMove={(e) => e.currentTarget.hasPointerCapture(e.pointerId) && turn(e)}
        onKeyDown={(e) => {
          const by = { ArrowUp: step, ArrowRight: step, ArrowDown: -step, ArrowLeft: -step }[e.key]
          if (by) e.preventDefault(), set(shown + by)
        }}>
        {Array.from({ length: TICKS }, (_, i) => {
          const p = i / (TICKS - 1), a = Math.PI * (1 - p), on = p <= at + 1e-6
          return <line key={i} x1={CX + Math.cos(a) * 84} y1={CY - Math.sin(a) * 84} x2={CX + Math.cos(a) * 124} y2={CY - Math.sin(a) * 124} className={on ? 'on' : ''} style={on ? { opacity: 0.45 + 0.55 * p } : undefined} />
        })}
      </svg>
      <div className="dial-value">
        <button type="button" aria-label={t('less')} onClick={() => set(shown - step)} disabled={shown <= min}><Minus size={18} /></button>
        <output>{text(shown)}</output>
        <button type="button" aria-label={t('more')} className="up" onClick={() => set(shown + step)} disabled={shown >= max}><Plus size={18} /></button>
      </div>
      <div className="dial-ends"><span>{text(min)}</span>{note && <small>{note}</small>}<span>{text(max)}</span></div>
    </div>
  )
}
