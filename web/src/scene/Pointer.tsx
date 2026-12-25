// Taps and drags on the canvas: selecting, placing a new device, moving furniture and devices while editing.
import { useThree } from '@react-three/fiber'
import { useEffect, useRef, useState } from 'react'
import * as THREE from 'three'
import { kindOf } from '../lib/catalog'
import { contourAt, distToSegment, heading, houseWalls, placementPose, projectOnWall, rad } from '../lib/geometry'
import type { DeviceKind, Item, Level, Placement, Pt } from '../lib/types'
import { adaptAnchor, deviceAnchor, faceAnchor, placeName, snap, snapItem, wallAnchor } from './anchor'
import type { HouseSceneProps } from './api'
import { deviceModel } from './devices'
import { ACCENT } from './LevelView'
import { itemPose } from './pose'
import { itemModel } from './furniture'
import { arrayOf, roofSurface, type Roof } from './roof'
import { hung, useRedraw, wallTop, type Runtime } from './runtime'
import { isShelter, under as covers } from './shelter'
import { looksTo } from './things'
import { contoursOf } from './scales'
import { nearHome } from './yard'

/** Finger travel that still counts as a tap, CSS px; the marker's tap target is 44 px across. */
const SLOP = 8, MARKER_REACH = 22
/** Pixels round a tap, nearest first. */
const BESIDE = [[-7, 0], [7, 0], [0, -7], [0, 7], [-10, -10], [10, -10], [-10, 10], [10, 10]] as const

type Drag =
  | { type: 'item'; level: Level; item: Item; object: THREE.Object3D; planeY: number; grab: Pt; onRoof: boolean; riders: { object: THREE.Object3D; from: THREE.Vector3 }[]; to?: { x: number; y: number; rot: number } }
  | { type: 'placement'; level: Level; placement: Placement; object: THREE.Object3D | undefined; to?: { levelId: string; anchor: Placement['anchor'] } }
