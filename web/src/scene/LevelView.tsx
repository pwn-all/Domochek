// One level: walls, openings, floors, furniture, device models and the floor overlays of the modes.
import { useFrame } from '@react-three/fiber'
import { useEffect, useMemo, useRef } from 'react'
import * as THREE from 'three'
import { contourAt, footprints, houseWalls, placementPose, pointInPolygon, rad } from '../lib/geometry'
import { before, NEVER } from './close'
import { Blinds, LockView, Thing, ValveView } from './Activity'
import type { Device, Home, Id, Item, Level, Pt } from '../lib/types'
import type { HouseSceneProps } from './api'
import { deviceModel } from './devices'
import { itemModel } from './furniture'
import { flatGeometry, Mesher, offsetPolygon } from './geo'
import { COVERED, paneMaterial, partMaterials, type Fx, type PartMaterials } from './materials'
import { itemPose, rackGeometry, standingOn, wells, type ItemPose } from './pose'
import { Sheen } from './Energy'
import { isWater, Water } from './Water'
import { arrayOf, bareWalls, coverOf, roofTop, spotOf, type Roof } from './roof'
import { hung, phase, reducedMotion, risesAt, Spring, unhung, useRedraw, wallTop, type Runtime, type Spot } from './runtime'
import { contoursOf, leafAt, powerColor, roomOf, roomPower, roomTemps, tempColor } from './scales'
import { isShelter, shelterOf, type Shelter } from './shelter'
import { hatch } from './textures'
import { barriers, coveredOpening, facing, footOf, hangs, looksTo, MOWER, standsOf, trackOf } from './things'
import { fenceGeometry, leafUnder, ontoLeaf, openingParts, swung, WALL, wallsGeometry, watchedOpenings } from './walls'
import { isOutdoors, itemOutdoors, lawnAt, onFence, zoneOf } from './yard'

export const ACCENT = { light: 0xe06d38, dark: 0xf0834f }
const FLOOR_Y = 0.02

export function ItemView({ item, shelter, pose, mats, rt, on, levelId, roof, dark, device }: {
  /** What carries its roof, for a gazebo or a canopy. */ shelter?: Shelter
  /** Key of Runtime.levels it stands on. */ on: string; /** These panels are a device, not a thing drawn on the plan. */ device?: boolean
  item: Item; pose: ItemPose; mats: PartMaterials; rt: Runtime; levelId: Id; roof?: number; dark: boolean
}) {
  const model = itemModel(item.kind, item.w, item.d, shelter?.height ?? item.h, shelter?.held)
  const rack = useMemo(() => (pose.lift ? rackGeometry(item.w, item.d, pose.rack, pose.lift) : null), [item.w, item.d, pose.rack, pose.lift])
  useEffect(() => () => rack?.dispose(), [rack])
  const pick = { pick: { type: device ? 'placement' : 'item', id: item.id }, levelId, roof, out: on !== levelId }, key = (device ? 'p:' : 'i:') + item.id
  return (
    <group
      position={pose.position} quaternion={pose.quaternion} dispose={null}
      ref={(o) => {
        if (!o) return
        rt.objects.set(key, o)
        return () => void rt.objects.delete(key)
      }}
    >
      <mesh
        geometry={model.solid} material={mats.solid} customDepthMaterial={mats.depth} castShadow receiveShadow userData={pick}
        ref={(o) => {
          if (!o) return
          rt.pickables.add(o)
          return () => void rt.pickables.delete(o)
        }}
      />
      {model.glass && <mesh geometry={model.glass} material={mats.glass} renderOrder={2} />}
      {rack && <mesh geometry={rack} material={mats.solid} castShadow receiveShadow />}
      {item.kind === 'solar' && <Sheen id={item.id} w={item.w} d={item.d} h={item.h} on={on} dark={dark} rt={rt} />}
      {isWater(item.kind) && <Water item={item} on={on} rt={rt} />}
    </group>
  )
}

