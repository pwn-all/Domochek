// Markers and labels: DOM elements kept over their 3D anchors, so text stays crisp at any zoom.
import { useFrame, useThree } from '@react-three/fiber'
import { useEffect, useMemo, useRef, type ReactNode } from 'react'
import * as THREE from 'three'
import { dangerOf, doing, isOpen, isSeeing } from '../lib/device-ui'
import { contourAt, footprints, pointInPolygon, spotIn } from '../lib/geometry'
import { powerOf } from '../lib/power'
import type { Device, DeviceKind, Home, Id, Level } from '../lib/types'
import type { HouseSceneProps } from './api'
import { ICONS } from './devices'
import type { energyNodes } from './energy'
import { wells } from './pose'
import { spotOf, type Roof } from './roof'
import { FLOATS, hung, phase, unhung, type Runtime, type Spot } from './runtime'
import { contoursOf, formatPower, formatTemp, lampState, markerValue, MODE_KINDS, roomOf, roomPower, roomTemps } from './scales'
import { table } from '../lib/table'

const Icon = ({ kind }: { kind: DeviceKind | 'home' }) => (
  <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
    <path d={ICONS[kind] ?? ICONS.other} />
  </svg>
)

const ALERT: Partial<Record<DeviceKind, (d: Device) => boolean>> = table({
  contact: isOpen,
  gate: isOpen,
  motion: isSeeing,
  camera: isSeeing,
  lock: isOpen,
})
export const alerts = (kind: DeviceKind, d: Device | undefined) => !!d?.online && (!!dangerOf(d) || !!ALERT[kind]?.(d))

/** Width of a chip in px, estimated so the frame loop never has to measure the DOM. */
const chipWidth = (value: string | null) => (value ? 36 + value.length * 7 : 28)

interface Props {
  home: Home
  devices: Record<Id, Device>
  mode: HouseSceneProps['mode']
  selected: HouseSceneProps['selected']
  /** Level whose rooms are labelled; null when none is singled out. */
  levelId: Id | null
  /** The picture is about this room alone: nothing else is marked, and its name stands elsewhere. */
  only?: Id | null
  /** What the camera has gone up to: a marker would only cover it. */
  near?: Id
  exploded: boolean
  placing: DeviceKind | null
  energy: ReturnType<typeof energyNodes>
  roofList: Roof[]
  caught: HouseSceneProps['caught']
  onCaught: HouseSceneProps['onCaught']
  rt: Runtime
}

