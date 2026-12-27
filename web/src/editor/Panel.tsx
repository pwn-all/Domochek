// What the side panel (or the phone's bottom sheet) shows: exact numbers for the selection, the palette, level settings.
import { type PointerEvent, type ReactNode, type RefObject, useEffect, useId, useRef, useState } from 'react'
import { type Lang, pick } from '../i18n'
import { turned } from '../lib/face'
import { CATALOG, canTurn, type CatalogGroup, DEVICE_KINDS, FITS, ROOM_TYPES, catalogEntry, kindOf } from '../lib/catalog'
import { contours, reachOf, spotIn, wallLength } from '../lib/geometry'
import type { DeviceKind, Home, Item, Level, OpeningKind, RoomType } from '../lib/types'
import type { Armed, CanvasHandle } from './Canvas'
import { Icon, type IconName } from './icons'
import {
  BUILDINGS, bounds, type BuildingKind, type OpeningSize, type Sel, deleteLevel, duplicate, newId, nextRoomName, patchItem, patchLevel, patchOpening,
  patchPlacement, patchWall, remove, setRoom, setWallLength,
} from './ops'
import { coverWalls, isShelter, shelterOf } from '../scene/shelter'
import { metres, num, sqm, t } from './strings'
import { ItemSymbol } from './symbols'

export const PRESETS: Record<OpeningKind, OpeningSize[]> = {
  door: [{ width: 0.7, height: 2.1, sill: 0 }, { width: 0.8, height: 2.1, sill: 0 }, { width: 0.9, height: 2.1, sill: 0 }, { width: 1.6, height: 2.1, sill: 0 }],
  window: [{ width: 0.6, height: 0.6, sill: 1.5 }, { width: 1, height: 1.4, sill: 0.9 }, { width: 1.4, height: 1.4, sill: 0.9 }, { width: 2, height: 1.4, sill: 0.9 }, { width: 2.4, height: 2.2, sill: 0.05 }],
  garage: [{ width: 2.5, height: 2.1, sill: 0 }, { width: 3, height: 2.2, sill: 0 }, { width: 5, height: 2.2, sill: 0 }],
}

const round = (v: number) => Math.round(v * 1000) / 1000

/** A number with steppers. Typing is free; the value is taken on Enter or when the field is left. */
export function Num({ label, value, unit = t('m'), step = 0.05, min = 0, max = 99, digits = 2, onChange }: {
  label: string; value: number; unit?: string; step?: number; min?: number; max?: number; digits?: number; onChange: (v: number) => void
}) {
  const [text, setText] = useState<string | null>(null), id = useId()
  const set = (v: number) => {
    const next = round(Math.max(min, Math.min(max, v)))
    if (Number.isFinite(next) && next !== value) onChange(next)
  }
  const take = () => {
    if (text !== null) set(parseFloat(text.replace(',', '.')))
    setText(null)
  }
  return (
    // For the input: a label alone belongs to its first control, and a tap on the word would press "Less".
    <label className="pe-field" htmlFor={id}>
      <span>{label}</span>
      <span className="pe-num">
        <button type="button" aria-label={`${label}: ${t('less')}`} onClick={() => set(value - step)}><Icon name="minus" /></button>
        <input
          id={id} aria-label={label} inputMode="decimal" value={text ?? num(value, digits)} onChange={(e) => setText(e.target.value)} onBlur={take}
          onFocus={(e) => e.target.select()} onKeyDown={(e) => e.key === 'Enter' && e.currentTarget.blur()}
        />
        <i>{unit}</i>
        <button type="button" aria-label={`${label}: ${t('more')}`} onClick={() => set(value + step)}><Icon name="plus" /></button>
      </span>
    </label>
  )
}

function Text({ label, value, placeholder, onChange }: { label: string; value: string; placeholder?: string; onChange: (v: string) => void }) {
  const [text, setText] = useState<string | null>(null)
  const take = () => {
    if (text !== null && text.trim() && text.trim() !== value) onChange(text.trim())
    setText(null)
  }
  return (
    <label className="pe-field">
      <span>{label}</span>
      <input className="pe-text" value={text ?? value} placeholder={placeholder} onChange={(e) => setText(e.target.value)} onBlur={take} onKeyDown={(e) => e.key === 'Enter' && e.currentTarget.blur()} />
    </label>
  )
}

function Chips<T extends string | number>({ label, options, value, onPick }: { label: string; options: { value: T; label: string }[]; value: T | undefined; onPick: (v: T) => void }) {
  return (
    <div className="pe-field" role="group" aria-label={label}>
      <span>{label}</span>
      <div className="pe-chips">
        {options.map((o) => (
          <button type="button" key={o.value} aria-pressed={o.value === value} onClick={() => onPick(o.value)}>{o.label}</button>
        ))}
      </div>
    </div>
  )
}

