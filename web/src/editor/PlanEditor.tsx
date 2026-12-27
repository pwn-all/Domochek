import { AnimatePresence, MotionConfig, motion } from 'motion/react'
import { type KeyboardEvent, type PointerEvent, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { tr, useLang } from '../i18n'
import { faceRooms } from '../lib/face'
import { contours } from '../lib/geometry'
import type { Home, Level, OpeningKind } from '../lib/types'
import { toast } from '../lib/store'
import type { PlanEditorProps } from './api'
import { type Armed, Canvas, type CanvasHandle, type Tool } from './Canvas'
import './editor.css'
import { History } from './history'
import { Icon, type IconName } from './icons'
import { AREAS, type OpeningSize, type Sel, addFence, addLevel, duplicate, inLevel, nudge, remove } from './ops'
import { FencePanel, Inspector, LevelPanel, PRESETS, Palette, Presets, armedLabel, inspectorTitle } from './Panel'
import { t } from './strings'

const TOOLS: { tool: Tool; icon: IconName; code: string }[] = [
  { tool: 'select', icon: 'select', code: 'KeyV' }, { tool: 'room', icon: 'room', code: 'KeyR' }, { tool: 'wall', icon: 'wall', code: 'KeyW' }, { tool: 'fence', icon: 'fence', code: 'KeyP' },
  { tool: 'door', icon: 'door', code: 'KeyD' }, { tool: 'window', icon: 'window', code: 'KeyN' }, { tool: 'garage', icon: 'garage', code: 'KeyG' },
  { tool: 'add', icon: 'add', code: 'KeyF' },
]
const WIDE = 700

const exists = (level: Level, sel: Sel) =>
  sel.type === 'wall' ? level.walls.some((w) => w.id === sel.id)
  : sel.type === 'opening' ? level.openings.some((o) => o.id === sel.id)
  : sel.type === 'item' ? level.items.some((i) => i.id === sel.id)
  : sel.type === 'placement' ? level.placements.some((p) => p.id === sel.id)
  : contours(level).some((c) => c.id === sel.id)

export default function PlanEditor({ home, onChange, levelId, onLevel, firstRun, yard }: PlanEditorProps) {
  const lang = useLang()
  const root = useRef<HTMLDivElement>(null)
  const canvas = useRef<CanvasHandle>(null)
  const history = useRef<History>(null)
  history.current ??= new History(home, onChange)
  history.current.sync(home, onChange)

  const base = home.levels.find((l) => l.id === levelId) ?? home.levels[0]
  const [chosen, setTool] = useState<Tool>(() => (yard ? 'add' : base?.walls.length ? 'select' : 'room'))
  const [picked, setSel] = useState<Sel | null>(null)
  /** What is being dragged, and the floor it was dragged on: once another page has changed that one, it counts no more. */
  const [draft, setDraft] = useState<{ on: Level; level: Level } | null>(null)
  const [armed, setArmed] = useState<Armed | null>(null)
  const [sizes, setSizes] = useState<Record<OpeningKind, OpeningSize>>({ door: PRESETS.door[2]!, window: PRESETS.window[2]!, garage: PRESETS.garage[0]! })
  const [fence, setFence] = useState(1.8)
  const [wide, setWide] = useState(true)
  const [levelOpen, setLevelOpen] = useState(false)
  const [menu, setMenu] = useState(false)
  const [copyWalls, setCopyWalls] = useState(true)
  const [drawing, setDrawing] = useState(false)
  const [carrying, setCarrying] = useState(false)
  const [north, setNorth] = useState<number | null>(null)

  useLayoutEffect(() => {
    const ro = new ResizeObserver(([e]) => setWide(e!.contentRect.width >= WIDE))
    ro.observe(root.current!)
    return () => ro.disconnect()
  }, [])
  useEffect(() => {
    // Braces matter: scrollIntoView returns a promise in newer browsers, and an effect must not.
    root.current?.querySelector('[role=tab][aria-selected=true]')?.scrollIntoView({ block: 'nearest', inline: 'nearest' })
  }, [levelId, wide])
  // The level can vanish under us: undo, or the app changing the document.
  useEffect(() => {
    if (base && base.id !== levelId) onLevel(base.id)
  })

  // A button that has just vanished, such as Delete, leaves the focus on the page, and Ctrl+Z is wanted right then.
  const keys = useRef<((e: KeyboardEvent) => void) | null>(null)
  keys.current = null
  useEffect(() => {
    const press = (e: globalThis.KeyboardEvent) => { if (e.target === document.body) keys.current?.(e as unknown as KeyboardEvent) }
    window.addEventListener('keydown', press)
    return () => window.removeEventListener('keydown', press)
  }, [])

  const level = draft && draft.on === base ? draft.level : base
  const sel = useMemo(() => (picked && level && exists(level, picked) ? picked : null), [picked, level])

  if (!base || !level)
    return (
      <div className="pe" ref={root}>
        <div className="pe-hint pe-first">
          <button type="button" className="pe-action" onClick={() => { const made = addLevel(home, 'floor', t('groundFloor'), false); onChange(made.home); onLevel(made.id) }}>
            <Icon name="plus" />{t('firstLevel')}
          </button>
        </div>
      </div>
    )

  // Only the ground has something to fence in.
  const tools = TOOLS.filter((x) => x.tool !== 'fence' || (home.kind === 'house' && base === home.levels.find((l) => l.kind !== 'basement')))
  const tool = tools.some((x) => x.tool === chosen) ? chosen : 'select'
  const commit = (next: Home) => {
    setDraft(null)
    // As the app will keep it: furniture turned to a wall turns back, and that is no step to undo.
    history.current!.commit(faceRooms(next))
  }
  const commitLevel = (next: Level | null, nextSel?: Sel | null) => {
    if (next === base && nextSel === null) return toast(t('holds'), 'error')
    if (next && next !== base) commit(inLevel(home, base.id, () => next))
    if (next && nextSel !== undefined) setSel(nextSel)
  }
  const pickTool = (next: Tool) => {
    setTool(next)
    setArmed(null)
    setLevelOpen(false)
    if (next !== 'select') setSel(null)
  }
  const undo = () => (canvas.current?.cancel(), history.current!.undo())
  const redo = () => (canvas.current?.cancel(), history.current!.redo())

  const onKey = (e: KeyboardEvent) => {
    if ((e.target as HTMLElement).closest('input, textarea, select')) return
    const mod = e.ctrlKey || e.metaKey
    // Physical keys, so shortcuts also work on a Russian layout.
    if (mod && e.code === 'KeyZ') return void (e.preventDefault(), e.shiftKey ? redo() : undo())
    if (mod && e.code === 'KeyY') return void (e.preventDefault(), redo())
    if (mod && e.code === 'KeyD' && sel) {
      e.preventDefault()
      const d = duplicate(base, sel)
      return void (d && commitLevel(d.level, d.sel))
    }
    if (mod || e.altKey) return
    if (canvas.current?.key(e)) return void e.preventDefault()
    if (e.key === 'Escape') {
      if (canvas.current?.cancel()) return
      if (menu) setMenu(false)
      else if (armed) setArmed(null)
      else if (sel) setSel(null)
      else pickTool('select')
    } else if ((e.key === 'Delete' || e.key === 'Backspace') && sel) commitLevel(remove(base, sel), null)
    else if (e.key.startsWith('Arrow') && sel) {
      e.preventDefault()
      const k = e.shiftKey ? 0.25 : 0.05
      commitLevel(nudge(base, sel, { x: e.key === 'ArrowLeft' ? -k : e.key === 'ArrowRight' ? k : 0, y: e.key === 'ArrowUp' ? -k : e.key === 'ArrowDown' ? k : 0 }))
    } else if (e.key === 'Home') canvas.current?.fit()
    else {
      const hit = tools.find((x) => x.code === e.code)
      if (hit) pickTool(hit.tool)
    }
  }

  keys.current = onKey

  const newLevel = (kind: Level['kind']) => {
    // One below may be gone, and the others keep their names.
    let n = home.levels.filter((l) => l.kind === 'floor').length + 1
    while (home.levels.some((l) => l.name === t('floorN', { n }))) n++
    const made = addLevel(home, kind, kind === 'floor' ? t('floorN', { n }) : t(kind), copyWalls)
    commit(made.home)
    onLevel(made.id)
    setMenu(false)
    setSel(null)
  }

  // North: the arrow shows where north is on the plan; turning it sets the bearing of the plan's top.
  const northDeg = north ?? home.northDeg
  const turnNorth = (e: PointerEvent<HTMLButtonElement>) => {
    if (!e.currentTarget.hasPointerCapture(e.pointerId)) return
    const r = e.currentTarget.getBoundingClientRect()
    const a = (Math.atan2(e.clientX - (r.left + r.width / 2), -(e.clientY - (r.top + r.height / 2))) * 180) / Math.PI
    setNorth((360 - Math.round(a / 5) * 5) % 360)
  }
  const setNorthDeg = (v: number) => commit({ ...home, northDeg: ((v % 360) + 360) % 360 })

  const opening = tool === 'door' || tool === 'window' || tool === 'garage' ? tool : null
  const panel = sel ? { title: inspectorTitle(level, sel), close: () => setSel(null), body: <Inspector home={home} level={level} sel={sel} onLevel={commitLevel} /> }
    : opening ? { title: t(opening), close: () => pickTool('select'), body: <Presets kind={opening} size={sizes[opening]} onSize={(s) => setSizes({ ...sizes, [opening]: s })} /> }
    : tool === 'fence' && !drawing ? { title: t('fence'), close: () => pickTool('select'), body: <FencePanel level={level} height={fence} onHeight={setFence} onAll={() => commitLevel(addFence(base, fence))} /> }
    : tool === 'add' && (wide || !armed || carrying) ? { title: t('add'), close: () => pickTool('select'), body: <Palette armed={armed} devices={!firstRun} canvas={canvas} lang={lang} onArm={setArmed} onCarry={setCarrying} start={yard ? 'outdoor' : 'all'} onFence={tools.some((x) => x.tool === 'fence') ? () => pickTool('fence') : undefined} /> }
    : wide || levelOpen ? { title: t('levelSettings', { name: base.name }), close: wide ? null : () => setLevelOpen(false), body: <LevelPanel key={base.id} home={home} level={base} onHome={commit} onLevelGone={(next) => (commit(next), setLevelOpen(false))} /> }
    : null
  const hint = armed ? t(armed.type === 'item' && AREAS.has(armed.kind) ? 'hintArea' : 'hintPlace', { name: armedLabel(armed) }) : tool === 'room' ? t('hintRoom') : tool === 'wall' || tool === 'fence' ? t(drawing ? 'hintWallNext' : tool === 'fence' ? 'hintFence' : 'hintWall') : opening ? t(opening === 'door' ? 'hintDoor' : 'hintOpening') : null

  return (
    <MotionConfig reducedMotion="user">
      <div className="pe" ref={root} data-wide={wide || undefined} onKeyDown={onKey}>
        <Canvas
          ref={canvas} home={home} level={level} base={base} below={home.levels[home.levels.indexOf(base) - 1]} tool={tool} sel={sel} armed={armed}
          size={sizes[opening ?? 'door']} fence={tool === 'fence' ? fence : undefined} lang={lang} pad={wide ? { top: 56, right: 304, bottom: 0, left: 76 } : { top: 56, right: 0, bottom: 72, left: 0 }}
          onSelect={(s) => (setSel(s), s && setLevelOpen(false))} onDraft={(level) => setDraft(level && { on: base, level })} onCommit={commit} onDrawing={setDrawing}
          onPlaced={(s) => (setSel(s), setArmed(null), setTool('select'))}
        >
          {!base.walls.length && !base.items.length && !base.placements.length && !drawing && !armed && (
            <div className="pe-hint pe-first">
              <strong>{t(firstRun ? 'firstTitle' : 'emptyTitle')}</strong>
              <span>{t(firstRun ? 'firstText' : 'emptyText')}</span>
            </div>
          )}
        </Canvas>

        <header className="pe-top">
          <div className="pe-levels" role="tablist" aria-label={t('levels')}>
            {home.levels.map((l) => (
              <button
                type="button" role="tab" key={l.id} aria-selected={l.id === base.id}
                aria-label={l.id === base.id ? t('levelSettings', { name: l.name }) : l.name}
                onClick={() => (l.id === base.id ? (setLevelOpen(!levelOpen), setSel(null), setTool('select'), setArmed(null)) : (onLevel(l.id), setSel(null)))}
              >
                {l.name}{l.id === base.id && !wide && <Icon name="gear" />}
              </button>
            ))}
            <button type="button" className="pe-round" aria-label={t('addLevel')} aria-expanded={menu} onClick={() => setMenu(!menu)}><Icon name="plus" /></button>
          </div>
          <div className="pe-bar">
            <button type="button" className="pe-round" aria-label={t('undo')} disabled={!history.current.canUndo} onClick={undo}><Icon name="undo" /></button>
            <button type="button" className="pe-round" aria-label={t('redo')} disabled={!history.current.canRedo} onClick={redo}><Icon name="redo" /></button>
            <button type="button" className="pe-round" aria-label={t('fit')} onClick={() => canvas.current?.fit()}><Icon name="fit" /></button>
          </div>
          {menu && (
            <div className="pe-menu" role="menu" aria-label={t('addLevel')}>
              <button type="button" role="menuitem" onClick={() => newLevel('floor')}>{t('floorAbove')}</button>
              <button type="button" role="menuitem" disabled={home.levels.some((l) => l.kind === 'attic')} onClick={() => newLevel('attic')}>{t('attic')}</button>
              <button type="button" role="menuitem" disabled={home.levels.some((l) => l.kind === 'basement')} onClick={() => newLevel('basement')}>{t('basement')}</button>
              <label><input type="checkbox" checked={copyWalls} onChange={(e) => setCopyWalls(e.target.checked)} />{t('copyWalls')}</label>
            </div>
          )}
        </header>

        <AnimatePresence>
          {hint && (
            <motion.div key={hint} className="pe-hint pe-tip" role="status" initial={{ opacity: 0, y: -6 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0 }}>
              <span>{hint}</span>
              {drawing && (tool === 'wall' || tool === 'fence') && <button type="button" onClick={() => canvas.current?.finish()}>{t('done')}</button>}
              {armed && <button type="button" onClick={() => setArmed(null)}>{t('cancel')}</button>}
            </motion.div>
          )}
        </AnimatePresence>

        <button
          type="button" className="pe-north" aria-label={t('north', { n: northDeg })}
          onPointerDown={(e) => e.currentTarget.setPointerCapture(e.pointerId)} onPointerMove={turnNorth}
          onPointerCancel={() => setNorth(null)}
          onPointerUp={() => (north !== null && north !== home.northDeg && setNorthDeg(north), setNorth(null))}
          onKeyDown={(e) => {
            if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return
            e.stopPropagation()
            setNorthDeg(home.northDeg + (e.key === 'ArrowLeft' ? -5 : 5))
          }}
        >
          <svg viewBox="-24 -24 48 48" width={48} height={48} aria-hidden style={{ transform: `rotate(${-northDeg}deg)` }}>
            <circle r={21} />
            <path d="M0 -5L6 14L0 10L-6 14Z" />
            <text y={-8}>{tr('N', 'С')}</text>
          </svg>
        </button>

        <nav className="pe-tools" aria-label={t('plan')}>
          {tools.map(({ tool: x, icon, code }) => (
            <button type="button" key={x} aria-pressed={tool === x} aria-keyshortcuts={code.slice(3)} title={`${t(x)} (${code.slice(3)})`} onClick={() => pickTool(x)}>
              {tool === x && <motion.span layoutId="pe-tool" className="pe-tool-on" transition={{ type: 'spring', stiffness: 520, damping: 38 }} />}
              <Icon name={icon} />
              <span>{t(x === 'garage' ? 'garageTool' : x)}</span>
            </button>
          ))}
        </nav>

        <AnimatePresence initial={false}>
          {panel && (
            <motion.aside
              key={wide ? 'side' : 'sheet'} className="pe-panel" data-carrying={carrying || undefined} aria-label={panel.title}
              initial={wide ? { opacity: 0 } : { y: '100%' }} animate={wide ? { opacity: 1 } : { y: 0 }} exit={wide ? { opacity: 0 } : { y: '100%' }}
              transition={{ type: 'spring', stiffness: 420, damping: 40 }}
            >
              <header>
                <h2>{panel.title}</h2>
                {panel.close && <button type="button" className="pe-round" aria-label={t('close')} onClick={panel.close}><Icon name="close" /></button>}
              </header>
              <div className="pe-body">{panel.body}</div>
            </motion.aside>
          )}
        </AnimatePresence>
      </div>
    </MotionConfig>
  )
}