interface Props {
  home: Home
  level: Level
  index: number
  devices: Record<Id, Device>
  mode: HouseSceneProps['mode']
  selected: HouseSceneProps['selected']
  roofList: Roof[]
  rt: Runtime
  shown: boolean
  /** The house is looked at from outside, so what stands round it is part of the picture. */
  outdoors: boolean
  /** The whole house stands closed, nothing lifted off. */
  closed: boolean
  /** Height its walls are cut at; null when they stand whole. */
  cut: number | null
  /** It is the level looked into: its walls make way for the camera. */
  near: boolean
  /** The room that is looked at close by: what stands between it and the camera is taken away. */
  focus: Id | null
  /** Height of the floor now: elevation plus the exploded offset. */
  y: number
  /** The backdrop is dark, so overlays use the light accent. */
  onDark: boolean
}

export function LevelView({ home, level, index, devices, mode, selected, roofList, rt, shown, outdoors, cut, closed, near, focus, y, onDark }: Props) {
  const invalidate = useRedraw()
  const accent = onDark ? ACCENT.dark : ACCENT.light
  const fx = useMemo<Fx>(() => ({ uCut: { value: 0 }, uFade: { value: 0 }, uNear: { value: NEVER } }), [])
  const mats = useMemo(() => partMaterials(fx), [fx])
  const yardFx = useMemo<Fx>(() => ({ uCut: { value: 0 }, uFade: { value: 0 }, uSnow: rt.snow }), [rt])
  const yardMats = useMemo(() => partMaterials(yardFx), [yardFx])
  useEffect(() => () => (mats.dispose(), yardMats.dispose()), [mats, yardMats])

  const list = contoursOf(level)
  const watched = useMemo(() => watchedOpenings(level), [level.walls, level.openings, level.placements])
  const watchedKey = [...watched.keys()].sort().join()
  const stands = useMemo(() => standsOf(level), [level.walls, level.items, level.placements])
  // By value: a robot starts anew when its way changes, and not when something is moved elsewhere.
  const standing = useMemo(() => JSON.stringify(standingOn(home, index, roofList)), [home, index, roofList])
  const below = home.levels[index - 1]
  // The same way stays the same: a robot that waits somewhere does not jump because a lamp was moved.
  const ways = useRef(new Map<string, ReturnType<typeof trackOf>>())
  const track = (...by: Parameters<typeof trackOf>) => { const key = JSON.stringify(by); if (!ways.current.has(key)) { if (ways.current.size > 50) ways.current.clear(); ways.current.set(key, trackOf(...by)) } return ways.current.get(key)! }
  const tracks = useMemo(() => new Map(level.placements.flatMap((p) => {
    const stand = (p.kind === 'vacuum' || p.kind === 'mower') && stands.get(p.id)
    if (!stand) return []
    const dock = { x: stand.x, y: stand.z }, others = [...stands].filter(([id]) => id !== p.id).map(([, s]) => s), room = contourAt(list, dock), floor = { items: JSON.parse(standing) as Item[] }
    if (room) return [[p.id, track(room.polygon, floor, others, dock, [...room.holes, ...wells(below, room), ...barriers(level)])] as const]
    const lawn = p.kind === 'mower' && lawnAt(home, dock)
    return lawn ? [[p.id, track(lawn, floor, others, dock, [...footprints(level), ...level.walls.filter((w) => w.fence).map((w) => [w.a, w.b]), ...barriers(level)], MOWER)] as const] : []
  })), [stands, list, standing, level.openings, below?.items])
  const slab = index > 0 ? Math.max(0.1, level.elevation - (below!.elevation + below!.height)) : 0

  const under = useMemo(() => coverOf(home, index, roofList), [home, index, roofList])
  const crown = Math.max(level.height, ...roofList.filter((r) => r.level === index && !r.item).map((r) => roofTop(r) - level.elevation))
  const bare = useMemo(() => bareWalls(home, index, roofList).join(), [home, index, roofList])

  const structure = useMemo(() => {
    const inside = (p: Pt) => list.some((c) => pointInPolygon(p, c.polygon))
    const m = new Mesher()
    if (slab)
      for (const centre of footprints(level)) {
        // Footprints follow wall centre lines; the slab reaches the outer faces and laps over the walls below, so no joint shows.
        const f = offsetPolygon(centre, Math.max(0, ...houseWalls(level.walls).map((w) => w.thickness)) / 2), holes = wells(below, { polygon: centre, holes: [] })
        m.sides(f, -slab - 0.05, 0.05, () => WALL.slab, -1)
        // Kept off the facade: seen from the sun, its rim would draw a hairline of shadow round the house.
        m.cap(offsetPolygon(f, -0.1), -slab, false, WALL.int, -1, holes)
        for (const h of holes) m.sides(h, -slab, FLOOR_Y, () => WALL.slab, -1, true)
      }
    const ids = new Set(level.walls.filter((w) => w.fence).map((w) => w.id)), seen = new Set(watchedKey ? watchedKey.split(',') : [])
    const house = { ...level, walls: houseWalls(level.walls), openings: level.openings.filter((o) => !ids.has(o.wallId)) }
    const parts = openingParts(house, inside, seen), gates = openingParts({ ...level, openings: level.openings.filter((o) => ids.has(o.wallId)) }, inside, seen)
    return {
      walls: wallsGeometry(house, inside, m, bare.split(',')),
      ...parts, leaves: [...parts.leaves.map((l) => ({ ...l, out: false })), ...gates.leaves.map((l) => ({ ...l, out: true }))],
      fence: fenceGeometry(level), gates: gates.fixed,
      floors: list.map((c) => ({ c, geometry: flatGeometry(c.polygon, FLOOR_Y, [...c.holes, ...wells(below, c)]) })),
    }
  }, [level.walls, level.openings, level.height, list, watchedKey, below?.items, slab, bare])
  const locks = useMemo(() => level.placements.flatMap((p) => { const pose = p.kind === 'lock' && placementPose(level, p); if (!pose) return []; const leaf = leafUnder(level, structure.leaves, p); return [{ id: p.id, pose: leaf ? { ...pose, ...ontoLeaf(leaf, pose) } : pose, leaf }] }), [level, structure])
  useEffect(() => () => {
    for (const g of [structure.walls, structure.fixed, structure.glass, structure.fence, structure.gates, ...structure.leaves.flatMap((l) => [l.solid, l.glass]), ...structure.panes.map((p) => p.geometry), ...structure.floors.map((f) => f.geometry)]) g?.dispose()
  }, [structure])

  const paneMats = useMemo(() => structure.panes.map(() => paneMaterial(fx)), [structure, fx])
  useEffect(() => () => paneMats.forEach((m) => m.dispose()), [paneMats])
  const paneRooms = useMemo(() => structure.panes.map((p) => [contourAt(list, p.a)?.id, contourAt(list, p.b)?.id]), [structure, list])

  const sectors = useMemo(() => level.placements.flatMap((p) => {
    const zone = zoneOf(level, p)
    return zone ? [{ id: p.id, out: isOutdoors(level, p), geometry: flatGeometry(zone, 0.06) }] : []
  }), [level, list])
  useEffect(() => () => sectors.forEach((s) => s.geometry.dispose()), [sectors])

  // What each room's overlay should look like now; the frame loop eases towards it.
  const overlays = useMemo(() => {
    const temps = mode === 'climate' ? roomTemps(level, list, devices) : null
    const power = mode === 'energy' ? roomPower(level, list, devices) : null
    const max = Math.max(1500, ...(power?.values() ?? []))
    return new Map(list.map((c) => {
      const picked = selected?.type === 'room' && selected.id === c.id
      const temp = temps?.get(c.id)
      const unknown = !!temps && temp === undefined && !picked
      // No sensor: the floor is veiled and hatched instead of tinted.
      const color = picked ? new THREE.Color(accent) : unknown ? new THREE.Color(0xe9e5e0) : temp !== undefined ? tempColor(temp) : power ? powerColor(power.get(c.id) ?? 0, max) : null
      return [c.id, { color, opacity: picked ? 0.3 : unknown ? 0.6 : color ? 0.82 : 0, hatch: unknown }]
    }))
  }, [mode, level, list, devices, selected, accent])

  /** What stands in the rooms, by its key in Runtime.objects. */
  const inside = useMemo(() => new Map<string, Pt & { room: Id | undefined; spot?: Spot }>([
    ...level.items.filter((i) => !itemOutdoors(level, i)).map((i) => ['i:' + i.id, { x: i.x, y: i.y, room: contourAt(list, i)?.id }] as const),
    ...level.placements.filter((p) => !isOutdoors(level, p)).flatMap((p) => { const at = placementPose(level, p); return at ? [['p:' + p.id, { x: at.x, y: at.y, room: roomOf(level, list, p), ...(p.anchor.type === 'wall' && hangs(stands.get(p.id)) && { spot: { levelId: level.id, x: at.x, h: at.height, z: at.y, wall: true } }) }] as const] : [] }),
  ]), [level, list, stands])
  const core = useRef<THREE.Mesh>(null)
  const group = useRef<THREE.Group>(null), yard = useRef<THREE.Group>(null), face = useRef<THREE.Group>(null)
  // The yard stays where it is while the floors are lifted apart.
  const onGround = level === home.levels.find((l) => l.elevation >= 0)
  const leafRefs = useRef<(THREE.Group | null)[]>([])
  const overlayRefs = useRef(new Map<Id, THREE.Mesh<THREE.BufferGeometry, THREE.MeshBasicMaterial>>())
  const hatchRefs = useRef(new Map<Id, THREE.Mesh<THREE.BufferGeometry, THREE.MeshBasicMaterial>>())
  const sectorRefs = useRef(new Map<Id, THREE.Mesh<THREE.BufferGeometry, THREE.MeshBasicMaterial>>())
  // A level added later grows its walls from the floor up; during the opening build-up the timeline does that.
  const springs = useRef({ fade: new Spring(shown ? 1 : 0), yard: new Spring(outdoors ? 1 : 0), cut: new Spring(rt.intro >= 1 && !reducedMotion() ? 0 : (cut ?? level.height)), y: new Spring(y), leaves: new Map<string, Spring>(), named: new Map<string, Spring>() })
  const state = rt.levels.get(level.id) ?? { y, fade: 0, top: 0 }
  rt.levels.set(level.id, state)
  useEffect(() => () => ['', 'yard:', 'face:'].forEach((k) => rt.levels.delete(k + level.id)), [rt, level.id])
  useEffect(() => invalidate())

  useFrame((_, delta) => {
    const dt = Math.min(delta, 0.05), s = springs.current
    let moving = false
    const step = (spring: Spring, target: number, lambda?: number) => {
      if (spring.step(target, dt, lambda)) moving = true
      return spring.v
    }
    const named = (key: string, target: number, lambda?: number) => {
      let spring = s.named.get(key)
      if (!spring) s.named.set(key, (spring = new Spring(0)))
      return step(spring, target, lambda)
    }
    const start = risesAt(index, home.levels.length)
    const fade = step(s.fade, shown ? 1 : 0, 9) * phase(rt.intro, start, start + 0.2)
    fx.uFade.value = fade
    const top = step(s.cut, Math.min(cut ?? level.height, level.height), 8) * phase(rt.intro, start, start + 0.55)
    const roofed = closed && home.roof !== 'none' && [...rt.levels].every(([key, l]) => !key.startsWith('roof:') || l.fade === 1)
    fx.uCut.value = roofed && top === level.height ? COVERED : top
    group.current!.position.y = step(s.y, y, 6)
    group.current!.visible = fade > 0.004
    state.y = s.y.v
    state.fade = fade
    state.top = top
    // In a low room, what is meant to hang higher hangs under the ceiling. On the closed house a gable or a parapet goes on above it.
    state.limit = Math.max(0, (near || top < level.height ? top : crown) - 0.12)
    state.near = near
    fx.uNear!.value = near ? rt.near : NEVER
    core.current!.visible = near && rt.near.w < top
    for (const [key, at] of inside) {
      const o = rt.objects.get(key)
      if (o) o.visible = !near || rt.drag?.key === key || (!!selected && key.slice(2) === selected.id) || (!(focus && at.room !== focus && before(rt.near, at) > 0) && !(at.spot && unhung(rt, at.spot)))
    }
    const out = step(s.yard, outdoors ? 1 : 0, 9) * fade, ground = onGround ? level.elevation : s.y.v
    yardFx.uFade.value = out
    yard.current!.position.y = ground
    yard.current!.visible = face.current!.visible = out > 0.004
    rt.levels.set('yard:' + level.id, { ...state, y: ground, fade: out }).set('face:' + level.id, { ...state, fade: out })
    for (const p of level.placements) {
      const o = p.anchor.type === 'wall' && !onFence(level, p) && rt.drag?.key !== 'p:' + p.id && rt.objects.get('p:' + p.id)
      if (o && hangs(stands.get(p.id))) o.position.y = hung((p.anchor as { height: number }).height, true, state)
    }

    structure.leaves.forEach((leaf, i) => {
      // By its door, or one that is taken away would lend its swing to the next.
      const key = leaf.openingId + (i - structure.leaves.findIndex((x) => x.openingId === leaf.openingId))
      let spring = s.leaves.get(key)
      if (!spring) s.leaves.set(key, (spring = new Spring(leaf.rest)))
      const by = watched.get(leaf.openingId), open = by ? leafAt(level.placements.filter((p) => by.includes(p.id)).map((p) => ({ kind: p.kind, d: devices[p.deviceId ?? ''] }))) : 0
      const node = leafRefs.current[i], at = step(spring, leaf.rest + (leaf.open - leaf.rest) * open, leaf.lift || leaf.slide ? 2.5 : 5)
      if (!node) return
      if (leaf.slide) return void node.position.set(leaf.x + leaf.slide.x * at, 0, leaf.z + leaf.slide.y * at)
      if (!leaf.lift) return void (node.rotation.y = leaf.ry + at)
      // Rolled up under its lintel, which a wall cut open has lost: what is left of it ends where the wall does.
      const from = leaf.lift * 0.94 * at, end = Math.min(leaf.lift, wallTop(rt, level.id, { x: leaf.x, y: leaf.z }))
      node.visible = from < end
      node.scale.y = Math.max(0.001, (end - from) / end)
      node.position.y = from
    })
    for (const { id, pose, leaf } of locks) {
      const o = rt.objects.get('p:' + id), node = leaf && leafRefs.current[structure.leaves.indexOf(leaf)], mark = rt.points.get('p:' + id)
      if (!o || rt.drag?.key === 'p:' + id) continue
      const by = node ? node.rotation.y - leaf.ry - leaf.rest : 0, at = leaf ? swung(leaf, pose, by) : pose
      o.position.x = at.x
      o.position.z = at.y
      o.rotation.y = facing(pose.rot) + by
      if (mark) (mark.x = at.x), (mark.z = at.y)
    }
    paneMats.forEach((m, i) => {
      const lit = Math.max(...paneRooms[i]!.map((id) => (id && rt.roomLight.get(id)) || 0))
      m.opacity = Math.min(1, lit) * (0.1 + 0.8 * rt.night) * fade
      m.visible = m.opacity > 0.01
    })
    for (const [id, mesh] of overlayRefs.current) {
      const want = overlays.get(id)
      if (!want) continue
      const m = mesh.material
      if (want.color && m.color.getHex() !== want.color.getHex()) {
        if (m.opacity < 0.02) m.color.copy(want.color)
        else m.color.lerp(want.color, 1 - Math.exp(-8 * dt))
        moving = true
      }
      // Unlit overlays would glow at night; dim them with the daylight.
      m.opacity = named('o' + id, want.opacity) * fade * (1 - 0.4 * rt.night)
      mesh.visible = m.opacity > 0.005
      const h = hatchRefs.current.get(id)
      if (h) {
        h.material.opacity = named('h' + id, want.hatch ? 0.7 : 0) * fade
        h.visible = h.material.opacity > 0.005
      }
    }
    for (const [id, mesh] of sectorRefs.current) {
      const strong = mode === 'security' || (selected?.type === 'placement' && selected.id === id)
      mesh.material.opacity = named('s' + id, strong ? 0.26 : 0) * (mesh.userData.out ? out : fade)
    }
    if (moving || rt.intro < 1) invalidate()
  })

  const pickable = (o: THREE.Object3D | null) => {
    if (!o) return
    rt.pickables.add(o)
    return () => void rt.pickables.delete(o)
  }
  const opening = { cut: true, opening: true, levelId: level.id }, fence = { fence: true, levelId: level.id }
  const sectorColor = onDark ? 0xffc9ad : ACCENT.light
  const sectorViews = (out: boolean) => sectors.filter((s) => s.out === out).map((s) => (
    <mesh
      key={s.id} geometry={s.geometry} renderOrder={1} userData={{ out }}
      ref={(o) => {
        if (!o) return
        sectorRefs.current.set(s.id, o as never)
        return () => void sectorRefs.current.delete(s.id)
      }}
    >
      <meshBasicMaterial color={sectorColor} transparent opacity={0} depthWrite={false} />
    </mesh>
  ))
  const itemViews = (out: boolean) => level.items.map((item) => {
    const pose = itemPose(item, roofList)
    return pose.roof || itemOutdoors(level, item) !== out ? null : (
      <ItemView key={item.id} item={item} shelter={isShelter(item.kind) ? shelterOf(level, item) : undefined} pose={pose} mats={out ? yardMats : mats} rt={rt} on={(out ? 'yard:' : '') + level.id} levelId={level.id} dark={onDark} />
    )
  })
  const deviceViews = (key: string) => level.placements.map((p) => {
    const pose = spotOf(level, index, p, roofList)?.levelId === key + level.id ? placementPose(level, p) : null
    if (!pose) return null
    const view = { p, d: devices[p.deviceId ?? ''], height: pose.height, on: key + level.id, mats: key ? yardMats : mats, rt, levelId: level.id, dark: onDark, asleep: closed && !key && under(pose) }
    const panels = arrayOf(level, index, p, roofList, home.northDeg)
    if (panels) return <ItemView key={p.id} device item={panels} pose={itemPose(panels, roofList)} mats={key ? yardMats : mats} rt={rt} on={key + level.id} levelId={level.id} dark={onDark} />
    const stand = stands.get(p.id), covered = coveredOpening(level, p)
    if (stand) return <Thing key={p.id} {...view} stand={stand} track={tracks.get(p.id)} />
    if (covered) return covered.opening.kind !== 'garage' && <Blinds key={p.id} {...view} at={covered} level={level} />
    if (p.kind === 'valve') return <ValveView key={p.id} {...view} x={pose.x} z={pose.y} rot={pose.rot} />
    if (p.kind === 'lock') return <LockView key={p.id} {...view} x={pose.x} z={pose.y} rot={pose.rot} />
    return (
      <mesh
        key={p.id} geometry={deviceModel(p.kind, p.anchor.type === 'point' ? footOf(level, p.kind, pose) : pose.height, key || p.anchor.type === 'wall' ? p.anchor.type : undefined)} material={(key ? yardMats : mats).solid} position={[pose.x, pose.height, pose.y]} rotation-y={-rad(looksTo(level, p, pose))}
        userData={{ pick: { type: 'placement', id: p.id }, levelId: level.id, out: !!key }}
        ref={(o) => {
          if (!o) return
          rt.objects.set('p:' + p.id, o)
          rt.pickables.add(o)
          return () => {
            rt.objects.delete('p:' + p.id)
            rt.pickables.delete(o)
          }
        }}
      />
    )
  })
  const leafViews = (out: boolean) => structure.leaves.map((leaf, i) => leaf.out === out && (
    <group key={leaf.openingId + i} position={[leaf.x, 0, leaf.z]} rotation-y={leaf.ry + leaf.rest} ref={(o) => void (leafRefs.current[i] = o)}>
      <mesh geometry={leaf.solid} material={out ? yardMats.solid : mats.wall} customDepthMaterial={out ? yardMats.depth : mats.depthCut} castShadow userData={{ ...(out ? fence : opening), leaf }} ref={pickable} />
      {leaf.glass && <mesh geometry={leaf.glass} material={mats.wallGlass} renderOrder={2} userData={{ ...opening, leaf }} ref={pickable} />}
    </group>
  ))
  return (
    <>
    <group ref={group} dispose={null}>
      <mesh geometry={structure.walls} material={mats.wall} customDepthMaterial={mats.depthCut} castShadow receiveShadow userData={{ cut: true, levelId: level.id }} ref={pickable} />
      <mesh ref={core} geometry={structure.walls} material={mats.core} visible={false} />
      {structure.fixed && <mesh geometry={structure.fixed} material={mats.wall} customDepthMaterial={mats.depthCut} castShadow receiveShadow userData={opening} ref={pickable} />}
      {structure.glass && <mesh geometry={structure.glass} material={mats.wallGlass} renderOrder={2} userData={opening} ref={pickable} />}
      {leafViews(false)}
      {structure.panes.map((p, i) => <mesh key={i} geometry={p.geometry} material={paneMats[i]} renderOrder={3} />)}
      {structure.floors.map(({ c, geometry }) => (
        <group key={c.id}>
          <mesh geometry={geometry} material={mats.floor(c.label?.type)} receiveShadow />
          <mesh
            geometry={geometry} position-y={0.012} renderOrder={1} visible={false}
            ref={(o) => {
              if (!o) return
              overlayRefs.current.set(c.id, o as never)
              return () => void overlayRefs.current.delete(c.id)
            }}
          >
            <meshBasicMaterial transparent opacity={0} depthWrite={false} />
          </mesh>
          <mesh
            geometry={geometry} position-y={0.018} renderOrder={1} visible={false}
            ref={(o) => {
              if (!o) return
              hatchRefs.current.set(c.id, o as never)
              return () => void hatchRefs.current.delete(c.id)
            }}
          >
            <meshBasicMaterial map={hatch()} color={0x968c85} transparent opacity={0} depthWrite={false} />
          </mesh>
        </group>
      ))}
      {sectorViews(false)}
      {itemViews(false)}
      {deviceViews('')}
      <group ref={face}>{deviceViews('face:')}</group>
    </group>
    <group ref={yard} dispose={null}>
      {[structure.fence, structure.gates].map((g, i) => g && <mesh key={i} geometry={g} material={yardMats.solid} customDepthMaterial={yardMats.depth} castShadow receiveShadow userData={fence} ref={pickable} />)}
      {leafViews(true)}
      {itemViews(true)}
      {deviceViews('yard:')}
    </group>
    {/* What an outdoor camera sees is the ground, however high its wall is lifted. */}
    <group dispose={null}>{sectorViews(true)}</group>
    </>
  )
}
