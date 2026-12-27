// Camera: orbit, pinch and pan within limits, eased moves between the house, a level, a room and a single thing.
import { OrbitControls } from '@react-three/drei'
import { useFrame, useThree } from '@react-three/fiber'
import { useEffect, useMemo, useRef } from 'react'
import * as THREE from 'three'
import type { OrbitControls as Controls } from 'three-stdlib'
import { contourAt, covers, spotIn, type Floor } from '../lib/geometry'
import type { Pt } from '../lib/types'
import type { HouseSceneProps } from './api'
import { before, CURB, lowerFrom, reachFor, tiltFor, topAt, wayTo, type Thing } from './close'
import type { Look } from './look'
import { drawnOf, reducedMotion, Spring, type Runtime } from './runtime'

export interface View {
  target: THREE.Vector3
  /** Radius of the sphere that must stay in sight. */
  radius: number
  /** Angle from straight above, radians. */
  polar: number
  azimuth?: number
}
const HOME_AZIMUTH = -0.62
/** The middle of the picture of a room. In an L-shaped one that may be a place next door. */
export const middleOf = ({ polygon }: Floor): Pt => { const xs = polygon.map((p) => p.x), ys = polygon.map((p) => p.y); return { x: (Math.min(...xs) + Math.max(...xs)) / 2, y: (Math.min(...ys) + Math.max(...ys)) / 2 } }
/** What the camera goes round in a room: its middle, or else the best place inside it. */
export const centre = (c: Floor): Pt => { const p = middleOf(c); return covers(c, p) ? p : spotIn(c) }
/** Metres round the middle of what a camera watches that are kept in sight; the far end may run off the picture. */
const ZONE = 4.5
/** Higher than any wall. */
const TALL = 5