const Action = ({ icon, label, danger, onClick }: { icon: IconName; label: string; danger?: boolean; onClick: () => void }) => (
  <button type="button" className="pe-action" data-danger={danger || undefined} onClick={onClick}><Icon name={icon} />{label}</button>
)

const sizeLabel = (s: OpeningSize) => `${num(s.width, 1)} × ${num(s.height, 1)}`
const sizeIndex = (kind: OpeningKind, s: OpeningSize) => PRESETS[kind].findIndex((p) => p.width === s.width && p.height === s.height && p.sill === s.sill)

/** Size presets while a door, window or garage door tool is active. */
export function Presets({ kind, size, onSize }: { kind: OpeningKind; size: OpeningSize; onSize: (s: OpeningSize) => void }) {
  return (
    <Chips label={`${t('size')}, ${t('m')}`} value={sizeIndex(kind, size)} onPick={(i) => onSize(PRESETS[kind][i]!)} options={PRESETS[kind].map((p, i) => ({ value: i, label: sizeLabel(p) }))} />
  )
}

/** Height for the fence tool, and the whole fence at one tap while there is none. */
export function FencePanel({ level, height, onHeight, onAll }: { level: Level; height: number; onHeight: (v: number) => void; onAll: () => void }) {
  return (
    <>
      <Chips label={`${t('height')}, ${t('m')}`} value={height} onPick={onHeight} options={[1, 1.5, 1.8, 2, 2.5].map((v) => ({ value: v, label: num(v, 1) }))} />
      {bounds(level) && !level.walls.some((w) => w.fence) && <div className="pe-actions"><Action icon="fence" label={t('fenceAll')} onClick={onAll} /></div>}
      <p className="pe-note">{t('fenceNote')}</p>
    </>
  )
}

interface InspectorProps {
  home: Home
  level: Level
  sel: Sel
  /** Null means the edit was not possible; nothing happens. */
  onLevel: (next: Level | null, sel?: Sel | null) => void
}

export function inspectorTitle(level: Level, sel: Sel): string {
  switch (sel.type) {
    case 'wall': return t(level.walls.find((w) => w.id === sel.id)?.fence ? 'fence' : 'wall')
    case 'opening': return t(level.openings.find((o) => o.id === sel.id)?.kind ?? 'door')
    case 'item': { const c = catalogEntry(level.items.find((i) => i.id === sel.id)?.kind ?? ''); return c ? pick(c) : '' }
    case 'placement': { const p = level.placements.find((p) => p.id === sel.id); return p ? pick(kindOf(p.kind)) : t('device') }
    case 'room': return contours(level).find((c) => c.id === sel.id)?.label?.name ?? t('room')
  }
}