export function Overlay({ home, devices, mode, selected, levelId, near, only, exploded, placing, energy, roofList, caught, onCaught, rt }: Props) {
  const { points, nodes } = useMemo(() => {
    const ranked: [rank: number, key: string, spot: Spot][] = []
    const nodes: ReactNode[] = []
    /** `rank` decides who keeps its place where things meet on the screen: lower wins. */
    const put = (key: string, spot: Spot, className: string, children: ReactNode, width: number, rank: number) => {
      ranked.push([rank, key, spot])
      nodes.push(
        <div
          key={key} className="mh-anchor" data-key={key} data-w={width}
          ref={(el) => {
            if (!el) return
            rt.els.set(key, el)
            return () => void rt.els.delete(key)
          }}
        >
          <div className={className}>{children}</div>
        </div>,
      )
    }
    const open = home.levels.findIndex((l) => l.id === levelId)
    home.levels.forEach((level, index) => {
      // With a level opened, what lies under its floor is out of sight; what stands beside the house is not.
      const covers = home.levels.slice(index + 1, open + 1).flatMap((l) => footprints(l))
      for (const p of level.placements) {
        if ((p.id === near && !caught?.[p.deviceId ?? '']) || (only && roomOf(level, contoursOf(level), p) !== only)) continue
        const spot = spotOf(level, index, p, roofList, home.northDeg)
        if (!spot || covers.some((f) => pointInPolygon({ x: spot.x, y: spot.z }, f))) continue
        const d = p.deviceId ? devices[p.deviceId] : undefined
        const offline = !!d && !d.online
        const alert = alerts(p.kind, d), danger = dangerOf(d)
        const value = offline ? null : markerValue(p.kind, d)
        const powered = !!d && Math.abs(powerOf(d) ?? 0) >= 1 && p.kind !== 'meter'
        const cls = [
          'mh-marker',
          !d && 'is-unbound',
          offline && 'is-offline',
          !offline && (p.kind === 'light' ? lampState(d).level > 0 : powered) && 'is-on',
          alert && 'is-alert',
          (danger || (alert && (p.kind === 'motion' || p.kind === 'camera' || (p.kind === 'gate' && doing(d!) === 'work')))) && 'is-pulse',
          danger && `is-danger is-${danger}`,
          selected?.type === 'placement' && selected.id === p.id && 'is-selected',
          mode !== 'normal' && !danger && !MODE_KINDS[mode].includes(p.kind) && 'is-quiet',
        ].filter(Boolean).join(' ')
        const photo = !offline && !placing && caught?.[d?.id ?? '']
        const rank = photo || danger || cls.includes('is-selected') ? 0 : alert ? 1 : cls.includes('is-quiet') ? 6 : value ? 4 : 5
        put('p:' + p.id, spot, cls, <><Icon kind={p.kind} />{value && <span>{value}</span>}{photo && <img className="mh-caught" src={photo} alt="" onClick={() => onCaught?.(d!.id)} />}</>, chipWidth(value), rank)
      }
      const values = mode === 'climate' || mode === 'energy'
      if (only || (level.id !== levelId && !(exploded && values))) return
      const list = contoursOf(level)
      const temps = mode === 'climate' ? roomTemps(level, list, devices) : null
      const power = mode === 'energy' ? roomPower(level, list, devices) : null
      for (const c of list) {
        const value = temps?.has(c.id) ? formatTemp(temps.get(c.id)!) + 'C' : power?.get(c.id) ? formatPower(power.get(c.id)!) : null
        const name = level.id === levelId ? c.label?.name : null
        if (!name && !value) continue
        const at = spotIn(c)
        put('r:' + c.id, { levelId: level.id, x: at.x, h: 0.05, z: at.y }, 'mh-label' + (selected?.type === 'room' && selected.id === c.id ? ' is-selected' : ''), <>{name && <span>{name}</span>}{value && <b>{value}</b>}</>, Math.max((name?.length ?? 0) * 8, (value?.length ?? 0) * 9), 3)
      }
    })
    if (mode === 'energy' && energy.hub) {
      put('hub', energy.hub, 'mh-marker is-hub', <><Icon kind="home" />{energy.load !== null && <span>{formatPower(energy.load)}</span>}</>, 84, 2)
    }
    if (placing) put('ghost', { levelId: '', x: 0, h: 0, z: 0 }, 'mh-marker is-ghost', <><Icon kind={placing} /><span /></>, 28, 0)
    const points = new Map(ranked.sort((a, b) => a[0] - b[0]).map(([, key, spot]) => [key, spot]))
    return { points, nodes }
  }, [home, devices, mode, selected, levelId, near, only, exploded, placing, energy, roofList, caught, onCaught, rt])
  rt.points = points
  return <div className="mh-overlay" aria-hidden>{nodes}</div>
}

const v = new THREE.Vector3(), eye = new THREE.Raycaster()
/** Markers with a wall or a roof of the closed house in front of them, looking from the camera. */
function behindTheHouse(rt: Runtime, camera: THREE.Camera, levels: Level[]): Set<string> {
  const solid = [...rt.pickables].filter((o) => (o.userData.cut && !o.userData.opening) || o.userData.roof !== undefined)
  // The roof may have come down in this very frame.
  for (const o of solid) o.updateWorldMatrix(true, false)
  const out = new Set<string>()
  for (const [key, s] of rt.points) {
    const level = key.startsWith('p:') && rt.levels.get(s.levelId)
    if (!level) continue
    v.set(s.x, level.y + s.h, s.z).sub(camera.position)
    // Stops short of the device, or the wall it hangs on would hide it.
    eye.far = v.length() - 0.15
    eye.set(camera.position, v.normalize())
    // A floor hides what is below it, except where it is open over stairs.
    const under = levels.some((l, i) => {
      const y = rt.levels.get(l.id)?.y ?? 0, k = (y - camera.position.y) / eye.ray.direction.y
      if (l.id === s.levelId || y <= level.y || !(k > 0 && k < eye.far)) return false
      const p = { x: camera.position.x + eye.ray.direction.x * k, y: camera.position.z + eye.ray.direction.z * k }, floor = contourAt(contoursOf(l), p)
      return !!floor && !wells(levels[i - 1], floor).some((well) => pointInPolygon(p, well))
    })
    // Its own panels do not hide it.
    if (under || eye.intersectObjects(solid, false).some((h) => 'p:' + h.object.userData.pick?.id !== key)) out.add(key)
  }
  return out
}