export function Rig({ view, look, room, bounds, inset, turning, still, jump, rt }: {
  view: View; look: Look | null; /** `centre` of the room that is looked at. The camera goes round it and does not leave it. */ room: Pt | null
  bounds: THREE.Box3; inset: HouseSceneProps['inset']; turning?: boolean; still?: boolean; jump?: boolean; rt: Runtime
}) {
  const { camera, scene, size, invalidate } = useThree()
  const controls = useRef<Controls>(null)
  const goal = useRef<(View & { speed: number }) | null>(null)
  /** Still to be found among the models: the scene that shows it is only just being drawn. */
  const wanted = useRef<Look | null>(null)
  /** What the camera is at, and where that was in the last frame: a vacuum cleaner drives on, and floors come down. */
  const held = useRef<{ thing: Thing; model: THREE.Object3D | null; at: THREE.Vector3; share: number } | null>(null)
  const lowered = useRef(new Spring(0)), from = useRef(0)
  const offset = useRef({ x: new Spring((inset.right - inset.left) / 2), y: new Spring((inset.bottom - inset.top) / 2) })
  const applied = useRef('')
  const touched = useRef(false)
  /** Side the house was seen from before the camera went up to something: it goes back there. */
  const came = useRef<number | null>(null)
  const spherical = useMemo(() => new THREE.Spherical(), [])

  /** Distance from which the sphere fits the part of the canvas the panels leave free. */
  const fit = (radius: number) => {
    const tan = Math.tan(THREE.MathUtils.degToRad((camera as THREE.PerspectiveCamera).fov / 2))
    const w = Math.max(120, size.width - inset.left - inset.right), h = Math.max(120, size.height - inset.top - inset.bottom)
    return radius / Math.sin(Math.atan(tan * Math.min(w, h) / size.height))
  }

  /** Where to stand to see it, from what is drawn now. */
  const aim = (l: Look): View => {
    // Rays meet things where they were last drawn, and before the first frame that is nowhere.
    scene.updateMatrixWorld()
    const { own, model } = drawnOf(rt, l.id)
    const box = new THREE.Box3()
    for (const o of model?.userData.moves ? [model] : own) box.expandByObject(o)
    const spot = new THREE.Vector3(l.spot.x, l.spot.y, l.spot.z)
    if (box.isEmpty()) box.setFromCenterAndSize(spot, new THREE.Vector3(0.3, 0.3, 0.3))
    const middle = box.getCenter(new THREE.Vector3()), size = box.getSize(new THREE.Vector3())
    const thing: Thing = { at: { x: middle.x, y: middle.z }, half: { x: size.x / 2, y: size.z / 2 }, wall: l.wall }
    held.current = { thing, model, at: model ? new THREE.Vector3().setFromMatrixPosition(model.matrixWorld) : spot, share: 1 }
    // Models look along +z.
    const face = model ? new THREE.Vector3(0, 0, 1).applyQuaternion(model.getWorldQuaternion(new THREE.Quaternion())) : null
    const turn = -THREE.MathUtils.degToRad(l.rot), front = face && !l.wall && Math.hypot(face.x, face.z) > 0.1 ? Math.atan2(face.x, face.z) : turn
    const floor = l.levelId ? (rt.levels.get(l.levelId)?.y ?? 0) : 0, room = l.rooms.find((c) => c.id === l.room)
    // A camera is looked at together with the ground it watches, from further away and further up.
    const ground = l.zone && l.zone.reduce<THREE.Vector3>((sum, p) => sum.add(new THREE.Vector3(p.x, floor, p.y)), new THREE.Vector3()).divideScalar(l.zone.length)
    const target = ground ? middle.clone().lerp(ground, 0.6) : middle
    // The ground stays where it is while the floors come together.
    if (ground && !l.levelId) held.current.share = 0.4
    const radius = ground ? THREE.MathUtils.clamp( Math.max(...l.zone!.map((p) => Math.hypot(p.x - target.x, p.y - target.z))), 1.25, ZONE) : reachFor(size, !!l.levelId), distance = fit(radius)
    const others = [...rt.pickables].filter((o) => !own.includes(o) && !o.userData.opening && (!l.levelId || (o.userData.levelId === l.levelId && o.userData.roof === undefined && !o.userData.fence && !o.userData.out)))
    const ray = new THREE.Raycaster(), way = new THREE.Vector3(), near = new THREE.Vector4()
    const aside = new THREE.Vector3(), eye = new THREE.Vector3(), broad = Math.max(size.x, size.z) * 0.35
    const points = [...(ground ? [ground] : []), middle, middle.clone().setY(box.max.y - size.y * 0.1), middle.clone().setY(box.min.y + size.y * 0.1)]
    const blocked = (w: { azimuth: number; polar: number }) => {
      way.setFromSphericalCoords(1, w.polar, w.azimuth)
      const flat = { x: Math.sin(w.azimuth), y: Math.cos(w.azimuth) }
      near.set(flat.x, flat.y, lowerFrom(flat, thing, room ? centre(room) : null), CURB)
      let cost = 0
      aside.set(flat.y, 0, -flat.x).multiplyScalar(broad)
      for (const p of [...points, middle.clone().add(aside), middle.clone().sub(aside)]) {
        // From the thing to the eye.
        ray.set(p, eye.copy(way).multiplyScalar(distance).add(target).sub(p).normalize())
        ray.near = 0.03
        ray.far = distance
        const met = ray.intersectObjects(others, false)
        cost += Number(met.some((h) => {
          if (!l.levelId) return true
          const at = { x: h.point.x, y: h.point.z }
          // Walls make way, and so does what stands in the rooms behind them.
          return h.object.userData.cut ? h.point.y - floor < topAt(near, TALL, at) : before(near, at) <= 0 || contourAt(l.rooms, at)?.id === l.room
        }))
        // Still, the longer the way to the next wall, the more of the room is in the picture.
        const wall = p === middle && met.find((h) => h.object.userData.cut)
        if (wall) cost += 0.5 * (1 - wall.distance / distance)
      }
      return cost
    }
    return { target, radius, ...wayTo(front, Math.atan2(camera.position.x - target.x, camera.position.z - target.z), ground ? 0.95 : tiltFor(size, l.wall), l.wall, blocked) }
  }

  const first = useRef(true)
  useEffect(() => {
    wanted.current = look
    held.current = null
    if (!first.current) touched.current = false
    const side = came.current ?? undefined
    if (!look) came.current = null
    else came.current ??= first.current ? HOME_AZIMUTH : spherical.setFromVector3(camera.position.clone().sub(controls.current!.target)).theta
    if (first.current) {
      first.current = false
      const still = reducedMotion()
      // The build-up is watched from a little further round and back, drifting to the home view.
      spherical.set(fit(view.radius) * (still ? 1 : 1.22), view.polar - (still ? 0 : 0.1), HOME_AZIMUTH + (still ? 0 : 0.55))
      camera.position.setFromSpherical(spherical).add(view.target)
      controls.current!.target.copy(view.target)
      controls.current!.update()
      if (!still) goal.current = { ...view, azimuth: HOME_AZIMUTH, speed: 2.2 }
    } else goal.current = { ...view, azimuth: look ? undefined : side, speed: jump ? 1e3 : 5 }
    invalidate()
  }, [view, look?.id])
  // Back in its card after being turned by hand, or given another shape: frame the house again.
  useEffect(() => {
    if (look) wanted.current = look
    else if (still || !touched.current) goal.current = { ...view, azimuth: HOME_AZIMUTH, speed: goal.current?.speed ?? 5 }
    invalidate()
  }, [still, size.width, size.height])
  // On its way it heads for the place that is left anyway; standing, it steps back when a sheet has come up higher.
  useEffect(() => {
    if (!goal.current && !touched.current) {
      if (look) wanted.current = look
      else if (room) goal.current = { ...view, speed: 5 }
    }
    invalidate()
  }, [inset.top, inset.right, inset.bottom, inset.left])

  useFrame((_, delta) => {
    const dt = Math.min(delta, 0.05), c = controls.current!
    let moving = offset.current.x.step((inset.right - inset.left) / 2, dt, 8)
    moving = offset.current.y.step((inset.bottom - inset.top) / 2, dt, 8) || moving
    const key = [size.width, size.height, offset.current.x.v.toFixed(1), offset.current.y.v.toFixed(1)].join()
    if (key !== applied.current) {
      applied.current = key
      camera.setViewOffset(size.width, size.height, offset.current.x.v, offset.current.y.v, size.width, size.height)
    }
    if (wanted.current) {
      goal.current = { ...aim(wanted.current), speed: 4.5 }
      wanted.current = null
    }
    const h = held.current
    // A model taken off the scene, when a spot gets its device for one, no longer says where the thing is.
    if (h?.model && rt.pickables.has(h.model)) {
      h.model.updateWorldMatrix(true, false)
      const by = new THREE.Vector3().setFromMatrixPosition(h.model.matrixWorld).sub(h.at)
      if (by.lengthSq() > 1e-8) {
        h.at.add(by)
        h.thing.at = { x: h.thing.at.x + by.x, y: h.thing.at.y + by.z }
        by.multiplyScalar(h.share)
        if (goal.current) goal.current.target.add(by)
        else (c.target.add(by), camera.position.add(by), c.update())
        moving = true
      }
    }
    const g = goal.current
    if (g) {
      const k = reducedMotion() ? 1 : 1 - Math.exp(-g.speed * dt), distance = THREE.MathUtils.clamp(fit(g.radius), c.minDistance, c.maxDistance) // Further away the controls do not let it, and it would never arrive.
      spherical.setFromVector3(camera.position.clone().sub(c.target))
      const turn = g.azimuth === undefined ? 0 : Math.atan2(Math.sin(g.azimuth - spherical.theta), Math.cos(g.azimuth - spherical.theta))
      const left = Math.abs(distance - spherical.radius) / distance + Math.abs(g.polar - spherical.phi) + Math.abs(turn) + c.target.distanceTo(g.target) / g.radius
      const t = left < 0.004 ? 1 : k
      spherical.radius += (distance - spherical.radius) * t
      spherical.phi += (g.polar - spherical.phi) * t
      spherical.theta += turn * t
      c.target.lerp(g.target, t)
      camera.position.setFromSpherical(spherical).add(c.target)
      c.update()
      if (t === 1) goal.current = null
      moving = true
    }
    if (turning && !g && !touched.current && !reducedMotion()) {
      spherical.setFromVector3(camera.position.clone().sub(c.target))
      spherical.theta += dt * 0.1
      camera.position.setFromSpherical(spherical).add(c.target)
      c.update()
      moving = true
    }
    // Whatever stands between the camera and the room steps aside, more so the lower one looks from.
    if (lowered.current.step(!still && (room || look?.levelId) ? 1 : 0, dt, 5)) moving = true
    const x = camera.position.x - c.target.x, z = camera.position.z - c.target.z, flat = Math.hypot(x, z) || 1, way = { x: x / flat, y: z / flat }
    if (room || (look && h)) from.current = lowerFrom(way, look && h ? h.thing : null, room)
    const high = THREE.MathUtils.smoothstep(Math.atan2(camera.position.y - c.target.y, flat), 0.95, 1.25)
    const now = new THREE.Vector4(way.x, way.y, from.current, CURB + (TALL - CURB) * Math.max(high, 1 - lowered.current.v))
    if (now.clone().sub(rt.near).lengthSq() > 1e-9) {
      rt.near.copy(now)
      moving = true
    }
    if (moving) invalidate()
  })

  return (
    <OrbitControls
      ref={controls as never} makeDefault enabled={!still} enableDamping dampingFactor={0.14} rotateSpeed={0.7} zoomSpeed={0.9}
      minPolarAngle={0.12} maxPolarAngle={1.46} minDistance={1} enablePan={!room && !look} maxDistance={fit(bounds.getSize(new THREE.Vector3()).length() / 2) * 1.3}
      onStart={() => ((goal.current = null), (touched.current = true))}
      onChange={() => {
        // Never lost: the point being orbited stays near the house, and the camera moves with any correction.
        const c = controls.current
        if (!c || room || look) return
        const fixed = c.target.clone().clamp(bounds.min, bounds.max)
        if (!fixed.equals(c.target)) {
          camera.position.add(fixed.clone().sub(c.target))
          c.target.copy(fixed)
        }
      }}
    />
  )
}