/** Exact numbers for whatever is selected. */
export function Inspector({ home, level, sel, onLevel }: InspectorProps) {
  const actions = (
    <div className="pe-actions">
      {sel.type === 'item' && <Action icon="rotate" label={t('rotate')} onClick={() => { const it = level.items.find((i) => i.id === sel.id); if (it) onLevel(patchItem(level, it.id, { rot: turned(level, it, 90) })) }} />}
      {sel.type !== 'room' && <Action icon="copy" label={t('duplicate')} onClick={() => { const d = duplicate(level, sel); if (d) onLevel(d.level, d.sel) }} />}
      <Action icon="trash" label={t('delete')} danger onClick={() => onLevel(remove(level, sel), null)} />
    </div>
  )
  switch (sel.type) {
    case 'wall': {
      const w = level.walls.find((w) => w.id === sel.id), roof = coverWalls(level, sel.id)
      return w ? (
        <>
          <Num label={t('length')} value={wallLength(w)} min={0.1} max={1000} onChange={(v) => onLevel(setWallLength(level, w.id, v))} />
          {w.fence ? <Num label={t('height')} value={w.fence} min={0.4} max={4} step={0.1} onChange={(fence) => onLevel(patchWall(level, w.id, { fence }))} /> : <Chips label={`${t('thickness')}, ${t('m')}`} value={w.thickness} onPick={(v) => onLevel(patchWall(level, w.id, { thickness: v }))} options={[0.1, 0.15, 0.2, 0.3, 0.4].map((v) => ({ value: v, label: num(v) }))} />}
          {roof && <div className="pe-actions"><Action icon="roof" label={t('coverWalls')} onClick={() => { const id = newId('i'); onLevel({ ...level, items: [...level.items, { ...roof, id }] }, { type: 'item', id }) }} /></div>}
          {actions}
        </>
      ) : null
    }
    case 'opening': {
      const o = level.openings.find((o) => o.id === sel.id)
      const set = (patch: Parameters<typeof patchOpening>[2]) => o && onLevel(patchOpening(level, o.id, patch))
      return o ? (
        <>
          <Chips label={`${t('size')}, ${t('m')}`} value={sizeIndex(o.kind, o)} onPick={(i) => set(PRESETS[o.kind][i]!)} options={PRESETS[o.kind].map((p, i) => ({ value: i, label: sizeLabel(p) }))} />
          <Num label={t('width')} value={o.width} min={0.3} max={8} onChange={(width) => set({ width })} />
          <Num label={t('height')} value={o.height} min={0.3} max={4} onChange={(height) => set({ height })} />
          {o.kind === 'window' && <Num label={t('sill')} value={o.sill} max={3} onChange={(sill) => set({ sill })} />}
          {o.kind === 'door' && (
            <div className="pe-actions">
              <Action icon="flipSide" label={t('flipSide')} onClick={() => set({ side: o.side === -1 ? 1 : -1 })} />
              {o.width < 1.4 && <Action icon="flipHinge" label={t('flipHinge')} onClick={() => set({ hinge: o.hinge === -1 ? 1 : -1 })} />}
            </div>
          )}
          {actions}
        </>
      ) : null
    }
    case 'item': {
      const it = level.items.find((i) => i.id === sel.id)
      if (!it) return null
      const set = (patch: Partial<Item>) => onLevel(patchItem(level, it.id, patch))
      const energy = (key: keyof NonNullable<Item['energy']>, label: string, unit: string, step: number, max: number, digits = 2) =>
        it.energy?.[key] !== undefined && <Num label={label} unit={unit} step={step} max={max} digits={digits} value={it.energy[key]} onChange={(v) => set({ energy: { ...it.energy, [key]: v } })} />
      return (
        <>
          {energy('kwp', t('kwp'), '', 0.1, 100)}
          {energy('tiltDeg', t('tilt'), t('deg'), 5, 90, 0)}
          {energy('kwh', t('kwh'), '', 0.5, 500)}
          {energy('kw', t('kw'), '', 0.5, 100)}
          {it.mount && <Chips label={t('mount')} value={it.mount} onPick={(mount) => set({ mount })} options={[{ value: 'roof', label: t('roof') }, { value: 'ground', label: t('ground') }]} />}
          <Num label={t('width')} value={it.w} min={0.1} max={60} onChange={(w) => set({ w })} />
          <Num label={t('depth')} value={it.d} min={0.05} max={60} onChange={(d) => set({ d })} />
          {isShelter(it.kind) && shelterOf(level, it).onWalls ? <p className="pe-note">{t('onWalls')}</p> : <Num label={t('height')} value={it.h} min={0.01} max={10} onChange={(h) => set({ h })} />}
          <Num label={t('rotation')} unit={t('deg')} digits={0} step={15} min={-15} max={375} value={it.rot} onChange={(rot) => set({ rot: turned(level, it, rot - it.rot) })} />
          {actions}
        </>
      )
    }
    case 'placement': {
      const p = level.placements.find((p) => p.id === sel.id)
      return p ? (
        <>
          {!(p.anchor.type === 'point' && p.anchor.on) && <Num label={t('mountHeight')} value={p.anchor.height} max={reachOf(level.walls.find((w) => p.anchor.type === 'wall' && w.id === p.anchor.wallId), 6)} onChange={(height) => onLevel(patchPlacement(level, p.id, (x) => ({ ...x, anchor: { ...x.anchor, height } })))} />}
          {canTurn(p) && <Num label={t('rotation')} unit={t('deg')} digits={0} step={15} min={-15} max={375} value={p.rot} onChange={(rot) => onLevel(patchPlacement(level, p.id, (x) => ({ ...x, rot: (rot + 360) % 360 })))} />}
          {!p.deviceId && <p className="pe-note">{t('notBound')}</p>}
          {actions}
        </>
      ) : null
    }
    case 'room': {
      const c = contours(level).find((c) => c.id === sel.id)
      if (!c) return null
      const room = c.label, at = room?.anchor ?? spotIn(c)
      const name = (type: RoomType, name: string) => {
        const made = setRoom(level, at, type, name)
        if (made) onLevel(made.level, { type: 'room', id: made.id })
      }
      // A name the user typed is theirs; one we generated follows the type.
      const generated = !room || (Object.hasOwn(ROOM_TYPES, room.type) && new RegExp(`^${pick(ROOM_TYPES[room.type])}( \\d+)?$`).test(room.name))
      return (
        <>
          <Chips
            label={t('roomType')} value={room?.type} options={(Object.keys(ROOM_TYPES) as RoomType[]).map((k) => ({ value: k, label: pick(ROOM_TYPES[k]) }))}
            onPick={(type) => name(type, generated ? nextRoomName(home, type, room?.id) : room.name)}
          />
          <Text label={t('name')} value={room?.name ?? ''} placeholder={pick(ROOM_TYPES.other)} onChange={(v) => name(room?.type ?? 'other', v)} />
          <p className="pe-note">{t('area')}: {sqm(c.area)}</p>
          {room && <div className="pe-actions"><Action icon="trash" label={t('unname')} onClick={() => onLevel(remove(level, { type: 'room', id: room.id }), null)} /></div>}
        </>
      )
    }
  }
}