/** A place under the pointer: `at` is exactly the surface that was hit, `normal` where it looks. */
type Surface = { level: Level; at: Placement['anchor']; normal: THREE.Vector3 }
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
      return p && { x: p.x, y: p.z }
    }
    const shown = (o: THREE.Object3D | null): boolean => !o || (o.visible && shown(o.parent))
    /** Nearest visible thing under the ray; walls only count up to where they are cut. Taps look through doors and windows, `solid` stops at them. */
    const hits = (solid = false) => raycaster.intersectObjects([...rt.pickables], false).filter((h) => {
      if (!shown(h.object) || (h.object.userData.opening && !solid)) return false
      const { cut, levelId } = h.object.userData, level = cut ? rt.levels.get(levelId) : undefined
      return !level || h.point.y - level.y <= wallTop(rt, levelId, { x: h.point.x, y: h.point.z }) + 0.01
    })
    const markerAt = (e: PointerEvent, reach = MARKER_REACH) => {
      const r = el.getBoundingClientRect()
      let best: string | null = null, bestD = reach
      for (const [key, at] of rt.screen) {
        const d = Math.hypot(at.x - (e.clientX - r.left), at.y - (e.clientY - r.top))
        if (key.startsWith('p:') && d < bestD) (best = key.slice(2)), (bestD = d)
      }
      return best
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
    const anchorAt = (level: Level, floor: string, kind: DeviceKind, before: Placement['anchor']): Placement['anchor'] | null => {
      const { height } = before
      const at = rt.levels.get(floor)
      // Aim at the wall where it is drawn: a cut wall ends below a camera's mounting height.
      const p = at && onPlane(at.y + (before.type === 'wall' || kindOf(kind).mount === 'wall' ? hung(height, true, at) : height))
      return p ? deviceAnchor(level, kind, p, height, before) : null
    }
    const point = (p: Pt, height: number): Placement['anchor'] => ({ type: 'point', x: snap(p.x), y: snap(p.y), height: Math.round(height * 100) / 100 })
    /** What the pointer touches (call `ray` first): a wall face, the roof, the top of something, a floor or the ground. `skip` is what is being dragged. */
    const surfaceAt = (skip?: THREE.Object3D): Surface | null => {
      const { home, roofList, levelId } = latest.current
      const hit = hits(true).find((h) => h.object !== skip && h.object.userData.pick?.type !== 'placement')
      const opened = home.levels.find((l) => l.id === levelId), cut = opened && rt.levels.get(opened.id)
      // The section of a wall cut open is drawn by the shader; without a face to hit, the ray would fall through it to the floor.
      const top = cut && !latest.current.whole && onPlane(cut.y + cut.top)
      if (opened && top && (!hit || raycaster.ray.origin.distanceTo(new THREE.Vector3(top.x, cut.y + cut.top, top.y)) < hit.distance)) {
        const wall = houseWalls(opened.walls).find((w) => distToSegment(top, w.a, w.b) <= w.thickness / 2), along = wall && projectOnWall(wall, top).offset
        const gap = opened.openings.some((o) => o.wallId === wall?.id && Math.abs(o.offset - along!) < o.width / 2)
        if (wall && !gap) return { level: opened, at: wallAnchor({ walls: [wall] }, top, snap(cut.top))!, normal: UP }
      }
      if (hit) {
        const u = hit.object.userData, p = { x: hit.point.x, y: hit.point.z }
        const normal = hit.face!.normal.clone().transformDirection(hit.object.matrixWorld)
        const roof = u.roof === undefined ? undefined : roofList[u.roof]
        const level = roof ? home.levels[roof.level] : home.levels.find((l) => l.id === u.levelId)
        if (level) {
          const height = hit.point.y - (roof ? level.elevation : (rt.levels.get(level.id)?.y ?? 0))
          // Gable ends and parapets belong to the roof's mesh, but from outside they are walls. A chimney is not, nor is a parapet's inner side.
          const outside = roof && !roof.item && !contourAt(contoursOf(level), { x: p.x + normal.x * 0.4, y: p.y + normal.z * 0.4 })
          if (u.fence) { const at = faceAnchor(level, p, height, { x: normal.x, y: normal.z }); if (at) return { level, at, normal } }
          const face = (u.cut || outside) && Math.abs(normal.y) < 0.3 ? faceAnchor(level, p, height, { x: normal.x, y: normal.z }) : null
          if (face) return { level, at: face, normal }
          if (roof) return { level, at: { ...point(p, (roofSurface(roof, p)?.y ?? hit.point.y) - level.elevation), on: 'roof' } as Placement['anchor'], normal }
          if (!u.cut) return { level, at: point(p, height), normal }
        }
      }
      for (const level of [...home.levels].reverse()) {
        const at = rt.levels.get(level.id), p = at && at.fade > 0.5 ? onPlane(at.y) : null
        if (p && (contourAt(contoursOf(level), p) || (level === opened && (level.elevation < 0 || !contoursOf(level).length)))) return { level, at: point(p, 0), normal: UP }
      }
      return grounds()
    }
    const grounds = (): Surface | null => {
      const { home } = latest.current, ground = home.levels.find((l) => l.elevation >= 0) ?? home.levels[0], p = onPlane(0)
      return ground && p ? { level: ground, at: point(nearHome(home, p), -ground.elevation), normal: UP } : null
    }

    let start: { x: number; y: number; id: number } | null = null
    let moved = false
    let drag: Drag | null = null, putBack = () => {}
    const fingers = new Set<number>()

    const tap = (e: PointerEvent) => {
      const { placing, onPlace, onSelect, home, closed } = latest.current
      ray(e)
      if (placing) {
        const s = surfaceAt()
        if (s) onPlace(s.level.id, adaptAnchor(s.level, s.at, placing, s.level.id === latest.current.levelId && !latest.current.whole))
        return
      }
      // Next to a name only the marker itself counts, not the space round it.
      const name = latest.current.editing ? undefined : nameAt(e), marker = markerAt(e, name ? 14 : undefined)
      if (marker) return onSelect({ type: 'placement', id: marker })
      if (name) return onSelect({ type: 'room', id: name })
      let hit = hits()[0]
      // From far away a pond is as small as a fingertip: what stands outside just beside the tap was meant.
      if (closed && !hit?.object.userData.pick)
        for (const [x, y] of BESIDE) {
          ray({ clientX: e.clientX + x, clientY: e.clientY + y })
          const other = hits()[0]
          if (other?.object.userData.pick && (other.object.userData.out || other.object.userData.roof !== undefined)) {
            hit = other
            break
          }
        }
      const pick = hit?.object.userData.pick as HouseSceneProps['selected'] | undefined
      const device = pick?.type === 'item' && !latest.current.editing ? rt.hosts.get(pick.id) : undefined
      if (device) return onSelect({ type: 'placement', id: device })
      if (pick) return onSelect(pick)
      // A wall belongs to the room it looks into, not to the one behind it.
      const face = hit?.object.userData.cut ? hit.face!.normal.clone().transformDirection(hit.object.matrixWorld).multiplyScalar(0.1).add(hit.point) : null
      if (!closed)
        for (const level of [...home.levels].reverse()) {
          const at = rt.levels.get(level.id), p = !at || at.fade <= 0.5 ? null : face ? (hit!.object.userData.levelId === level.id ? { x: face.x, y: face.z } : null) : onPlane(at.y)
          const room = p && contourAt(contoursOf(level), p)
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
        return found ? { type: 'placement', ...found, object: rt.objects.get('p:' + pick.id) } : null
      }
      const level = pick?.type === 'item' ? latest.current.home.levels.find((l) => l.id === hit!.object.userData.levelId) : undefined
      const item = level?.items.find((i) => i.id === pick!.id), object = item && rt.objects.get('i:' + item.id)
      if (!level || !item || !object) return null
      // What lies on the roof of a gazebo goes with it.
      const on = isShelter(item.kind) ? [...level.items.filter((i) => i.mount === 'roof' && covers(item, i)).map((i) => 'i:' + i.id), ...level.placements.filter((p) => p.anchor.type === 'point' && p.anchor.on && covers(item, p.anchor)).map((p) => 'p:' + p.id)] : []
      const riders = on.flatMap((key) => { const o = rt.objects.get(key); return o ? [{ object: o, from: o.position.clone() }] : [] })
      return { type: 'item', level, item, object, riders, planeY: hit!.point.y, grab: { x: item.x - hit!.point.x, y: item.y - hit!.point.z }, onRoof: !!itemPose(item, latest.current.roofList).roof }
    }

    const dragTo = (d: Drag, e: PointerEvent) => {
      ray(e)
      if (d.type === 'item') {
        const p = onPlane(d.planeY)
        if (!p) return
        // Panels on a roof have no walls to back against.
        d.to = snapItem(d.onRoof || isShelter(d.item.kind) ? { walls: [] } : d.level, d.item, { x: p.x + d.grab.x, y: p.y + d.grab.y })
        const pose = itemPose({ ...d.item, ...d.to }, latest.current.roofList)
        d.object.position.copy(pose.position)
        d.object.quaternion.copy(pose.quaternion)
        const by = new THREE.Vector3(d.to.x - d.item.x, 0, d.to.y - d.item.y)
        rt.objects.get('r:' + d.item.id)?.position.copy(by)
        for (const r of d.riders) r.object.position.copy(r.from).add(by)
      } else {
        // On a closed house it follows the surface: up the wall, round the corner, onto the roof, down to the ground.
        const hit = latest.current.closed ? surfaceAt(d.object) : null
        // Panels pulled across a wall or a fence stay panels: they go to the ground behind the pointer.
        const s = hit?.at.type === 'wall' && d.placement.kind === 'solar' && d.placement.anchor.type === 'point' ? grounds() : hit, level = s?.level ?? d.level
        // What stands in the yard is dragged over the ground, not over a floor lifted above it.
        const spot = rt.points.get('p:' + d.placement.id)?.levelId, floor = !s && spot?.startsWith('yard:') ? spot : level.id
        const anchor = s ? adaptAnchor(level, s.at, d.placement.kind, false) : anchorAt(level, floor, d.placement.kind, d.placement.anchor)
        const pose = anchor && placementPose(level, { ...d.placement, anchor })
        if (!anchor || !pose) return
        d.to = { levelId: level.id, anchor }
        const { home, roofList } = latest.current, panels = arrayOf(level, home.levels.indexOf(level), { ...d.placement, anchor }, roofList, home.northDeg)
        if (panels && d.object) {
          const lies = itemPose(panels, roofList), ground = lies.roof ? 0 : (rt.levels.get('yard:' + level.id)?.y ?? 0)
          d.object.position.copy(d.object.parent!.worldToLocal(lies.position.clone().setY(lies.position.y + ground)))
          d.object.quaternion.copy(lies.quaternion)
          rt.drag = { key: 'p:' + d.placement.id, pos: lies.position.clone().setY(lies.position.y + ground + 0.2) }
          return invalidate()
        }
        const pos = new THREE.Vector3(pose.x, (rt.levels.get(floor)?.y ?? 0) + hung(pose.height, anchor.type === 'wall', rt.levels.get(floor)), pose.y)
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
        setGhost(e.target === gl.domElement ? surfaceAt() : null)
      }
    }
    const up = (e: PointerEvent) => {
      fingers.delete(e.pointerId)
      if (!start || e.pointerId !== start.id) return
      if (e.type === 'pointercancel') return abort()
      const d = drag
      start = drag = null
      if (d && controls) controls.enabled = true
      if (d?.to && d.type === 'item') latest.current.onMoveItem(d.level.id, d.item.id, d.to)
      else if (d?.to && d.type === 'placement') latest.current.onMovePlacement(d.to.levelId, d.placement.id, d.to.anchor)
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
      <mesh geometry={deviceModel(placing, pose.height)} position-y={pose.height} rotation-y={-rad(pose.rot)}>
        <meshBasicMaterial color={color} transparent opacity={0.85} />
      </mesh>
      <mesh quaternion={new THREE.Quaternion().setFromUnitVectors(FORWARD, normal)} position={normal.clone().multiplyScalar(0.05).setY(normal.y * 0.05 + (onWall ? pose.height : ghost!.at.height))} renderOrder={4} geometry={RING}>
        <meshBasicMaterial color={color} transparent opacity={0.8} depthTest={false} />
      </mesh>
    </group>
  )
}