/** Runs inside the canvas after everything has moved: puts each element over its anchor and remembers where, for taps. */
export function Projector({ rt, levels, closed, placing, calm }: { rt: Runtime; levels: Level[]; /** Nothing is cut open or lifted off. */ closed: boolean; placing: boolean; /** Show only what is in sight, and what raises an alarm. */ calm: boolean }) {
  const { camera, size, invalidate } = useThree()
  const check = useRef({ from: '', points: rt.points, at: 0, timer: 0, hidden: new Set<string>() })
  useEffect(() => () => clearTimeout(check.current.timer), [])
  useFrame(() => {
    // It has been moved in this very frame, and its matrix is still that of the last picture.
    camera.updateMatrixWorld()
    const c = check.current, from = closed && rt.intro >= 0.8 ? camera.position.toArray().map((n) => n.toFixed(2)).join() : ''
    if (from !== c.from || (from && c.points !== rt.points)) {
      // Looking for what is hidden costs more than drawing a frame, so on the move it happens a few times a second.
      if (performance.now() - c.at > 150)
        Object.assign(c, { from, points: rt.points, at: performance.now(), hidden: from ? behindTheHouse(rt, camera, levels) : new Set() })
      else {
        clearTimeout(c.timer)
        c.timer = window.setTimeout(invalidate, 160)
      }
    }
    const appear = phase(rt.intro, 0.8, 1)
    const taken: [x: number, y: number, halfW: number, halfH: number][] = []
    const free = (x: number, y: number, w: number, h: number) => taken.every(([px, py, pw, ph]) => Math.abs(px - x) >= pw + w + 2 || Math.abs(py - y) >= ph + h)
    // What is in plain sight takes its place first, and so does a danger wherever it is.
    const later = (key: string) => Number(c.hidden.has(key) && !rt.els.get(key)?.firstElementChild!.classList.contains('is-danger'))
    const order = c.hidden.size ? [...rt.points].sort(([a], [b]) => later(a) - later(b)) : rt.points
    for (const [key, spot] of order) {
      const el = rt.els.get(key)
      if (!el) continue
      const hidden = c.hidden.has(key) && rt.drag?.key !== key
      const level = rt.levels.get(spot.levelId)
      const fade = key === 'ghost' ? (rt.ghost ? 1 : 0) : (level?.fade ?? 0) * appear
      if (key === 'ghost' && rt.ghost) (v.copy(rt.ghost.pos), (el.querySelector('span')!.textContent = rt.ghost.text))
      else if (rt.drag?.key === key) v.copy(rt.drag.pos)
      else v.set(spot.x, (level?.y ?? 0) + hung(spot.h, spot.wall, level), spot.z)
      v.project(camera)
      const gone = rt.drag?.key !== key && !el.firstElementChild!.classList.contains('is-selected') && unhung(rt, spot)
      if (gone || fade < 0.02 || v.z > 1 || v.z < -1 || (hidden && (placing || (calm && !/is-(alert|selected)/.test(el.firstElementChild!.className) && !el.querySelector('.mh-caught'))))) {
        el.style.display = 'none'
        rt.screen.delete(key)
        continue
      }
      const x = ((v.x + 1) / 2) * size.width, y = ((1 - v.y) / 2) * size.height
      el.style.display = ''
      el.style.opacity = fade.toFixed(2)
      el.style.zIndex = String(Math.round((1 - v.z) * 1e5))
      el.style.transform = `translate3d(${x.toFixed(1)}px,${y.toFixed(1)}px,0)`
      const half = Number(el.dataset.w) / 2
      if (key.startsWith('r:')) {
        const tall = el.firstElementChild!.childElementCount > 1 ? 17 : 9
        // Names one over the other cannot be read: the next one comes when there is room for it.
        if (!free(x, y, half, tall)) {
          el.style.display = 'none'
          rt.screen.delete(key)
          continue
        }
        taken.push([x, y, half, tall])
        rt.screen.set(key, { x, y })
        continue
      }
      // The chip floats above its anchor on a short stem; taps aim at the chip. Where it has no room it drops its reading, then shrinks to a dot.
      const cy = y - FLOATS
      const chip = el.firstElementChild!
      chip.classList.toggle('is-hidden', hidden && !chip.classList.contains('is-selected'))
      const quiet = chip.classList.contains('is-quiet'), danger = chip.classList.contains('is-danger')
      const w = !quiet && free(x, cy, half, 14) ? half : !quiet && (danger || free(x, cy, 14, 14)) ? 14 : 5
      chip.classList.toggle('is-compact', w === 14 && half > 14)
      chip.classList.toggle('is-dot', w === 5)
      if (w > 5) taken.push([x, cy, w, 14])
      else el.style.zIndex = '0'
      rt.screen.set(key, { x, y: cy, half: w })
    }
    for (const key of rt.screen.keys()) if (!rt.points.has(key)) rt.screen.delete(key)
  })
  return null
}
