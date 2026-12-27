import { Check, ChevronDown, Search, X } from 'lucide-react'
import { AnimatePresence, motion, useDragControls, useIsPresent, useReducedMotion } from 'motion/react'
import { useEffect, useLayoutEffect, useId, useRef, useState, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { LANGS, nameOf, strings } from '../i18n'
import { matches, number } from '../lib/format'
import { dismissToast, useStore } from '../lib/store'
import './ui.css'

const t = strings({
  en: { close: 'Close', cancel: 'Cancel', confirm: 'Confirm', find: 'Search', nothing: 'Nothing found' },
  ru: { close: 'Закрыть', cancel: 'Отмена', confirm: 'Подтвердить', find: 'Поиск', nothing: 'Ничего не найдено' },
})

export const spring = { type: 'spring', stiffness: 420, damping: 36 } as const

export function useWide(query = '(min-width: 700px)') {
  const [wide, set] = useState(() => matchMedia(query).matches)
  useEffect(() => {
    const m = matchMedia(query)
    const f = () => set(m.matches)
    m.addEventListener('change', f)
    return () => m.removeEventListener('change', f)
  }, [query])
  return wide
}

type ButtonProps = React.ButtonHTMLAttributes<HTMLButtonElement> & { tone?: 'primary' | 'quiet' | 'danger'; icon?: ReactNode; busy?: boolean }
export const Button = ({ tone, icon, busy, children, className = '', ...p }: ButtonProps) => (
  <button type="button" {...p} disabled={p.disabled || busy} aria-busy={busy} className={`btn ${tone ?? ''} ${className}`}>
    {busy ? <span className="spin" /> : icon}
    {children && <span>{children}</span>}
  </button>
)
export const IconButton = ({ label, children, className = '', ...p }: React.ButtonHTMLAttributes<HTMLButtonElement> & { label: string }) => (
  <button type="button" aria-label={label} title={label} {...p} className={`icon-btn ${className}`}>{children}</button>
)

export function Field({ label, hint, wide, children }: { label: string; hint?: ReactNode; /** Takes more of a row than its neighbours. */ wide?: boolean; children: (id: string) => ReactNode }) {
  const id = useId()
  return (
    <div className="field" data-wide={wide}>
      <label htmlFor={id}>{label}</label>
      {children(id)}
      {hint && <p className="hint">{hint}</p>}
    </div>
  )
}
type InputProps = Omit<React.InputHTMLAttributes<HTMLInputElement>, 'onChange'> & { label: string; hint?: ReactNode; wide?: boolean; onChange: (v: string) => void }
/** What the hub shows instead of a stored password; sent back unchanged it means "keep it". The first edit clears it. */
const MASK = '••••••••'
export const TextField = ({ label, hint, wide, onChange, ...p }: InputProps) => (
  <Field label={label} hint={hint} {...(wide && { wide })}>{(id) => <input id={id} {...p} onChange={(e) => onChange(p.value === MASK ? e.target.value.replaceAll('•', '') : e.target.value)} />}</Field>
)
/** Keeps what is being typed ("0." or an empty box) and reports only finished numbers. What becomes of them shows once the field is left.
 *  `signed`: it may be below zero, and the number pad of an iPhone has no minus. Whatever is beyond `min` and `max` ends there. */
/** `from`: where the steps are counted from, if that is not `min`. */
/** The nearest number that can be set. */
export function onGrid(value: number, { min, max, step, from = min ?? 0 }: Record<'min' | 'max' | 'step' | 'from', number | undefined>) {
  // A third or five ninths need no more than two digits.
  const digits = (String(step).split('.')[1]?.length ?? 0) > 6 ? 2 : 6
  const near = step ? +(from + Math.round((value - from) / step) * step).toFixed(digits) : value
  return Math.min(max ?? Infinity, Math.max(min ?? -Infinity, near))
}
export function NumberField({ label, value, onChange, signed, min, max, step, from = min ?? 0, hint = min !== undefined && max !== undefined ? `${number(min, 2)} – ${number(max, 2)}` : undefined, ...p }: Omit<InputProps, 'value' | 'onChange' | 'min' | 'max' | 'step'> & { value: number; onChange: (v: number) => void; signed?: boolean; min?: number | undefined; max?: number | undefined; step?: number | undefined; from?: number | undefined }) {
  const written = String(+value.toFixed(6)), [text, setText] = useState(written), typing = useRef(false)
  useEffect(() => { if (!typing.current) setText(written) }, [written])
  return (
    <TextField {...p} label={label} hint={hint} inputMode={signed ? 'text' : 'decimal'} value={text} onFocus={() => { typing.current = true }} onBlur={() => {
        typing.current = false
        const fits = onGrid(value, { min, max, step, from })
        if (Math.abs(fits - value) > 1e-6) onChange(fits)
        setText(String(+fits.toFixed(6)))
      }}
      onChange={(s) => {
        setText(s)
        const n = Number(s.replace(',', '.'))
        if (s.trim() && Number.isFinite(n)) onChange(n)
      }} />
  )
}
/** `auto` takes the focus at once, but not on a phone: its keyboard would cover the list before anybody asked for it. */
export function SearchField({ label = t('find'), value, onChange, onEnter, auto }: { label?: string; value: string; onChange: (v: string) => void; onEnter?: () => void; auto?: boolean }) {
  const ref = useRef<HTMLInputElement>(null)
  useLayoutEffect(() => {
    if (!auto || !matchMedia('(pointer: fine)').matches) return
    // A dialog that is about to open gives the focus to whatever carries this attribute.
    ref.current?.setAttribute('autofocus', '')
    ref.current?.focus()
  }, [])
  return (
    <label className="search">
      <Search size={18} aria-hidden />
      <input ref={ref} type="search" enterKeyHint="search" aria-label={label} placeholder={label} value={value} onChange={(e) => onChange(e.target.value)}
        onKeyDown={(e) => e.key === 'Enter' && (e.preventDefault(), onEnter ? onEnter() : e.currentTarget.blur())} />
    </label>
  )
}

/** Longer lists than this cannot be taken in at a glance and get a search. */
export const MANY = 7
/** `note` stands beside the name; `words` are only searched. */
export type Option<T extends string> = readonly [value: T, text: string, more?: { icon?: ReactNode; note?: string; words?: string }]
export function PickList<T extends string>({ options, value, onPick, auto }: { options: readonly Option<T>[]; value?: T; onPick: (v: T) => void; auto?: boolean }) {
  const [query, setQuery] = useState('')
  const root = useRef<HTMLDivElement>(null), current = useRef<HTMLButtonElement>(null)
  useEffect(() => { if (auto) current.current?.scrollIntoView({ block: 'center' }) }, [])
  // The best matches are at the top.
  useEffect(() => { if (query) root.current?.closest('.dialog-body')?.scrollTo({ top: 0 }) }, [query])
  const found = options.filter(([, text, more]) => matches(query, `${text} ${more?.note ?? ''} ${more?.words ?? ''}`))
    // What is called so comes before what only means something like it.
    .sort((a, b) => Number(matches(query, b[1])) - Number(matches(query, a[1])))
  const step = (e: React.KeyboardEvent<HTMLElement>) => {
    const by = { ArrowDown: 1, ArrowUp: -1 }[e.key]
    if (!by) return
    e.preventDefault()
    const stops = [...e.currentTarget.querySelectorAll<HTMLElement>('input, button')]
    stops[stops.indexOf(document.activeElement as HTMLElement) + by]?.focus()
  }
  return (
    <div ref={root} onKeyDown={step}>
      {(options.length > MANY || !!query) && <SearchField value={query} onChange={setQuery} onEnter={() => query.trim() && found[0] && onPick(found[0][0])} {...(auto && { auto })} />}
      <ul className="pick-list" data-typed={!!query.trim()}>
        {found.map(([v, text, more]) => (
          <li key={v}><button type="button" ref={v === value ? current : null} aria-current={v === value} onClick={() => onPick(v)}>{more?.icon}<b>{text}</b>{more?.note && <small>{more.note}</small>}{v === value && <Check size={20} aria-hidden />}</button></li>
        ))}
      </ul>
      {!found.length && <p className="hint" role="status">{t('nothing')}</p>}
    </div>
  )
}
/** The browser's own list while it is short; a long one opens with a search. */
/** All languages the page has a translation for. */
export function LanguageField({ label, value, onChange }: { label: string; value: string; onChange: (l: string) => void }) {
  const all = LANGS.map((l) => [l, nameOf(l)] as const)
  return all.length > 3 ? <SelectField label={label} value={value} options={all} onChange={onChange} /> : <Segmented label={label} value={value} options={all} onChange={onChange} />
}

export function SelectField<T extends string>({ label, hint, wide, value, options, onChange }: { label: string; hint?: ReactNode; wide?: boolean; value: T; options: readonly Option<T>[]; onChange: (v: T) => void }) {
  const [open, setOpen] = useState(false)
  const now = options.find(([v]) => v === value), named = ([, text, more]: Option<T>) => (more?.note ? `${text} · ${more.note}` : text), shown = now ? named(now) : '—'
  return (
    <Field label={label} hint={hint} {...(wide && { wide })}>
      {(id) => (
        <span className="select">
          {options.length > MANY ? (
            <button type="button" id={id} aria-haspopup="dialog" aria-label={`${label}: ${shown}`} onClick={() => setOpen(true)}>{now?.[2]?.icon}<span>{shown}</span></button>
          ) : (
            <select id={id} value={value} onChange={(e) => onChange(e.target.value as T)}>{!now && <option value={value} disabled hidden>—</option>}{options.map((o) => <option key={o[0]} value={o[0]}>{named(o)}</option>)}</select>
          )}
          <ChevronDown size={18} aria-hidden />
          {/* Not inside the form this field may stand in: Enter would send it. */}
          {open && createPortal(<Dialog title={label} onClose={() => setOpen(false)}><PickList auto options={options} value={value} onPick={(v) => (setOpen(false), v !== value && onChange(v))} /></Dialog>, document.body)}
        </span>
      )}
    </Field>
  )
}

export const Switch = ({ label, checked, onChange, disabled }: { label: string; checked: boolean; onChange: (v: boolean) => void; disabled?: boolean }) => (
  <button type="button" role="switch" aria-checked={checked} aria-label={label} disabled={disabled} className="switch" onClick={() => onChange(!checked)}>
    <motion.span layout transition={spring} />
  </button>
)
export const SwitchRow = ({ label, hint, ...p }: { label: string; hint?: ReactNode; checked: boolean; onChange: (v: boolean) => void; disabled?: boolean }) => (
  <div className="row">
    <div><b>{label}</b>{hint && <p className="hint">{hint}</p>}</div>
    <Switch label={label} {...p} />
  </div>
)

export function Segmented<T extends string>({ label, value, options, onChange }: { label: string; value: T; options: readonly (readonly [T, ReactNode, string?])[]; onChange: (v: T) => void }) {
  const id = useId()
  return (
    <div className="segmented" role="radiogroup" aria-label={label}>
      {options.map(([v, text, aria]) => (
        <button key={v} type="button" role="radio" aria-checked={v === value} aria-label={aria} title={aria} onClick={() => onChange(v)}>
          {v === value && <motion.span layoutId={id} className="thumb" transition={spring} />}
          <span className="text">{text}</span>
        </button>
      ))}
    </div>
  )
}

/** Moves freely under the finger and reports once per pause, so a lamp is not flooded with commands. `value` is null while nobody knows it. */
export function Slider({ label, value, min, max, step = 1, onChange, text, className = '' }: { label: string; value: number | null; min: number; max: number; step?: number; onChange: (v: number) => void; text?: (v: number) => string; className?: string }) {
  /** Where the finger is; what the device says does not pull the knob away from under it. */
  const [live, setLive] = useState<number | null>(null)
  const held = useRef(false), due = useRef<{ v: number; timer: ReturnType<typeof setTimeout> } | null>(null)
  const shown = live ?? value ?? min, known = (live ?? value) !== null
  const send = () => {
    if (due.current) clearTimeout(due.current.timer), onChange(due.current.v)
    due.current = null
    if (!held.current) setLive(null)
  }
  const release = (up = false) => {
    held.current = false
    // Where the knob stands while nobody knows the value can be chosen too.
    if (up && !known && !due.current) onChange(shown)
    send()
  }
  const latest = useRef(release)
  latest.current = release
  // The button may be let go of anywhere on the page.
  useEffect(() => {
    const up = (e: Event) => held.current && latest.current(e.type === 'pointerup'), ends = ['pointerup', 'pointercancel']
    for (const end of ends) addEventListener(end, up)
    return () => { for (const end of ends) removeEventListener(end, up) }
  }, [])
  return (
    <label className={`slider ${className}`} style={{ '--p': (shown - min) / (max - min || 1) } as React.CSSProperties}>
      <span className="slider-head"><span>{label}</span><output>{!known ? '—' : text ? text(shown) : shown}</output></span>
      <input type="range" aria-label={label} {...(!known && { 'aria-valuetext': '—' })} min={min} max={max} step={step} value={shown}
        onChange={(e) => {
          const v = Number(e.target.value)
          setLive(v)
          clearTimeout(due.current?.timer)
          due.current = { v, timer: setTimeout(send, 180) }
        }}
        onPointerDown={() => { held.current = true }} onBlur={() => release()} />
    </label>
  )
}

/** The panels that are open, the latest last. */
const panels: HTMLElement[] = []
/** A panel beside the content on wide screens, a sheet pulled up from the bottom on phones. */
export function Panel({ title, onClose, children, actions, tall }: { title: ReactNode; onClose: () => void; children: ReactNode; actions?: ReactNode; tall?: boolean }) {
  const wide = useWide()
  const still = useReducedMotion()
  const drag = useDragControls()
  const ref = useRef<HTMLElement>(null), here = useIsPresent()
  useEffect(() => {
    const el = ref.current
    if (!here || !el) return
    panels.push(el)
    return () => void panels.splice(panels.indexOf(el), 1)
  }, [here])
  useEffect(() => {
    // One at a time: the one somebody is in, or else the latest.
    const top = () => (panels.find((p) => p.contains(document.activeElement)) ?? panels.at(-1)) === ref.current
    // The first may be gone already when the next one hears the same key.
    const f = (e: KeyboardEvent) => e.key === 'Escape' && !e.defaultPrevented && !document.querySelector('dialog[open]') && top() && (e.preventDefault(), onClose())
    addEventListener('keydown', f)
    return () => removeEventListener('keydown', f)
  }, [onClose])
  const off = wide ? { x: 60, opacity: 0 } : { y: '100%' }
  return (
    <motion.section ref={ref} className={`panel ${wide ? 'side' : 'sheet'} ${tall ? 'tall' : ''}`} initial={still ? { opacity: 0 } : off} animate={{ x: 0, y: 0, opacity: 1 }} exit={still ? { opacity: 0 } : off} transition={spring}
      {...(!wide && { drag: 'y' as const, dragControls: drag, dragListener: false, dragConstraints: { top: 0, bottom: 0 }, dragElastic: { top: 0.05, bottom: 0.9 }, onDragEnd: (_: unknown, i: { offset: { y: number }; velocity: { y: number } }) => (i.offset.y > 120 || i.velocity.y > 600) && onClose() })}>
      <header onPointerDown={(e) => !wide && drag.start(e)}>
        {!wide && <span className="grip" aria-hidden />}
        <h2>{title}</h2>
        {actions}
        <IconButton label={t('close')} onClick={onClose} onPointerDown={(e) => e.stopPropagation()}><X size={20} /></IconButton>
      </header>
      <div className="panel-body">{children}</div>
    </motion.section>
  )
}

/** Native modal: focus trap, Escape and inert background come from the browser. Without `onClose` it has to be answered. */
export function Dialog({ title, onClose, children, footer, wide }: { title: string; onClose?: () => void; children: ReactNode; footer?: ReactNode; wide?: boolean }) {
  const ref = useRef<HTMLDialogElement>(null), beside = useRef(false)
  // A layout effect: `close` must run while the element is still in the page, it hands the focus back.
  useLayoutEffect(() => {
    const el = ref.current
    el?.showModal()
    return () => el?.close()
  }, [])
  return (
    // React hands on the cancel of whatever is opened from here, a second dialog or a file chooser: only its own closes this one.
    <dialog ref={ref} className={wide ? 'wide' : ''} aria-label={title} onCancel={(e) => { if (e.target === ref.current) e.preventDefault(), onClose?.() }}
      // A second Escape closes it without asking.
      onClose={(e) => { const el = ref.current; if (e.target === el && el.isConnected && !el.open) onClose ? onClose() : el.showModal() }}
      // Text that is selected with the pointer let go beside the box is no wish to close it.
      onPointerDown={(e) => { beside.current = e.target === ref.current }} onClick={(e) => e.target === ref.current && beside.current && onClose?.()}>
      <div className="dialog-box">
        <header><h2>{title}</h2>{onClose && <IconButton label={t('close')} onClick={onClose}><X size={20} /></IconButton>}</header>
        <div className="dialog-body">{children}</div>
        {footer && <footer>{footer}</footer>}
      </div>
    </dialog>
  )
}
export function Confirm({ title, text, action, onYes, onClose }: { title: string; text: string; action?: string; onYes: () => void; onClose: () => void }) {
  return (
    <Dialog title={title} onClose={onClose} footer={<><Button onClick={onClose}>{t('cancel')}</Button><Button tone="danger" onClick={() => (onClose(), onYes())}>{action ?? t('confirm')}</Button></>}>
      <p>{text}</p>
    </Dialog>
  )
}

export function Toasts() {
  const toasts = useStore((s) => s.toasts)
  const ref = useRef<HTMLDivElement>(null)
  // The top layer stacks in order of opening: opening again puts messages above a dialog that came later.
  useLayoutEffect(() => {
    if (!toasts.length || !ref.current?.showPopover) return
    if (ref.current.matches(':popover-open')) ref.current.hidePopover()
    ref.current.showPopover()
  }, [toasts])
  return (
    <div ref={ref} popover="manual" className="toasts" role="status" aria-live="polite">
      <AnimatePresence>
        {toasts.map((x) => (
          <motion.div key={x.id} layout className={`toast ${x.tone}`} initial={{ opacity: 0, y: 16 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, scale: 0.96 }} transition={spring}>
            <span>{x.text}</span>
            {x.action && <button type="button" onClick={() => (x.action!.run(), dismissToast(x.id))}>{x.action.label}</button>}
            <button type="button" aria-label={t('close')} onClick={() => dismissToast(x.id)}><X size={16} /></button>
          </motion.div>
        ))}
      </AnimatePresence>
    </div>
  )
}

export const Empty = ({ icon, title, children }: { icon: ReactNode; title: string; children?: ReactNode }) => (
  <div className="empty">{icon}<h3>{title}</h3>{children}</div>
)
/** The number large, its unit small. */
export const Figure = ({ text }: { text: string }) => {
  const m = /^([−\-\d.,\s\u00a0\u202f]+)(.*)$/s.exec(text)
  // “1 h 35 min” has two figures, and neither is the small print of the other.
  return m && !/\d/.test(m[2]!) ? <>{m[1]!.trim()}<span className="unit">{m[2]}</span></> : <>{text}</>
}
export const Card = ({ title, actions, children, className = '' }: { title?: ReactNode; actions?: ReactNode; children: ReactNode; className?: string }) => (
  <section className={`card ${className}`}>{title && <header><h2>{title}</h2>{actions}</header>}{children}</section>
)