/** Level and house settings, shown when nothing is selected. */
export function LevelPanel({ home, level, onHome, onLevelGone }: { home: Home; level: Level; onHome: (next: Home) => void; onLevelGone: (next: Home) => void }) {
  const [asking, setAsking] = useState(false)
  return (
    <>
      <Text label={t('levelName')} value={level.name} onChange={(name) => onHome(patchLevel(home, level.id, { name }))} />
      <Num label={t('ceiling')} value={level.height} min={1.8} max={6} onChange={(height) => onHome(patchLevel(home, level.id, { height }))} />
      <p className="pe-note">{t('elevation', { n: metres(level.elevation) })}</p>
      {deleteLevel(home, level.id) !== home && (asking ? (
        <div className="pe-confirm" role="alertdialog" aria-label={t('deleteLevel')}>
          <p>{t('deleteAsk', { name: level.name })}</p>
          <div className="pe-actions">
            <Action icon="trash" label={t('delete')} danger onClick={() => (setAsking(false), onLevelGone(deleteLevel(home, level.id)))} />
            <Action icon="close" label={t('cancel')} onClick={() => setAsking(false)} />
          </div>
        </div>
      ) : (
        <div className="pe-actions"><Action icon="trash" label={t('deleteLevel')} danger onClick={() => setAsking(true)} /></div>
      ))}
      <h3>{t('house')}</h3>
      <Chips label={t('roofType')} value={home.roof} onPick={(roof) => onHome({ ...home, roof })} options={(['gable', 'flat', 'none'] as const).map((r) => ({ value: r, label: t(`roof_${r}`) }))} />
      <Num label={t('northField')} unit={t('deg')} digits={0} step={15} min={-15} max={375} value={home.northDeg} onChange={(v) => onHome({ ...home, northDeg: (v + 360) % 360 })} />
    </>
  )
}

// ── Palette ──────────────────────────────────────────────────────────────────────────────────────────────────

type Group = 'building' | CatalogGroup | 'device'
interface Entry { armed: Armed; group: Group; label: string; words: string; thumb: ReactNode }

export const armedLabel = (a: Armed): string =>
  a.type === 'item' ? pick(catalogEntry(a.kind) ?? { en: a.kind, ru: a.kind }) : a.type === 'device' ? pick(DEVICE_KINDS[a.kind]) : t(`b_${a.kind}`)

const thumb = (w: number, d: number, inner: ReactNode) => {
  const m = Math.max(w, d) * 0.58
  return <svg className="pe-thumb" viewBox={`${-m} ${-m} ${m * 2} ${m * 2}`} aria-hidden>{inner}</svg>
}

function entries(devices: boolean): Entry[] {
  const buildings = (Object.keys(BUILDINGS) as BuildingKind[]).map((kind): Entry => {
    const b = BUILDINGS[kind]
    return {
      armed: { type: 'building', kind }, group: 'building', label: t(`b_${kind}`), words: `${t(`b_${kind}`)} ${kind}`,
      thumb: thumb(b.w, b.d, <g className="pe-sym"><rect className="pe-thumb-wall" x={-b.w / 2} y={-b.d / 2} width={b.w} height={b.d} />{kind === 'garage' && <line className="pe-thumb-gap" x1={-1.25} y1={b.d / 2} x2={1.25} y2={b.d / 2} />}</g>),
    }
  })
  const items = Object.entries(CATALOG).map(([kind, c]): Entry => ({
    armed: { type: 'item', kind }, group: c.group, label: pick(c), words: `${pick(c)} ${c.en} ${c.ru} ${c.search ?? ''}`, thumb: thumb(c.w, c.d, <ItemSymbol kind={kind} w={c.w} d={c.d} />),
  }))
  const dots = (Object.keys(DEVICE_KINDS) as DeviceKind[]).map((kind): Entry => {
    const k = DEVICE_KINDS[kind]
    return { armed: { type: 'device', kind }, group: 'device', label: pick(k), words: `${pick(k)} ${k.en} ${k.ru} ${k.search}`, thumb: thumb(1, 1, <g className="pe-device"><circle r={0.2} /></g>) }
  })
  return [...buildings, ...items, ...(devices ? dots : [])]
}

