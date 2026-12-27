// Taps and drags on the canvas: selecting, placing a new device, moving furniture and devices while editing.
import { useThree } from '@react-three/fiber'
import { useEffect, useRef, useState } from 'react'
import * as THREE from 'three'
import { contourAt, distToSegment, heading, houseWalls, placementPose, pointInPolygon, projectOnWall, rad } from '../lib/geometry'
import type { DeviceKind, Item, Level, Placement, Pt } from '../lib/types'
import { adaptAnchor, deviceAnchor, faceAnchor, placeName, snap, snapItem, wallAnchor } from './anchor'
import type { HouseSceneProps } from './api'
import { deviceModel } from './devices'
import { ACCENT } from './LevelView'
import { itemPose, wells } from './pose'
import { itemModel } from './furniture'
import { arrayOf, roofOf, roofSurface, type Roof } from './roof'
import { FLOATS, hung, useRedraw, wallTop, type Runtime } from './runtime'
import { bears, isShelter } from './shelter'
import { kindOf } from '../lib/catalog'
import { footOf, LAUNDRY, looksTo, TWIN } from './things'
import { contoursOf } from './scales'
import type { Leaf } from './walls'
import { inward, nearHome, onFence } from './yard'

/** Finger travel that still counts as a tap, CSS px; the marker's tap target is 44 px across. */
const SLOP = 8, MARKER_REACH = 22
/** Pixels round a tap, nearest first. */
const BESIDE = [[-7, 0], [7, 0], [0, -7], [0, 7], [-10, -10], [10, -10], [-10, 10], [10, 10]] as const

type Drag =
  | { type: 'item'; level: Level; item: Item; object: THREE.Object3D; planeY: number; grab: Pt; riders: { object: THREE.Object3D; from: THREE.Vector3 }[]; to?: { x: number; y: number; rot: number } }
  | { type: 'placement'; level: Level; placement: Placement; object: THREE.Object3D | undefined; grab: Pt; /** How high it was taken hold of; not told by its marker. */ planeY?: number; to?: { levelId: string; anchor: Placement['anchor'] } }
/** A place under the pointer: `at` is exactly the surface that was hit, `normal` where it looks. */
type Surface = { level: Level; at: Placement['anchor']; normal: THREE.Vector3; stacked?: boolean }
const UP = new THREE.Vector3(0, 1, 0), FORWARD = new THREE.Vector3(0, 0, 1), RING = new THREE.RingGeometry(0.16, 0.23, 40)

type Props = Pick<HouseSceneProps, 'home' | 'levelId' | 'editing' | 'placing' | 'onSelect' | 'onPlace' | 'onMoveItem' | 'onMovePlacement'> & {
  roofList: Roof[]
  /** The roof is on, so there are no rooms to tap. */
  closed: boolean
  /** The walls of the opened level stand whole, so the height of a tap on them counts. */
  whole: boolean
  onDark: boolean
  rt: Runtime
}

