// The cards of the phone: the house and its rooms side by side, moved by the finger. Only the middle one is drawn live; the others are pictures of how they last looked.
import { animate, motion, useMotionValue, useReducedMotion, useTransform, type MotionValue, type PanInfo } from 'motion/react'
import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import type { Id, Item, Pt } from '../lib/types'
import { spring } from '../ui'

/** `id` null is the whole house. The outline of the room and what stands in it are shown for as long as there is no picture of it. */
export interface Page { id: Id | null; name: string; floor?: Pt[]; items?: Item[] }
/** Between two cards, see home.css. */
const GAP = 10, EDGE = () => (innerWidth < 700 ? 16 : 24)

export function useDeck(on: boolean, pages: Page[], page: Id | null, setPage: (id: Id | null) => void) {
  const x = useMotionValue(0), box = useRef<HTMLDivElement>(null), shoot = useRef<(() => HTMLCanvasElement) | null>(null), calm = useReducedMotion()
  const shots = useRef(new Map<Id | null, HTMLCanvasElement>())
  /** The card one is on the way to when it is not a neighbour, and the one just reached whose picture still covers the live view. */
  const [far, setFar] = useState<{ page: Page; side: 1 | -1 } | null>(null), [cover, setCover] = useState<Page | null>(null)
  const at = pages.findIndex((p) => p.id === page), busy = useRef(false), latest = useRef(pages)
  latest.current = pages
  /** How far the cards travel until the one at `to` lies in the middle. */
  const step = (side: number, to = at + side) => {
    const el = box.current, w = el?.offsetWidth ?? 320
    // The first cards stand at the left edge, the last one as far from the right.
    const moved = el ? el.parentElement!.offsetWidth - w - 2 * EDGE() : 0, last = (i: number) => (i === pages.length - 1 ? moved : 0)
    return w + GAP + side * (last(at) - last(to))
  }
  const keep = () => { const shot = on && !cover && shoot.current?.(); if (shot) shots.current.set(page, shot) }

  // In the very frame in which the live card shows the next room it is back in the middle.
  const rest = () => {
    x.jump(0)
    busy.current = false
    setFar(null)
  }
  useLayoutEffect(rest, [page, x])
  // The house takes a moment to open its floors; until then the picture stays.
  useEffect(() => {
    if (!cover) return
    const timer = setTimeout(() => setCover(null), 650)
    return () => clearTimeout(timer)
  }, [cover])

  const turnTo = (id: Id | null, speed = 0) => {
    const i = pages.findIndex((p) => p.id === id), to = pages[i]
    if (busy.current) return
    if (!to || i === at) return void animate(x, 0, spring)
    if (!on) return setPage(id)
    if (x.get() === 0) keep()
    // Somebody else may have deleted the room on the way there.
    const land = () => { if (!latest.current.some((p) => p.id === id)) return rest(); setCover(to); setPage(id) }
    if (calm) return land()
    busy.current = true
    const side = i > at ? 1 : -1
    if (Math.abs(i - at) > 1) setFar({ page: to, side })
    void animate(x, -side * step(side, i), { type: 'spring', stiffness: 300, damping: 36, velocity: speed, restDelta: 1 }).then(land)
  }
  const pan = {
    onPanStart: () => { if (on && !busy.current) keep() },
    onPan: (_: unknown, i: PanInfo) => {
      if (!on || busy.current) return
      // At either end there is nothing more to come: it gives a little.
      const end = i.offset.x < 0 ? at === pages.length - 1 : at === 0
      x.set(i.offset.x * (end ? 0.22 : 1))
    },
    onPanEnd: (_: unknown, i: PanInfo) => {
      if (!on || busy.current) return
      const to = Math.abs(i.offset.x) > 60 || Math.abs(i.velocity.x) > 400 ? pages[at + (i.offset.x < 0 ? 1 : -1)] : undefined
      turnTo(to ? to.id : page, i.velocity.x)
    },
  }
  return { x, box, step, shoot, pan, turnTo, cover, shots: shots.current, left: far?.side === -1 ? far.page : pages[at - 1], right: far?.side === 1 ? far.page : pages[at + 1] }
}

/** How far a card is from the middle makes it smaller and dimmer. */
export function useDepth(x: MotionValue<number>, side: -1 | 0 | 1, step: (side: number) => number) {
  const away = (v: number) => Math.min(1, Math.abs(side + v / step(side || -Math.sign(v))))
  return { scale: useTransform(x, (v) => 1 - 0.1 * away(v)), opacity: useTransform(x, (v) => 1 - 0.45 * away(v)) }
}

/** A room as it last looked. */
export function Picture({ page, shot }: { page: Page; shot?: HTMLCanvasElement }) {
  const canvas = useRef<HTMLCanvasElement>(null)
  useLayoutEffect(() => {
    const c = canvas.current
    if (!c || !shot) return
    c.width = shot.width
    c.height = shot.height
    c.getContext('2d')!.drawImage(shot, 0, 0)
  }, [shot])
  if (shot) return <canvas ref={canvas} className="card-shot" aria-hidden />
  if (!page.floor?.length) return null
  const xs = page.floor.map((p) => p.x), ys = page.floor.map((p) => p.y), l = Math.min(...xs), t = Math.min(...ys), w = Math.max(...xs) - l, h = Math.max(...ys) - t
  return <svg className="card-shot" viewBox={`${l - w * 0.25} ${t - h * 0.3} ${w * 1.5} ${h * 1.6}`} aria-hidden><polygon points={page.floor.map((p) => `${p.x},${p.y}`).join(' ')} />{page.items?.map((i) => <rect key={i.id} x={-i.w / 2} y={-i.d / 2} width={i.w} height={i.d} rx={0.06} transform={`translate(${i.x} ${i.y}) rotate(${i.rot})`} />)}</svg>
}

/** The card beside the live one. It is a button: a tap on what looks in from the side brings it in. */
export function NextCard({ page, shot, x, side, step, label, onOpen }: { page: Page; shot?: HTMLCanvasElement; x: MotionValue<number>; side: 1 | -1; step: (side: number) => number; label: string; onOpen: () => void }) {
  const depth = useDepth(x, side, step)
  return (
    <motion.button type="button" className="home-card home-next" data-card data-side={side} style={{ x, ...depth, transformOrigin: side > 0 ? '0% 50%' : '100% 50%' }} tabIndex={side > 0 ? 0 : -1} aria-label={label} onClick={onOpen}>
      <Picture page={page} shot={shot} /><span className="card-face"><b>{page.name}</b></span>
    </motion.button>
  )
}
