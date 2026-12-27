// Roofs with the panels lying on them: they settle at the end of the build-up and lift away when a level is opened.
import { useFrame } from '@react-three/fiber'
import { useEffect, useMemo, useRef } from 'react'
import type * as THREE from 'three'
import { placementPose, rad } from '../lib/geometry'
import type { DeviceKind, Home } from '../lib/types'
import { deviceModel } from './devices'
import { ItemView } from './LevelView'
import { partMaterials, type Fx } from './materials'
import { itemPose } from './pose'
import { arrayOf, roofGeometry, roofOf, type Roof } from './roof'
import { phase, Spring, useRedraw, type Runtime } from './runtime'

function RoofView({ home, roof, index, roofList, shown, lift, rt, onDark }: {
  /** How far it hangs above its walls while the floors are lifted apart. */ lift: number
  home: Home; roof: Roof; index: number; roofList: Roof[]; shown: boolean; rt: Runtime; onDark: boolean
}) {
  const invalidate = useRedraw()
  const fx = useMemo<Fx>(() => ({ uCut: { value: 0 }, uFade: { value: 0 }, uSnow: rt.snow }), [rt])
  const mats = useMemo(() => partMaterials(fx), [fx])
  useEffect(() => () => mats.dispose(), [mats])
  const shapeKey = JSON.stringify([roof.shape, roof.base, roof.item?.kind])
  const geometry = useMemo(() => roofGeometry(roof), [shapeKey])
  useEffect(() => () => geometry.dispose(), [geometry])
  const group = useRef<THREE.Group>(null)
  const fade = useRef(new Spring(shown ? 1 : 0)), high = useRef(new Spring(lift))
  const key = 'roof:' + index
  useEffect(() => () => void rt.levels.delete(key), [rt, key])
  useEffect(() => invalidate())
  // Dragged with its gazebo until the plan has caught up.
  const body = useRef<THREE.Mesh>(null), own = roof.item?.id
  useEffect(() => void body.current?.position.set(0, 0, 0), [shapeKey])
  useFrame((_, delta) => {
    const dt = Math.min(delta, 0.05), rising = high.current.step(lift, dt, 6), moving = fade.current.step(shown ? 1 : 0, dt, 7) || rising
    const settle = phase(rt.intro, 0.5, 1)
    fx.uFade.value = fade.current.v * phase(rt.intro, 0.5, 0.75)
    // Leaving, it lifts off; arriving for the first time, it comes down onto the walls.
    group.current!.position.y = high.current.v + (1 - fade.current.v) * 2.4 + (1 - settle) * 1.8
    group.current!.visible = fx.uFade.value > 0.004
    rt.levels.set(key, { y: group.current!.position.y, fade: fx.uFade.value, top: 0 })
    if (moving) invalidate()
  })
  return (
    <group ref={group} dispose={null}>
      <mesh
        geometry={geometry} material={mats.solid} customDepthMaterial={mats.depth} castShadow receiveShadow userData={{ roof: index, ...(own && { pick: { type: 'item', id: own }, levelId: home.levels[roof.level]!.id }) }}
        ref={(o) => {
          body.current = o
          if (!o) return
          rt.pickables.add(o)
          if (own) rt.objects.set('r:' + own, o)
          return () => {
            rt.pickables.delete(o)
            rt.objects.delete('r:' + own)
          }
        }}
      />
      {home.levels.flatMap((level) => level.items.map((item) => {
        const pose = itemPose(item, roofList)
        return pose.roof === roof && (
          <ItemView key={item.id} item={item} pose={pose} mats={mats} rt={rt} on={key} levelId={level.id} roof={index} dark={onDark} />
        )
      }))}
      {home.levels.flatMap((level, i) => level.placements.map((p) => {
        const pose = roofOf(p, i, roofList) === index ? placementPose(level, p) : null, panels = pose && arrayOf(level, i, p, roofList, home.northDeg)
        if (panels) return <ItemView key={p.id} device item={panels} pose={itemPose(panels, [roof])} mats={mats} rt={rt} on={key} levelId={level.id} roof={index} dark={onDark} />
        return pose && (
          <mesh
            key={p.id} geometry={deviceModel(p.kind, 0)} material={mats.solid} position={[pose.x, level.elevation + pose.height, pose.y]} rotation-y={-rad(pose.rot)}
            userData={{ pick: { type: 'placement', id: p.id }, levelId: level.id, roof: index }}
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
      }))}
    </group>
  )
}

/** There is something of these kinds on this roof. */
export const carries = (home: Home, list: Roof[], i: number, kinds: readonly DeviceKind[]) =>
  home.levels.some((l, k) => (kinds.includes('solar') && l.items.some((x) => itemPose(x, list).roof === list[i])) || l.placements.some((p) => kinds.includes(p.kind) && roofOf(p, k, list) === i))

/** `open` is the index of the level being looked into, -1 for the whole house. */
export function Roofs({ home, roofList, open, exploded, lift, kinds, rt, onDark }: {
  /** How far the roof over a level goes up while the floors are lifted apart. */ lift: (level: number) => number
  /** Roofs with these on them belong to the picture then. */ kinds: readonly DeviceKind[]
  home: Home; roofList: Roof[]; open: number; exploded: boolean; rt: Runtime; onDark: boolean
}) {
  return roofList.map((roof, i) => (
    <RoofView key={i} home={home} roof={roof} index={i} roofList={roofList} rt={rt} onDark={onDark} lift={exploded && !roof.item ? lift(roof.level) : 0} shown={roof.item ? open < 0 && (!exploded || home.levels[roof.level] === home.levels.find((l) => l.elevation >= 0)) : open < 0 ? !exploded || carries(home, roofList, i, kinds) : open > roof.level} />
  ))
}