export function Pointer(props: Props) {
  const { gl, camera } = useThree()
  const invalidate = useRedraw()
  const controls = useThree((s) => s.controls) as { enabled: boolean } | null
  const latest = useRef(props)
  latest.current = props
  const [ghost, setGhost] = useState<Surface | null>(null)
  const { rt, home, placing } = props
  useEffect(() => {
    rt.drag = null
  }, [rt, home])
  useEffect(() => {
    if (!placing) setGhost(null)
  }, [placing])

  useEffect(() => {
    const el = gl.domElement.parentElement!
    const raycaster = new THREE.Raycaster()
    const ray = (e: { clientX: number; clientY: number }) => {
      const r = el.getBoundingClientRect()
      raycaster.setFromCamera(new THREE.Vector2(((e.clientX - r.left) / r.width) * 2 - 1, 1 - ((e.clientY - r.top) / r.height) * 2), camera)
      return raycaster.ray
    }
    const onPlane = (y: number): Pt | null => {
      const p = raycaster.ray.intersectPlane(new THREE.Plane(new THREE.Vector3(0, 1, 0), -y), new THREE.Vector3())
      return p && nearHome(latest.current.home, { x: p.x, y: p.z })
    }
    const shown = (o: THREE.Object3D | null): boolean => !o || (o.visible && shown(o.parent))
    /** The room whose floor is there. A stairwell has none. */
    const floorAt = (level: Level, p: Pt) => {
      const { levels } = latest.current.home, floor = contourAt(contoursOf(level), p)
      return floor && !wells(levels[levels.indexOf(level) - 1], floor).some((well) => pointInPolygon(p, well)) ? floor : undefined
    }
    /** How far the ray gets before a floor in sight stops it. */
    const toFloor = () => Math.min(...latest.current.home.levels.map((level) => {
      const at = rt.levels.get(level.id), p = at && at.fade > 0.5 ? onPlane(at.y) : null
      return p && floorAt(level, p) ? raycaster.ray.origin.distanceTo(new THREE.Vector3(p.x, at!.y, p.y)) : Infinity
    }))
    /** Nearest visible thing under the ray; walls only count up to where they are cut. Taps look through doors and windows, `solid` stops at them. */
    const hits = (solid = false, floor = toFloor()) => raycaster.intersectObjects([...rt.pickables], false).filter((h) => {
      if (h.distance > floor + 0.01 || !shown(h.object) || (h.object.userData.opening && !solid)) return false
      const { cut, levelId } = h.object.userData, level = cut ? rt.levels.get(levelId) : undefined
      return !level || h.point.y - level.y <= wallTop(rt, levelId, { x: h.point.x, y: h.point.z }) + 0.01
    })
    const markerAt = (e: PointerEvent, reach = MARKER_REACH) => {
      const r = el.getBoundingClientRect()
      const all = [...rt.screen].filter(([key]) => key.startsWith('p:')).map(([key, at]) => {
        const half = at.half ?? 14, x = Math.abs(at.x - (e.clientX - r.left)), y = Math.abs(at.y - (e.clientY - r.top))
        // A chip with a reading is wider than the round one, and all of it can be tapped.
        return { id: key.slice(2), on: half >= 14 && x <= half && y <= 14, far: Math.hypot(Math.max(0, x - Math.max(0, half - 14)), y) }
      }).filter((m) => m.far < reach)
      // What is under the finger comes before a dot that looks out beneath it.
      return all.sort((a, b) => +b.on - +a.on || a.far - b.far)[0]?.id ?? null
    }
    /** The room whose name is under the finger, whatever stands there. */
    const nameAt = (e: PointerEvent) => {
      const r = el.getBoundingClientRect()
      for (const [key, at] of rt.screen)
        if (key.startsWith('r:') && Math.abs(at.y - (e.clientY - r.top)) < 14 && Math.abs(at.x - (e.clientX - r.left)) < Number(rt.els.get(key)?.dataset.w) / 2 + 4) return key.slice(2)
    }
    const find = (placementId: string) => {
      for (const level of latest.current.home.levels) {
        const placement = level.placements.find((p) => p.id === placementId)
        if (placement) return { level, placement }
      }
    }
    /** Where a dragged device goes inside an opened level: along the walls or over the floor, at the height it has. */
    const anchorAt = (level: Level, floor: string, kind: DeviceKind, before: Placement['anchor'], held?: number): Placement['anchor'] | null => {
      const { height } = before
      const at = rt.levels.get(floor)
      // Aim at the wall where it is drawn: a cut wall ends below a camera's mounting height.
      const p = at && onPlane(before.type === 'point' && held !== undefined ? held : at.y + (before.type === 'wall' ? hung(height, !onFence(level, { anchor: before }), at) : (placementPose(level, { id: '', deviceId: null, kind, rot: 0, anchor: before })?.height ?? height)))
      return p ? deviceAnchor(level, kind, p, height, before) : null
    }
    const point = (p: Pt, height: number): Placement['anchor'] => ({ type: 'point', x: snap(p.x), y: snap(p.y), height: Math.round(height * 100) / 100 })
    /** What the pointer touches (call `ray` first): a wall face, the roof, the top of something, a floor or the ground. `skip` is what is being dragged, `kind` what is being placed. */
    const surfaceAt = (skip?: THREE.Object3D, kind?: DeviceKind): Surface | null => {
      const { home, roofList, levelId } = latest.current
      // A dryer goes on top of a washing machine, or the other way round. Nothing else stands on a device.
      const bears = (h: THREE.Intersection) => {
        const below = LAUNDRY.includes(kind!) && find(h.object.userData.pick.id)?.placement.kind
        return !!below && below !== kind && LAUNDRY.includes(below) && h.face!.normal.clone().transformDirection(h.object.matrixWorld).y > 0.9
      }
      const hit = hits(true).find((h) => h.object !== skip && (h.object.userData.pick?.type !== 'placement' || bears(h)))
      const opened = home.levels.find((l) => l.id === levelId), cut = opened && rt.levels.get(opened.id)
      // The section of a wall cut open is drawn by the shader; without a face to hit, the ray would fall through it to the floor.
      const top = cut && !latest.current.whole && onPlane(cut.y + cut.top)
      if (opened && top && (!hit || raycaster.ray.origin.distanceTo(new THREE.Vector3(top.x, cut.y + cut.top, top.y)) < hit.distance)) {
        const wall = houseWalls(opened.walls).find((w) => distToSegment(top, w.a, w.b) <= w.thickness / 2), along = wall && projectOnWall(wall, top).offset
        const gap = opened.openings.some((o) => o.wallId === wall?.id && Math.abs(o.offset - along!) < o.width / 2)
        // Nothing hangs on a stump of a few centimetres.
        const at = wall && !gap && wallAnchor({ walls: [wall] }, top, snap(cut.top))
        if (at) return { level: opened, at: inward(opened, at), normal: UP }
      }
      if (hit) {
        const u = hit.object.userData, leaf = u.leaf as Leaf | undefined, on = hit.point.clone(), normal = hit.face!.normal.clone()
        // A door that stands open is touched where it is, and means the place it has in its wall.
        if (leaf) hit.object.worldToLocal(on).applyAxisAngle(UP, leaf.ry).add({ x: leaf.x, y: 0, z: leaf.z }), normal.applyAxisAngle(UP, leaf.ry)
        else normal.transformDirection(hit.object.matrixWorld)
        const p = { x: on.x, y: on.z }
        const roof = u.roof === undefined ? undefined : roofList[u.roof]
        const level = roof ? home.levels[roof.level] : home.levels.find((l) => l.id === u.levelId)
        // Right above the machine that it stands on, and as high as both.
        const below = u.pick?.type === 'placement' ? find(u.pick.id) : undefined, pose = below && placementPose(below.level, below.placement)
        if (pose) return { level: below.level, at: point(pose, hit.point.y - (rt.levels.get(below.level.id)?.y ?? 0) + kindOf(kind!).height), normal, stacked: true }
        if (level) {
          const height = hit.point.y - (roof ? level.elevation : (rt.levels.get(level.id)?.y ?? 0))
          // The same for one that is drawn as furniture.
          const machine = u.pick?.type === 'item' && LAUNDRY.includes(kind!) && normal.y > 0.9 ? level.items.find((i) => i.id === u.pick.id && LAUNDRY.some((k) => k !== kind && TWIN[k] === i.kind)) : undefined
          if (machine) return { level, at: point(machine, machine.h + kindOf(kind!).height), normal, stacked: true }
          // Gable ends and parapets belong to the roof's mesh, but from outside they are walls. A chimney is not, nor is a parapet's inner side.
          const outside = roof && !roof.item && !contourAt(contoursOf(level), { x: p.x + normal.x * 0.4, y: p.y + normal.z * 0.4 })
          if (u.fence) { const at = faceAnchor(level, p, height, { x: normal.x, y: normal.z }); if (at) return { level, at, normal } }
          const face = (u.cut || outside) && Math.abs(normal.y) < 0.3 ? faceAnchor(level, p, height, { x: normal.x, y: normal.z }) : null
          if (face) return { level, at: inward(level, face), normal }
          if (roof) return { level, at: { ...point(p, (roofSurface(roof, p)?.y ?? hit.point.y) - level.elevation), on: 'roof' } as Placement['anchor'], normal }
          if (!u.cut) return { level, at: point(p, height), normal }
        }
      }
      for (const level of [...home.levels].reverse()) {
        const at = rt.levels.get(level.id), p = at && at.fade > 0.5 ? onPlane(at.y) : null
        if (p && (floorAt(level, p) || (level === opened && !contoursOf(level).length))) return { level, at: point(p, 0), normal: UP }
      }
      return opened && inEarth(opened) ? null : grounds()
    }
    /** Beside the rooms of a cellar there is only earth. */
    const inEarth = (level: Level, p?: Pt) => level.elevation < 0 && contoursOf(level).length > 0 && !(p && contourAt(contoursOf(level), p))
    const grounds = (): Surface | null => {
      const { home } = latest.current, ground = home.levels.find((l) => l.elevation >= 0) ?? home.levels[0], p = onPlane(0)
      return ground && p ? { level: ground, at: point(p, -ground.elevation), normal: UP } : null
    }

    let start: { x: number; y: number; id: number } | null = null
    let moved = false
    let drag: Drag | null = null, putBack = () => {}
    const fingers = new Set<number>()

    const tap = (e: PointerEvent) => {
      const { placing, onPlace, onSelect, home, closed } = latest.current
      ray(e)
      if (placing) {
        const s = surfaceAt(undefined, placing)
        const found = s && adaptAnchor(s.level, s.at, placing, s.level.id === latest.current.levelId && !latest.current.whole)
        // The end of a table may stand in the wall of a basement, and a wall may go on into the earth.
        const at = found && inward(s.level, found)
        const pose = s && at && placementPose(s.level, { id: '', deviceId: null, kind: placing, rot: 0, anchor: at })
        // What is not known yet may be the dryer for the washing machine that was tapped.
        const twin = placing === 'other' ? LAUNDRY.flatMap((kind) => { const x = surfaceAt(undefined, kind); return x?.stacked && x.level === s?.level ? [{ kind, at: x.at }] : [] })[0] : undefined
        if (pose && !inEarth(s.level, pose)) onPlace(s.level.id, at, s.at, twin)
        return
      }
      // Next to a name only the marker itself counts, not the space round it.
      const name = latest.current.editing ? undefined : nameAt(e), marker = markerAt(e, name ? 14 : undefined)
      if (marker) return onSelect({ type: 'placement', id: marker })
      if (name) return onSelect({ type: 'room', id: name })
      let hit = hits()[0]
      // From far away a pond is as small as a fingertip: what stands outside just beside the tap was meant.
      if (closed && !hit?.object.userData.pick) {
        for (const [x, y] of BESIDE) {
          ray({ clientX: e.clientX + x, clientY: e.clientY + y })
          const other = hits()[0]
          if (other?.object.userData.pick && (other.object.userData.out || other.object.userData.roof !== undefined)) {
            hit = other
            break
          }
        }
        ray(e)
      }
      const pick = hit?.object.userData.pick as HouseSceneProps['selected'] | undefined
      const device = pick?.type === 'item' && !latest.current.editing ? rt.hosts.get(pick.id) : undefined
      if (device) return onSelect({ type: 'placement', id: device })
      if (pick) return onSelect(pick)
      // A wall belongs to the room it looks into, not to the one behind it.
      const face = hit?.object.userData.cut ? hit.face!.normal.clone().transformDirection(hit.object.matrixWorld).multiplyScalar(0.1).add(hit.point) : null
      // Without a roof the closed house is looked into from above.
      if (!closed || home.roof === 'none')
        for (const level of [...home.levels].reverse()) {
          if (closed && level.elevation < 0) continue
          const at = rt.levels.get(level.id), p = !at || at.fade <= 0.5 ? null : face ? (hit!.object.userData.levelId === level.id ? { x: face.x, y: face.z } : null) : onPlane(at.y)
          const room = p && (face ? contourAt(contoursOf(level), p) : floorAt(level, p))
          if (room) return onSelect({ type: 'room', id: room.id })
        }
      onSelect(null)
    }

    const beginDrag = (e: PointerEvent): Drag | null => {
      ray(e)
      const marker = markerAt(e), hit = marker ? undefined : hits()[0]
      const pick = marker ? { type: 'placement', id: marker } : (hit?.object.userData.pick as NonNullable<HouseSceneProps['selected']> | undefined)
      if (pick?.type === 'placement') {
        const found = find(pick.id)
        const at = rt.screen.get('p:' + pick.id), r = el.getBoundingClientRect()
        // Its marker floats above the point where it stands, and that point is what moves, wherever it is held.
        const grab = at ? { x: r.left + at.x - e.clientX, y: r.top + at.y + FLOATS - e.clientY } : { x: 0, y: 0 }
        return found ? { type: 'placement', ...found, object: rt.objects.get('p:' + pick.id), grab, planeY: at ? undefined : hit?.point.y } : null
      }
      const level = pick?.type === 'item' ? latest.current.home.levels.find((l) => l.id === hit!.object.userData.levelId) : undefined
      const item = level?.items.find((i) => i.id === pick!.id), object = item && rt.objects.get('i:' + item.id)
      if (!level || !item || !object) return null
      // What lies on the roof of a gazebo goes with it.
      const on = isShelter(item.kind) ? [...level.items.filter((i) => i.mount === 'roof' && bears(level, item, i)).map((i) => 'i:' + i.id), ...level.placements.filter((p) => p.anchor.type === 'point' && p.anchor.on && bears(level, item, p.anchor)).map((p) => 'p:' + p.id)] : []
      const riders = on.flatMap((key) => { const o = rt.objects.get(key); return o ? [{ object: o, from: o.position.clone() }] : [] })
      // Far from the house it stays where it is until it is pulled closer.
      const held = nearHome(latest.current.home, { x: hit!.point.x, y: hit!.point.z })
      return { type: 'item', level, item, object, riders, planeY: hit!.point.y, grab: { x: item.x - held.x, y: item.y - held.y } }
    }

    const dragTo = (d: Drag, e: PointerEvent) => {
      // Somebody else has just taken it off the plan.
      if (d.object && !d.object.parent) return abort()
      ray(d.type === 'item' ? e : { clientX: e.clientX + d.grab.x, clientY: e.clientY + d.grab.y })
      if (d.type === 'item') {
        const p = onPlane(d.planeY)
        if (!p) return
        const to = snapItem(d.level, d.item, { x: p.x + d.grab.x, y: p.y + d.grab.y })
        if (inEarth(d.level, { ...d.item, ...to })) return
        d.to = to
        const pose = itemPose({ ...d.item, ...d.to }, latest.current.roofList)
        d.object.position.copy(pose.position)
        d.object.quaternion.copy(pose.quaternion)
        const by = new THREE.Vector3(d.to.x - d.item.x, 0, d.to.y - d.item.y)
        rt.objects.get('r:' + d.item.id)?.position.copy(by)
        for (const r of d.riders) r.object.position.copy(r.from).add(by)
      } else {
        const { closed, home, roofList } = latest.current, before = d.placement.anchor, up = before.type === 'point' && before.on
        // On a closed house it follows the surface: up the wall, round the corner, onto the roof, down to the ground.
        // Inside it is moved over the floor, and a dryer onto the washing machine.
        const onto = !closed && !up && LAUNDRY.includes(d.placement.kind) ? surfaceAt(d.object, d.placement.kind) : null
        const hit = closed || up ? surfaceAt(d.object) : onto?.stacked ? onto : null
        // With the floors apart, what is on the roof stays on it: below there are rooms, and no outside to go down to.
        if (!closed && up && !(hit?.at.type === 'point' && hit.at.on)) return
        // Panels pulled across a wall or a fence stay panels: they go to the ground behind the pointer.
        const out = hit?.at.type === 'wall' && d.placement.kind === 'solar' && d.placement.anchor.type === 'point' ? grounds() : hit
        // What stands in the yard is dragged over the ground, not over a floor lifted above it.
        const spot = rt.points.get('p:' + d.placement.id)?.levelId
        // A lamp that stands on something is not left in the air beside it: it goes onto the floor or the next table.
        const light = !out && !spot?.startsWith('yard:') && d.placement.kind === 'light' && before.type === 'point' && before.height <= kindOf('light').height
        // Seen from above, the ray through its marker meets the floor behind the table over which it still is.
        const over = light && onPlane(d.planeY ?? (rt.levels.get(d.level.id)?.y ?? 0) + before.height), foot = (p: Pt) => footOf(d.level, 'light', { x: p.x, y: p.y, height: before.height })
        const rests = light && over && foot(before) < before.height && foot(over) === foot(before) ? { ...before, x: snap(over.x), y: snap(over.y) } : null
        const small = light && !rests ? surfaceAt(d.object) : null
        // From the bare floor or ground to the bare floor or ground it keeps its height.
        const free = (at?: Placement['anchor']) => at?.type === 'point' && !at.on && at.height <= 0.2 && before.type === 'point' && !before.on && footOf(d.level, d.placement.kind, before) === before.height
        const bare = free(small?.at)
        const s = small?.at.type === 'point' && !small.at.on && small.level === d.level && !bare ? small : out, level = s?.level ?? d.level, floor = !s && spot?.startsWith('yard:') ? spot : level.id
        const put = s && adaptAnchor(level, s.at, d.placement.kind, false)
        const kept = put?.type === 'point' && !put.on && free(s!.at)
        // It moves at the height at which it is held: the ground behind it is farther away.
        const beside = kept ? onPlane(d.planeY ?? (rt.levels.get(floor)?.y ?? 0) + before.height) ?? put : null
        const to = kept ? { ...put, x: snap(beside!.x), y: snap(beside!.y), height: before.height } : rests ?? put ?? anchorAt(level, floor, d.placement.kind, d.placement.anchor, d.planeY), anchor = to && inward(level, to)
        const pose = anchor && placementPose(level, { ...d.placement, anchor })
        if (!anchor || !pose || inEarth(level, pose)) return
        d.to = { levelId: level.id, anchor }
        const index = home.levels.indexOf(level), panels = arrayOf(level, index, { ...d.placement, anchor }, roofList, home.northDeg)
        // The roof may hang above its walls.
        const roof = roofOf({ ...d.placement, anchor }, index, roofList), base = roof < 0 ? floor : 'roof:' + roof
        if (panels && d.object) {
          const lies = itemPose(panels, roofList), ground = rt.levels.get(lies.roof ? base : 'yard:' + level.id)?.y ?? 0
          d.object.position.copy(d.object.parent!.worldToLocal(lies.position.clone().setY(lies.position.y + ground)))
          d.object.quaternion.copy(lies.quaternion)
          rt.drag = { key: 'p:' + d.placement.id, pos: lies.position.clone().setY(lies.position.y + ground + 0.2) }
          return invalidate()
        }
        const pos = new THREE.Vector3(pose.x, (rt.levels.get(base)?.y ?? 0) + (roof < 0 ? 0 : level.elevation) + hung(pose.height, anchor.type === 'wall' && !onFence(level, { anchor }), rt.levels.get(base)), pose.y)
        if (d.object) {
          d.object.position.copy(d.object.parent!.worldToLocal(pos.clone()))
          d.object.rotation.y = -rad(looksTo(level, { ...d.placement, anchor }, pose))
        }
        rt.drag = { key: 'p:' + d.placement.id, pos }
      }
      invalidate()
    }

    /** What was being dragged goes back to where the plan has it. */
    const abort = () => {
      if (drag) {
        if (controls) controls.enabled = true
        rt.drag = null
        putBack()
        invalidate()
      }
      start = drag = null
    }
    const down = (e: PointerEvent) => {
      fingers.add(e.pointerId)
      // A second finger means pinch or pan: whatever the first one started is not a tap or a drag any more.
      if (fingers.size > 1 || e.button !== 0) return abort()
      start = { x: e.clientX, y: e.clientY, id: e.pointerId }
      moved = false
      drag = latest.current.editing && !latest.current.placing ? beginDrag(e) : null
      if (!drag) return
      if (controls) controls.enabled = false
      const moving = [drag.object, ...(drag.type === 'item' ? [rt.objects.get('r:' + drag.item.id), ...drag.riders.map((r) => r.object)] : [])].flatMap((o) => (o ? [{ o, at: o.position.clone(), turned: o.quaternion.clone() }] : []))
      putBack = () => moving.forEach(({ o, at, turned }) => (o.position.copy(at), o.quaternion.copy(turned)))
    }
    const move = (e: PointerEvent) => {
      const { placing } = latest.current
      if (start && e.pointerId === start.id) {
        if (Math.hypot(e.clientX - start.x, e.clientY - start.y) > SLOP) moved = true
        if (drag && moved) dragTo(drag, e)
      } else if (placing && e.pointerType === 'mouse' && fingers.size === 0) {
        ray(e)
        setGhost(e.target === gl.domElement ? surfaceAt(undefined, placing) : null)
      }
    }
    const up = (e: PointerEvent) => {
      fingers.delete(e.pointerId)
      if (!start || e.pointerId !== start.id) return
      if (e.type === 'pointercancel') return abort()
      const d = drag
      // Somebody else may have taken away the floor or the wall that it comes from or goes to.
      const floor = (id: string) => latest.current.home.levels.find((l) => l.id === id), goal = d?.type === 'placement' ? d.to : undefined, a = goal?.anchor
      if (d?.to && (!floor(d.level.id) || (goal && !floor(goal.levelId)) || (a?.type === 'wall' && !floor(goal!.levelId)!.walls.some((w) => w.id === a.wallId)))) return abort()
      start = drag = null
      if (d && controls) controls.enabled = true
      if (d?.to && d.type === 'item') latest.current.onMoveItem(d.level.id, d.item.id, d.to)
      else if (d?.to && d.type === 'placement') {
        // React moves only what has another place than before, and a washing machine may end at the same wall.
        putBack()
        latest.current.onMovePlacement(d.to.levelId, d.placement.id, d.to.anchor)
      }
      else if (!moved) tap(e)
    }
    // Capture phase on the canvas's wrapper: a drag must switch the orbit controls off before they see the same event.
    el.addEventListener('pointerdown', down, true)
    window.addEventListener('pointermove', move)
    window.addEventListener('pointerup', up)
    window.addEventListener('pointercancel', up)
    return () => {
      el.removeEventListener('pointerdown', down, true)
      window.removeEventListener('pointermove', move)
      window.removeEventListener('pointerup', up)
      window.removeEventListener('pointercancel', up)
    }
  }, [gl, camera, controls, rt, invalidate])

  const anchor = ghost && placing ? adaptAnchor(ghost.level, ghost.at, placing, ghost.level.id === props.levelId && !props.whole) : null
  const pose = ghost && placing && anchor ? placementPose(ghost.level, { id: 'ghost', deviceId: null, kind: placing, rot: 0, anchor }) : null
  const under = ghost ? rt.levels.get(ghost.level.id) : undefined, floor = under?.y ?? 0
  if (pose) pose.rot = looksTo(ghost!.level, { id: 'ghost', deviceId: null, kind: placing!, rot: 0, anchor: anchor! }, pose)
  if (pose) pose.height = hung(pose.height, anchor!.type === 'wall', under)
  rt.ghost = pose ? { pos: new THREE.Vector3(pose.x, floor + pose.height, pose.y), text: placeName(ghost!.level, anchor!) } : null
  useEffect(() => invalidate())
  if (!pose || !placing) return null
  const panels = arrayOf(ghost!.level, home.levels.indexOf(ghost!.level), { id: 'ghost', deviceId: null, kind: placing, rot: 0, anchor: anchor! }, props.roofList, home.northDeg)
  if (panels) {
    const lies = itemPose(panels, props.roofList)
    return (
      <mesh geometry={itemModel('solar', panels.w, panels.d, panels.h).solid} position={lies.position.clone().setY(lies.position.y + (lies.roof ? 0 : (rt.levels.get('yard:' + ghost!.level.id)?.y ?? 0)))} quaternion={lies.quaternion} dispose={null}>
        <meshBasicMaterial color={props.onDark ? ACCENT.dark : ACCENT.light} transparent opacity={0.85} />
      </mesh>
    )
  }
  const color = props.onDark ? ACCENT.dark : ACCENT.light
  // The ring lies on the surface itself, so it is plain whether the dot is on the wall, on the slope or on the grass.
  const onWall = anchor!.type === 'wall', look = heading(pose.rot)
  const normal = onWall && ghost!.normal !== UP ? new THREE.Vector3(look.x, 0, look.y) : ghost!.normal
  return (
    <group position={[pose.x, floor, pose.y]} dispose={null}>
      <mesh geometry={deviceModel(placing, anchor!.type === 'point' && anchor!.on ? 0 : anchor!.type === 'point' ? (LAUNDRY.includes(placing) ? Math.min(pose.height, kindOf(placing).height) : footOf(ghost!.level, placing, pose)) : pose.height, onWall ? 'wall' : undefined)} position-y={pose.height} rotation-y={-rad(pose.rot)}>
        <meshBasicMaterial color={color} transparent opacity={0.85} />
      </mesh>
      <mesh quaternion={new THREE.Quaternion().setFromUnitVectors(FORWARD, normal)} position={normal.clone().multiplyScalar(0.05).setY(normal.y * 0.05 + (onWall ? pose.height : ghost!.at.height))} renderOrder={4} geometry={RING}>
        <meshBasicMaterial color={color} transparent opacity={0.8} depthTest={false} />
      </mesh>
    </group>
  )
}
