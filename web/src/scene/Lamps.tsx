// Lights that are on: a glow at the lamp, a warm pool on the floor, and real light from the few brightest.
import { useFrame } from '@react-three/fiber'
import { useEffect, useMemo, useRef } from 'react'
import * as THREE from 'three'
import type { Device, Home, Id } from '../lib/types'
import { coverOf, spotOf, type Roof } from './roof'
import { hung, Spring, unhung, useRedraw, type Runtime } from './runtime'
import { contoursOf, lampState, roomOf } from './scales'
import { radial } from './textures'

// Every real light is paid for by every lit surface on a phone's GPU.
// shortcut: real lights cast no shadows, so they shine through walls within their short reach; give them shadow maps if that reads wrong.
const REAL_LIGHTS = 4
const pool = new THREE.CircleGeometry(1, 24).rotateX(-Math.PI / 2)

export function Lamps({ home, devices, roofList, closed, rt }: { home: Home; devices: Record<Id, Device>; roofList: Roof[]; /** Nothing is cut open or lifted off. */ closed: boolean; rt: Runtime }) {
  const invalidate = useRedraw()
  const lamps = useMemo(() => home.levels.flatMap((level, index) => {
    const covered = coverOf(home, index, roofList)
    return level.placements.flatMap((p) => {
      const spot = p.kind === 'light' ? spotOf(level, index, p, roofList) : null, room = spot && roomOf(level, contoursOf(level), p)
      return spot ? [{ ...spot, id: p.id, deviceId: p.deviceId, room, indoors: !!room && covered({ x: spot.x, y: spot.z }) }] : []
    })
  }), [home, roofList])
  const glow = useMemo(() => radial(), [])
  const springs = useRef(new Map<Id, Spring>())
  const slots = useRef<(Id | null)[]>(Array(REAL_LIGHTS).fill(null))
  const sprites = useRef(new Map<Id, THREE.Sprite>())
  const pools = useRef(new Map<Id, THREE.Mesh<THREE.BufferGeometry, THREE.MeshBasicMaterial>>())
  const lights = useRef<(THREE.PointLight | null)[]>([])
  useEffect(() => invalidate())

  useFrame((_, delta) => {
    const dt = Math.min(delta, 0.05)
    let moving = false
    rt.roomLight.clear()
    const live = new Map<Id, { v: number; color: THREE.Color; x: number; y: number; z: number }>()
    for (const lamp of lamps) {
      const want = lampState(lamp.deviceId ? devices[lamp.deviceId] : undefined)
      let spring = springs.current.get(lamp.id)
      if (!spring) springs.current.set(lamp.id, (spring = new Spring(0)))
      if (spring.step(want.level, dt, 5)) moving = true
      const level = rt.levels.get(lamp.levelId), v = spring.v * (level?.fade ?? 0), y = (level?.y ?? 0) + hung(lamp.h, lamp.wall, level)
      if (lamp.room) rt.roomLight.set(lamp.room, (rt.roomLight.get(lamp.room) ?? 0) + spring.v)
      const sprite = sprites.current.get(lamp.id), floor = pools.current.get(lamp.id)
      if (sprite) {
        sprite.visible = v > 0.01 && !unhung(rt, lamp)
        sprite.position.set(lamp.x, y - 0.05, lamp.z)
        sprite.scale.setScalar(0.5 + 0.5 * v)
        sprite.material.opacity = v * (0.45 + 0.5 * rt.night)
        if (want.level) sprite.material.color.copy(want.color)
      }
      if (floor) {
        // Below a lamp on a roof or on the wall of an upper floor there is only air.
        floor.visible = v > 0.01 && !lamp.levelId.startsWith('roof:') && !(lamp.levelId.startsWith('face:') && (level?.y ?? 0) > 0.1)
        floor.position.set(lamp.x, (level?.y ?? 0) + 0.045, lamp.z)
        floor.scale.setScalar(1.5 + lamp.h * 0.7)
        floor.material.opacity = v * (0.1 + 0.3 * rt.night)
        if (want.level) floor.material.color.copy(want.color)
      }
      // Behind closed walls only the windows glow: a real light would shine through onto the edge of the roof, and those there are belong to the lamps outside.
      if (v > 0.01 && !(closed && lamp.indoors)) live.set(lamp.id, { v, color: sprite?.material.color ?? want.color, x: lamp.x, y, z: lamp.z })
    }
    // A lamp keeps its real light while it is on, so lights do not hop between lamps.
    slots.current = slots.current.map((id) => (id && live.has(id) ? id : null))
    for (const id of live.keys()) {
      const free = slots.current.indexOf(null)
      if (free < 0) break
      if (!slots.current.includes(id)) slots.current[free] = id
    }
    slots.current.forEach((id, i) => {
      const light = lights.current[i], lamp = id ? live.get(id) : undefined
      if (!light) return
      light.intensity = lamp ? lamp.v * (1.4 + 5 * rt.night) : 0
      if (lamp) {
        light.position.set(lamp.x, lamp.y - 0.2, lamp.z)
        light.color.copy(lamp.color)
      }
    })
    if (moving) invalidate()
  })

  return (
    <>
      {Array.from({ length: REAL_LIGHTS }, (_, i) => <pointLight key={i} ref={(o) => void (lights.current[i] = o)} intensity={0} distance={7.5} decay={1.6} />)}
      {lamps.map((lamp) => (
        <group key={lamp.id}>
          <sprite
            visible={false} renderOrder={5}
            ref={(o) => {
              if (!o) return
              sprites.current.set(lamp.id, o)
              return () => void sprites.current.delete(lamp.id)
            }}
          >
            <spriteMaterial map={glow} transparent opacity={0} blending={THREE.AdditiveBlending} depthWrite={false} />
          </sprite>
          <mesh
            geometry={pool} visible={false} renderOrder={2}
            ref={(o) => {
              if (!o) return
              pools.current.set(lamp.id, o as never)
              return () => void pools.current.delete(lamp.id)
            }}
          >
            <meshBasicMaterial map={glow} transparent opacity={0} blending={THREE.AdditiveBlending} depthWrite={false} />
          </mesh>
        </group>
      ))}
    </>
  )
}
