// The drawing surface: pan and zoom, and one pointer state machine for every tool.
import { motion } from 'motion/react'
import { type KeyboardEvent, type PointerEvent, type ReactNode, type Ref, useEffect, useId, useImperativeHandle, useLayoutEffect, useRef, useState } from 'react'
import type { Lang } from '../i18n'
import { contourAt, contours, deg, dist, distToSegment, heading, lerp, projectOnWall } from '../lib/geometry'
import type { DeviceKind, Home, Id, Level, Pt } from '../lib/types'
import { Dims, Items, OpeningSymbol, Openings, Placements, ROTATE_ARM, RoomLabels, Rooms, Selection, Walls, pts } from './draw'
import {
  AREAS, BUILDINGS, type BuildingKind, FENCE, type Hit, type OpeningSize, type Sel, addBuilding, addOpening, addRoomRect, addWall, attachRect,
  bounds, buried, hitTest, inEarth, inLevel, itemAt, moveCorner, moveItem, moveOpening, movePlacement, moveWall, newPlacement, nextInHeap, openingAt, patchItem, snapRot, tooShort,
} from './ops'
import { snapItem } from '../scene/anchor'
import { withDevice } from '../scene/walls'
import { type Snap, snapPoint } from './snap'
import { toast } from '../lib/store'
import { metres, t } from './strings'
import { ItemSymbol } from './symbols'

export type Tool = 'select' | 'room' | 'wall' | 'fence' | 'door' | 'window' | 'garage' | 'add'
export type Armed = { type: 'item'; kind: string } | { type: 'device'; kind: DeviceKind } | { type: 'building'; kind: BuildingKind }
export interface Pad { top: number; right: number; bottom: number; left: number }

export interface CanvasHandle {
  fit(): void
  /** Escape: true if there was something in progress to cancel. */
  cancel(): boolean
  /** Keys that belong to a wall being drawn (digits for an exact length, Enter). True if used. */
  key(e: KeyboardEvent): boolean
  /** Ends the wall chain (the "Done" button on touch). */
  finish(): void
  /** A palette entry dragged over the plan: moves its ghost, or drops it. `client` is in viewport pixels. */
  carry(client: Pt | null, drop?: boolean): void
}

interface Props {
  ref: Ref<CanvasHandle>
  home: Home
  /** What to draw: the level with the gesture in progress applied. */
  level: Level
  /** The level as last committed; gestures are always computed from it. */
  base: Level
  below?: Level
  tool: Tool
  sel: Sel | null
  armed: Armed | null
  size: OpeningSize
  /** Height of what the fence tool draws. */
  fence?: number
  /** Pixels covered by panels on each side, so "fit" centres the plan in what is visible. */
  pad: Pad
  lang: Lang
  children?: ReactNode
  onSelect: (sel: Sel | null) => void
  onDraft: (level: Level | null) => void
  onCommit: (home: Home) => void
  /** Something from the palette landed on the plan. */
  onPlaced: (sel: Sel | null) => void
  onDrawing: (drawing: boolean) => void
}

interface View { x: number; y: number; z: number }
type Grab = Hit | { type: 'rotate'; id: Id }
interface Gesture {
  kind: 'pan' | 'press' | 'drag' | 'rect' | 'draw' | 'point'
  at: Pt
  world: Pt
  moved: boolean
  grab?: Grab | null
  /** It was chosen before. */
  again?: boolean
  /** Where the dragged item's centre was. */
  origin?: Pt
  /** How far along its wall from its middle an opening was taken hold of. */
  held?: number
}

const sub = (a: Pt, b: Pt): Pt => ({ x: a.x - b.x, y: a.y - b.y })
const add = (a: Pt, b: Pt, k = 1): Pt => ({ x: a.x + b.x * k, y: a.y + b.y * k })
const same = (a: Pt, b: Pt) => dist(a, b) < 0.01
const GRID_STEPS = [0.05, 0.25, 1, 5, 25, 125]