const sameArmed = (a: Armed | null, b: Armed) => a?.type === b.type && a.kind === b.kind

/** Everything that can be put on the plan. Tap an entry and then the plan, or drag it there. */
export function Palette({ armed, devices, canvas, onArm, onCarry, start, onFence }: {
  start: Group | 'all'; onFence: (() => void) | undefined
  armed: Armed | null; devices: boolean; canvas: RefObject<CanvasHandle | null>; onArm: (a: Armed | null) => void; onCarry: (carrying: boolean) => void; lang: Lang
}) {
  const [query, setQuery] = useState('')
  const [group, setGroup] = useState<Group | 'all'>(start)
  const drag = useRef<{ x: number; y: number; active: boolean } | null>(null)
  // Another tool was chosen by a key while something was carried.
  useEffect(() => () => { if (drag.current?.active) (canvas.current?.carry(null), onCarry(false)) }, [])
  const all = entries(devices)
  const groups = [...new Set(all.map((e) => e.group))]
  const q = query.trim().toLowerCase()
  const list = all.filter((e) => (q ? e.words.toLowerCase().includes(q) : group === 'all' || e.group === group || (group === 'outdoor' && e.armed.type === 'device' && FITS.ground.includes(e.armed.kind))))

  const fence = onFence && (q ? 'fence забор ограда ограждение периметр калитка'.includes(q) : group === 'outdoor' || group === 'all')

  // A finger hides what it carries, so on touch the ghost rides a little above it.
  const client = (e: PointerEvent) => ({ x: e.clientX, y: e.clientY - (e.pointerType === 'mouse' ? 0 : 48) })
  const tile = (entry: Entry) => ({
    onPointerDown: (e: PointerEvent<HTMLButtonElement>) => {
      // From the start: a quick mouse is off the tile before it has moved over it.
      e.currentTarget.setPointerCapture(e.pointerId)
      drag.current = { x: e.clientX, y: e.clientY, active: false }
    },
    onPointerMove: (e: PointerEvent<HTMLButtonElement>) => {
      const d = drag.current
      if (!d) return
      if (!d.active && Math.hypot(e.clientX - d.x, e.clientY - d.y) > 10) {
        d.active = true
        onArm(entry.armed)
        onCarry(true)
      }
      if (d.active) canvas.current?.carry(client(e))
    },
    onPointerUp: (e: PointerEvent) => {
      if (drag.current?.active) (canvas.current?.carry(client(e), true), onCarry(false))
      else drag.current = null
    },
    onPointerCancel: () => {
      if (drag.current?.active) (canvas.current?.carry(null), onCarry(false), onArm(null))
      drag.current = null
    },
    // The click that follows a drag must not arm the entry again.
    onClick: () => {
      if (!drag.current?.active) onArm(sameArmed(armed, entry.armed) ? null : entry.armed)
      drag.current = null
    },
  })

  return (
    <>
      <label className="pe-search">
        <Icon name="search" />
        <input type="search" value={query} placeholder={t('search')} aria-label={t('search')} onChange={(e) => setQuery(e.target.value)} />
      </label>
      {!q && (
        <div className="pe-chips pe-groups" role="group" aria-label={t('add')}>
          <button type="button" aria-pressed={group === 'all'} onClick={() => setGroup('all')}>{t('all')}</button>
          {groups.map((g) => <button type="button" key={g} aria-pressed={group === g} onClick={() => setGroup(g)}>{t(`g_${g}`)}</button>)}
        </div>
      )}
      <div className="pe-tiles">
        {fence && <button type="button" className="pe-tile" onClick={onFence}><Icon name="fence" /><span>{t('fence')}</span></button>}
        {list.map((e) => (
          <button type="button" key={e.armed.type + e.armed.kind} className="pe-tile" aria-pressed={sameArmed(armed, e.armed)} {...tile(e)}>
            {e.thumb}
            <span>{e.label}</span>
          </button>
        ))}
        {!list.length && !fence && <p className="pe-note">{t('nothing')}</p>}
      </div>
    </>
  )
}