export function Canvas({ ref, home, level, base, below, tool, sel, armed, size, fence, pad, lang, children, onSelect, onDraft, onCommit, onPlaced, onDrawing }: Props) {
  const el = useRef<HTMLDivElement>(null)
  // useId's punctuation is not safe inside url(#…).
  const id = 'pe' + useId().replace(/\W/g, '')
  const [box, setBox] = useState({ w: 0, h: 0 })
  const [view, setView] = useState<View>({ x: 5, y: 4, z: 50 })
  const [cursor, setCursor] = useState<Snap | null>(null)
  const [ghost, setGhost] = useState<Pt | null>(null)
  const [chain, setChain] = useState<{ start: Pt; last: Pt } | null>(null)
  const [from, setFrom] = useState<Pt | null>(null)
  const [rectA, setRectA] = useState<Pt | null>(null)
  const [typed, setTyped] = useState('')
  const [finger, setFinger] = useState<Pt | null>(null)
  const [panning, setPanning] = useState(false)
  const g = useRef<Gesture | null>(null)
  const pointers = useRef(new Map<number, Pt>())
  const space = useRef(false)
  const fitted = useRef(false)

  const px = 1 / view.z
  const toWorld = (s: Pt): Pt => ({ x: (s.x - box.w / 2) / view.z + view.x, y: (s.y - box.h / 2) / view.z + view.y })
  const toScreen = (p: Pt): Pt => ({ x: (p.x - view.x) * view.z + box.w / 2, y: (p.y - view.y) * view.z + box.h / 2 })
  const local = (client: Pt): Pt => {
    const r = el.current!.getBoundingClientRect()
    return { x: client.x - r.left, y: client.y - r.top }
  }
  const selecting = tool === 'select' || (tool === 'add' && !armed)
  const opening = tool === 'door' || tool === 'window' || tool === 'garage' ? tool : null
  const lining = tool === 'wall' || tool === 'fence'
  const area = armed?.type === 'item' && AREAS.has(armed.kind) ? armed.kind : null
  const refused = () => toast(t('noWall'), 'error')
  const draw = (a: Pt, b: Pt) => {
    const made = fence ? addWall(base, a, b, FENCE, fence) : addWall(base, a, b)
    if (!made) refused()
    return made
  }
  const commit = (next: Level) => onCommit(inLevel(home, base.id, () => next))

  const whole = () => {
    const b = bounds(base) ?? home.levels.map(bounds).find((b) => b) ?? { min: { x: -1, y: -1 }, max: { x: 9, y: 7 } }
    const edge = box.w < 700 ? 40 : 96
    const w = Math.max(60, box.w - pad.left - pad.right - edge), h = Math.max(60, box.h - pad.top - pad.bottom - edge)
    return { b, z: Math.min(w / Math.max(1, b.max.x - b.min.x), h / Math.max(1, b.max.y - b.min.y), 90) }
  }
  const fit = () => {
    const { b, z } = whole()
    setView({ z, x: (b.min.x + b.max.x) / 2 + (pad.right - pad.left) / 2 / z, y: (b.min.y + b.max.y) / 2 + (pad.bottom - pad.top) / 2 / z })
  }

  useLayoutEffect(() => {
    const ro = new ResizeObserver(([e]) => setBox({ w: e!.contentRect.width, h: e!.contentRect.height }))
    ro.observe(el.current!)
    return () => ro.disconnect()
  }, [])
  useLayoutEffect(() => {
    if (fitted.current || !box.w) return
    fitted.current = true
    fit()
  })

  const zoomAt = (s: Pt, factor: number) =>
    setView((v) => {
      // Large grounds may be seen whole, however small they get.
      const z = Math.max(Math.min(6, whole().z), Math.min(500, v.z * factor)), k = 1 / v.z - 1 / z
      return { z, x: v.x + (s.x - box.w / 2) * k, y: v.y + (s.y - box.h / 2) * k }
    })
  const panBy = (d: Pt) => setView((v) => ({ ...v, x: v.x - d.x / v.z, y: v.y - d.y / v.z }))

  // React's wheel listener is passive, and the page must not scroll or zoom under the plan.
  useEffect(() => {
    const node = el.current!
    const onWheel = (e: WheelEvent) => {
      e.preventDefault()
      const s = local({ x: e.clientX, y: e.clientY })
      // A mouse wheel sends whole notches on one axis; a trackpad sends small two-axis deltas, and ctrl for a pinch.
      // Firefox counts in lines instead of pixels.
      const lines = e.deltaMode !== 0, notch = e.deltaX === 0 && (lines || (Number.isInteger(e.deltaY) && Math.abs(e.deltaY) >= 40))
      if (e.ctrlKey || e.metaKey) zoomAt(s, Math.exp(-e.deltaY * (lines ? 0.16 : 0.01)))
      else if (notch) zoomAt(s, Math.exp(-Math.sign(e.deltaY) * 0.18))
      else panBy({ x: -e.deltaX, y: -e.deltaY })
    }
    node.addEventListener('wheel', onWheel, { passive: false })
    return () => node.removeEventListener('wheel', onWheel)
  })

  // Space pans, as in every drawing program. Listened on the window so releasing it outside still counts.
  useEffect(() => {
    const key = (e: globalThis.KeyboardEvent) => {
      if (e.code !== 'Space' || (e.target instanceof HTMLElement && e.target.closest('input, textarea, select, button')) || !el.current?.contains(document.activeElement)) return
      space.current = true
      setPanning(true)
      e.preventDefault()
    }
    // Wherever the focus has gone meanwhile. A window that loses it does not hear the key go up.
    const release = (e: Event) => {
      if (e instanceof KeyboardEvent && e.code !== 'Space') return
      space.current = false
      setPanning(false)
    }
    window.addEventListener('keydown', key)
    window.addEventListener('keyup', release)
    window.addEventListener('blur', release)
    return () => (window.removeEventListener('keydown', key), window.removeEventListener('keyup', release), window.removeEventListener('blur', release))
  }, [])

  const endChain = () => {
    setChain(null)
    setFrom(null)
    setTyped('')
    setCursor(null)
  }
  const busy = !!(chain || from || rectA)
  useEffect(() => void onDrawing(busy), [busy]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    // What was begun as a fence does not end as a wall.
    if (g.current) cancel()
    endChain()
    setGhost(null)
    setRectA(null)
  }, [tool, armed, base.id])
  // Somebody else has changed the plan in the middle of a drag: what was drawn over the old one must not replace theirs.
  useEffect(() => {
    if (g.current?.kind === 'drag') cancel()
  }, [base])

  const drawSnap = (w: Pt, tol: number, start = chain?.last ?? from ?? undefined) => snapPoint(base.walls, w, tol, start, chain ? [chain.start] : [])
  const typedLength = parseFloat(typed)
  /** Where the wall ends for a pointer at `to`: as far that way as was typed. Null while there is no way yet. */
  const tip = (to = cursor?.p): Pt | null => {
    if (!to || !chain || !(typedLength > 0)) return to ?? null
    const l = dist(chain.last, to)
    return l < 1e-6 ? null : lerp(chain.last, to, typedLength / l)
  }

  const addSegment = (to: Pt) => {
    if (!chain) return
    if (tooShort(dist(chain.last, to))) return endChain()
    const made = draw(chain.last, to)
    if (!made) return
    if (made.ids.length) commit(made.level)
    setTyped('')
    // Arriving at a wall or closing the loop finishes the run; in the open it goes on.
    if (base.walls.some((w) => distToSegment(to, w.a, w.b) < 0.01)) endChain()
    else (setChain({ start: chain.start, last: to }), setFrom(to))
  }

  const hover = (w: Pt, tol: number) => {
    if (lining || tool === 'room') setCursor(lining ? drawSnap(w, tol) : snapPoint(base.walls, w, tol))
    else if (opening || armed) setGhost(w)
  }

  const place = (w: Pt, drawn?: { w: number; d: number }) => {
    if (opening) {
      const at = openingAt(base, opening, size, w)
      if (at?.ok) commit(addOpening(base, at.opening))
    } else if (armed?.type === 'item') {
      const it = { ...itemAt(base, armed.kind, w)!, ...drawn }, at = snapItem(base, it, w)
      if (inEarth(base, { ...it, ...at })) return
      commit({ ...base, items: [...base.items, { ...it, ...at }] })
      onPlaced({ type: 'item', id: it.id })
    } else if (armed?.type === 'device') {
      const p = newPlacement(base, armed.kind, w)
      if (buried(base, p)) return
      commit(withDevice(base, p))
      onPlaced({ type: 'placement', id: p.id })
    } else if (armed?.type === 'building') {
      const b = BUILDINGS[armed.kind], corners = attachRect(base, w, b.w, b.d)
      const next = addBuilding(home, base.id, armed.kind, corners)
      if (!next) return refused()
      onCommit(next)
      const room = contourAt(contours(next.levels.find((l) => l.id === base.id)!), lerp(corners[0]!, corners[2]!, 0.5))
      onPlaced(room ? { type: 'room', id: room.id } : null)
    }
    setGhost(null)
  }

  const cancel = () => {
    const busy = !!(chain || g.current || rectA || level !== base)
    g.current = null
    endChain()
    setRectA(null)
    setFinger(null)
    onDraft(null)
    return busy
  }

  useImperativeHandle(ref, () => ({
    fit,
    cancel,
    finish: endChain,
    key(e) {
      if (!chain) return false
      if (/^[0-9.,]$/.test(e.key)) setTyped((s) => { const n = (s + e.key.replace(',', '.')).slice(0, 6); return n.split('.').length > 2 ? s : n })
      else if (e.key === 'Backspace' && typed) setTyped((s) => s.slice(0, -1))
      else if (e.key === 'Enter') {
        const p = typedLength > 0 ? tip() : null
        if (p) addSegment(p)
        // After a tap there is no direction yet for the length that was typed.
        else if (!typed) endChain()
      } else return false
      return true
    },
    carry(client, drop) {
      const s = client && local(client)
      const inside = s && s.x >= 0 && s.y >= 0 && s.x <= box.w && s.y <= box.h
      if (drop && inside) place(toWorld(s))
      else setGhost(inside && !drop ? toWorld(s) : null)
    },
  }))

  const pos = (e: PointerEvent) => local({ x: e.clientX, y: e.clientY })
  const slack = (e: PointerEvent) => (e.pointerType === 'mouse' ? 10 : 18) / view.z

  const onDown = (e: PointerEvent) => {
    el.current!.focus({ preventScroll: true })
    const s = pos(e)
    pointers.current.set(e.pointerId, s)
    // Every finger: one that is lifted over a panel would otherwise count as still there.
    el.current!.setPointerCapture(e.pointerId)
    if (pointers.current.size > 1) {
      // A second finger means pan and zoom: whatever the first one started is dropped.
      if (pointers.current.size === 2) cancel()
      return
    }
    const w = toWorld(s), tol = slack(e)
    const start = (kind: Gesture['kind'], more: Partial<Gesture> = {}) => (g.current = { kind, at: s, world: w, moved: false, ...more })
    if (e.button === 1 || space.current) return void start('pan')
    if (e.button !== 0) return
    if (selecting) {
      const it = sel?.type === 'item' ? base.items.find((i) => i.id === sel.id) : undefined
      const knob = it && add(it, heading(it.rot), it.d / 2 + ROTATE_ARM * px)
      const grab: Grab | null = knob && dist(knob, w) < tol * 1.3 ? { type: 'rotate', id: it!.id } : hitTest(base, w, tol, sel?.type === 'placement' ? sel.id : undefined)
      if (grab && grab.type !== 'room') onSelect(grab.type === 'corner' ? { type: 'wall', id: grab.id } : grab.type === 'rotate' ? sel : grab)
      const item = grab?.type === 'item' ? base.items.find((i) => i.id === grab.id) : undefined
      const hole = grab?.type === 'opening' ? base.openings.find((o) => o.id === grab.id) : undefined, on = hole && base.walls.find((o) => o.id === hole.wallId)
      start('press', { grab, again: grab?.type === 'placement' && grab.id === sel?.id, origin: item && { x: item.x, y: item.y }, held: on && projectOnWall(on, w).offset - hole!.offset })
      return
    }
    if (e.pointerType !== 'mouse') setFinger(s)
    if (tool === 'room' || area) {
      const snap = snapPoint(base.walls, w, tol)
      setGhost(null)
      setCursor(snap)
      setRectA(snap.p)
      start('rect', { world: snap.p })
    } else if (lining) {
      const snap = drawSnap(w, tol)
      setCursor(snap)
      if (!chain) setFrom(snap.p)
      start('draw', { world: snap.p })
    } else {
      hover(w, tol)
      start('point')
    }
  }

  const onMove = (e: PointerEvent) => {
    const s = pos(e), before = pointers.current.get(e.pointerId)
    if (before) pointers.current.set(e.pointerId, s)
    if (pointers.current.size === 2 && before) {
      const other = [...pointers.current].find(([k]) => k !== e.pointerId)![1]
      zoomAt(lerp(s, other, 0.5), dist(s, other) / (dist(before, other) || 1))
      panBy({ x: (s.x - before.x) / 2, y: (s.y - before.y) / 2 })
      return
    }
    const w = toWorld(s), tol = slack(e), gs = g.current
    if (!gs) return void (e.pointerType === 'mouse' && hover(w, tol))
    if (finger) setFinger(s)
    if (!gs.moved && dist(s, gs.at) < (e.pointerType === 'mouse' ? 4 : 9)) return
    gs.moved = true
    if (gs.kind === 'press') {
      gs.kind = gs.grab && gs.grab.type !== 'room' ? 'drag' : 'pan'
      if (gs.kind === 'drag' && e.pointerType !== 'mouse' && gs.grab?.type === 'corner') setFinger(s)
    }
    if (gs.kind === 'pan') {
      panBy(sub(s, gs.at))
      gs.at = s
    } else if (gs.kind === 'drag') {
      const grab = gs.grab!, delta = sub(w, gs.world)
      let next: Level | null = null
      if (grab.type === 'wall') next = moveWall(base, grab.id, delta)
      else if (grab.type === 'corner') {
        // Snap to everything except the walls being dragged; their far ends still count, which gives right angles.
        const fixed = base.walls.filter((o) => !same(o.a, grab.at) && !same(o.b, grab.at))
        const far = base.walls.flatMap((o) => (same(o.a, grab.at) ? [o.b] : same(o.b, grab.at) ? [o.a] : []))
        const snap = snapPoint(fixed, w, tol, undefined, far)
        setCursor(snap)
        next = moveCorner(base, grab.at, snap.p)
      } else if (grab.type === 'opening') next = moveOpening(base, grab.id, w, gs.held)
      else if (grab.type === 'item') next = moveItem(base, grab.id, add(gs.origin!, delta))
      else if (grab.type === 'placement') next = movePlacement(base, grab.id, w)
      else if (grab.type === 'rotate') {
        const it = base.items.find((i) => i.id === grab.id)
        next = it ? patchItem(base, it.id, { rot: snapRot(deg(Math.atan2(it.x - w.x, w.y - it.y))) }) : null
      }
      if (next) onDraft(next)
    } else if (gs.kind === 'rect') setCursor(snapPoint(base.walls, w, tol))
    else hover(w, tol)
  }

  const onUp = (e: PointerEvent) => {
    pointers.current.delete(e.pointerId)
    setFinger(null)
    const gs = g.current
    g.current = null
    if (!gs) return
    const w = toWorld(pos(e)), tol = slack(e), mouse = e.pointerType === 'mouse'
    if (gs.kind === 'press') {
      if (!gs.grab) onSelect(null)
      else if (gs.grab.type === 'room') onSelect({ type: 'room', id: gs.grab.id })
      else if (gs.again) onSelect({ type: 'placement', id: nextInHeap(base, gs.grab.id, gs.world) })
    } else if (gs.kind === 'drag') {
      setCursor(null)
      if (level !== base) commit(level)
      else onDraft(null)
    } else if (gs.kind === 'rect') {
      const b = snapPoint(base.walls, w, tol).p
      if (area) {
        const size = { w: Math.abs(b.x - gs.world.x), d: Math.abs(b.y - gs.world.y) }
        setRectA(null)
        setCursor(null)
        // A narrow rug is one too, but a tap that trembled is none.
        return gs.moved && Math.max(size.w, size.d) >= 0.5 ? place(lerp(gs.world, b, 0.5), { w: Math.max(0.2, size.w), d: Math.max(0.2, size.d) }) : place(w)
      }
      const made = gs.moved ? addRoomRect(base, gs.world, b) : base, next = made === base ? null : made
      if (!made) refused()
      setRectA(null)
      if (!mouse) setCursor(null)
      // A tap with the room tool picks the room under it, so naming never needs a tool change.
      const room = contourAt(contours(next ?? base), next ? lerp(gs.world, b, 0.5) : w)
      if (next) commit(next)
      if (next || !gs.moved) onSelect(room ? { type: 'room', id: room.id } : null)
    } else if (gs.kind === 'draw') {
      const to = drawSnap(w, tol).p
      if (chain) {
        // Half a number is no length yet.
        const end = typed ? typedLength > 0 && tip(to) : to
        if (end) addSegment(end)
      }
      else if (gs.moved) {
        const made = draw(gs.world, drawSnap(w, tol, gs.world).p)
        if (made?.ids.length) commit(made.level)
        setFrom(null)
      } else setChain({ start: gs.world, last: gs.world })
      if (!mouse) setCursor(null)
    } else if (gs.kind === 'point') place(w)
  }

  const onCancel = (e: PointerEvent) => {
    pointers.current.delete(e.pointerId)
    cancel()
  }

  // ── Drawing ────────────────────────────────────────────────────────────────────────────────────────────────

  const minor = GRID_STEPS.find((s) => s * view.z >= 9) ?? 125, major = GRID_STEPS[GRID_STEPS.indexOf(minor) + 1] ?? minor * 5
  const origin = toScreen({ x: 0, y: 0 })
  const gridOf = (step: number, name: string) => (
    <pattern id={`${id}${name}`} width={step * view.z} height={step * view.z} patternUnits="userSpaceOnUse" patternTransform={`translate(${origin.x} ${origin.y})`}>
      <path d={`M${step * view.z} 0H0V${step * view.z}`} className={`pe-grid-${name}`} />
    </pattern>
  )

  const end = tip()
  const start = chain?.last ?? from
  const pill = (at: Pt, text: string) => (
    <g transform={`translate(${at.x} ${at.y}) scale(${px})`} className="pe-pill">
      <rect x={-text.length * 3.6 - 7} y={-11} width={text.length * 7.2 + 14} height={22} rx={11} />
      <text y={4}>{text}</text>
    </g>
  )
  const ghostOpening = opening && ghost ? openingAt(base, opening, size, ghost) : null
  const ghostWall = ghostOpening && base.walls.find((w) => w.id === ghostOpening.opening.wallId)
  const ghostItem = armed?.type === 'item' && ghost ? itemAt(base, armed.kind, ghost) : null
  const ghostPose = ghostItem && ghost && snapItem(base, ghostItem, ghost)
  const ghostBuilding = armed?.type === 'building' && ghost ? attachRect(base, ghost, BUILDINGS[armed.kind].w, BUILDINGS[armed.kind].d) : null
  const ghostDevice = armed?.type === 'device' && ghost ? newPlacement(base, armed.kind, ghost) : null
  const focus = cursor?.p ?? (finger && toWorld(finger))

  const plan = (transform: string) => (
    <g transform={transform}>
      {below && <Walls level={below} below />}
      <Rooms level={level} />
      <Items level={level} />
      <Walls level={level} />
      <Openings level={level} />
      <Dims level={level} px={px} wallId={sel?.type === 'wall' ? sel.id : undefined} lang={lang} />
      <Placements level={level} px={px} />
      <RoomLabels level={level} px={px} lang={lang} />
      {sel && <Selection level={level} sel={sel} px={px} />}

      {cursor?.guides.map(([a, b], i) => {
        const far = lerp(a, b, 1 + (30 * px) / (dist(a, b) || 1))
        return <line key={i} className="pe-guide" x1={a.x} y1={a.y} x2={far.x} y2={far.y} />
      })}
      {rectA && cursor && (
        <>
          <rect className="pe-draft" x={Math.min(rectA.x, cursor.p.x)} y={Math.min(rectA.y, cursor.p.y)} width={Math.abs(cursor.p.x - rectA.x)} height={Math.abs(cursor.p.y - rectA.y)} />
          {Math.abs(cursor.p.x - rectA.x) > 60 * px && pill({ x: (rectA.x + cursor.p.x) / 2, y: Math.min(rectA.y, cursor.p.y) - 16 * px }, metres(Math.abs(cursor.p.x - rectA.x)))}
          {Math.abs(cursor.p.y - rectA.y) > 30 * px && pill({ x: Math.max(rectA.x, cursor.p.x) + 36 * px, y: (rectA.y + cursor.p.y) / 2 }, metres(Math.abs(cursor.p.y - rectA.y)))}
        </>
      )}
      {area && rectA && cursor && (
        <g className="pe-ghost" transform={`translate(${(rectA.x + cursor.p.x) / 2} ${(rectA.y + cursor.p.y) / 2})`}><ItemSymbol kind={area} w={Math.abs(cursor.p.x - rectA.x)} d={Math.abs(cursor.p.y - rectA.y)} /></g>
      )}
      {lining && start && end && dist(start, end) > 0.01 && (
        <>
          <line className="pe-draft pe-draft-wall" x1={start.x} y1={start.y} x2={end.x} y2={end.y} />
          {pill(add(lerp(start, end, 0.5), { x: 0, y: -18 * px }), typed ? `${typed} ${t('m')}` : metres(dist(start, end)))}
        </>
      )}
      {cursor && (lining || rectA || tool === 'room' || g.current?.kind === 'drag') && (
        <motion.circle
          key={cursor.kind === 'grid' ? 'grid' : `${cursor.kind}${cursor.p.x.toFixed(2)}${cursor.p.y.toFixed(2)}`}
          className="pe-snap" data-kind={cursor.kind} cx={(end ?? cursor.p).x} cy={(end ?? cursor.p).y}
          initial={{ r: 13 * px }} animate={{ r: (cursor.kind === 'grid' ? 3 : 6) * px }} transition={{ type: 'spring', stiffness: 700, damping: 26 }}
        />
      )}
      {ghostOpening && ghostWall && <OpeningSymbol o={ghostOpening.opening} wall={ghostWall} state={ghostOpening.ok ? 'ok' : 'bad'} />}
      {ghostItem && ghostPose && (
        <g className="pe-ghost" transform={`translate(${ghostPose.x} ${ghostPose.y}) rotate(${ghostPose.rot})`}>
          <ItemSymbol kind={ghostItem.kind} w={ghostItem.w} d={ghostItem.d} />
        </g>
      )}
      {ghostBuilding && <polygon className="pe-draft" points={pts(ghostBuilding)} />}
      {ghostDevice && <g className="pe-ghost"><Placements level={{ ...base, placements: [ghostDevice] }} px={px} /></g>}
    </g>
  )

  const loupe = finger && focus && (() => {
    const side = finger.y < 150
    const x = Math.max(8, Math.min(box.w - 128, side ? (finger.x > box.w / 2 ? finger.x - 170 : finger.x + 50) : finger.x - 60))
    return (
      <svg className="pe-loupe" width={120} height={120} style={{ left: x, top: side ? Math.max(8, finger.y - 60) : finger.y - 150 }} aria-hidden>
        {plan(`translate(60 60) scale(${view.z * 1.7}) translate(${-focus.x} ${-focus.y})`)}
        <path d="M60 50v20M50 60h20" className="pe-cross" />
      </svg>
    )
  })()

  return (
    <div
      ref={el} className="pe-canvas" tabIndex={0} role="application" aria-label={t('plan')}
      data-cursor={panning || g.current?.kind === 'pan' ? 'pan' : selecting ? undefined : 'draw'}
      onPointerDown={onDown} onPointerMove={onMove} onPointerUp={onUp} onPointerCancel={onCancel}
      onPointerLeave={() => !g.current && (setGhost(null), chain || setCursor(null))}
      onContextMenu={(e) => e.preventDefault()}
    >
      <svg width={box.w} height={box.h}>
        <defs>{gridOf(minor, 'minor')}{gridOf(major, 'major')}</defs>
        <rect width={box.w} height={box.h} fill={`url(#${id}minor)`} />
        <rect width={box.w} height={box.h} fill={`url(#${id}major)`} />
        {plan(`translate(${box.w / 2 - view.x * view.z} ${box.h / 2 - view.y * view.z}) scale(${view.z})`)}
      </svg>
      {loupe}
      {children}
    </div>
  )
}
