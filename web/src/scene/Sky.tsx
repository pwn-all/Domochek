// Sun or moon, sky light and the shadow the house casts on its ground: there is no backdrop, the house stands on the interface itself.
import { useFrame } from '@react-three/fiber'
import { useEffect, useMemo, useRef } from 'react'
import * as THREE from 'three'
import { reducedMotion, useRedraw, type Runtime } from './runtime'
import { skyAt } from './sun'
import { lotGeometry } from './Yard'
import type { Lot } from './yard'

export function Sky({ sun: goal, northDeg, clouds, center, radius, lot, grounded, dark, rt }: {
  sun: { azimuth: number; altitude: number }; northDeg: number; clouds: number; center: THREE.Vector3; radius: number; /** The yard, which ends the shadow. */ lot: Lot | null; grounded: boolean; dark: boolean; rt: Runtime
}) {
  const invalidate = useRedraw()
  const sun = useRef<THREE.DirectionalLight>(null)
  const hemi = useRef<THREE.HemisphereLight>(null)
  const shadow = useRef<THREE.ShadowMaterial>(null)
  const now = useRef<{ dir: THREE.Vector3; night: number; shade: number; azimuth: number; altitude: number } | null>(null)
  const ground = useMemo(() => (lot ? lotGeometry(lot) : new THREE.CircleGeometry(Math.max(45, radius * 5), 64).rotateX(-Math.PI / 2).translate(center.x, 0, center.z)), [lot, radius, center])
  useEffect(() => () => ground.dispose(), [ground])
  useEffect(() => invalidate())
  useEffect(() => {
    const cam = sun.current!.shadow.camera, r = radius * 1.25
    Object.assign(cam, { left: -r, right: r, top: r, bottom: -r, near: 1, far: 200 })
    cam.updateProjectionMatrix()
  }, [radius])

  useFrame((_, delta) => {
    const light = sun.current!, sky2 = hemi.current!, first = !now.current, dt = Math.min(delta, 0.05)
    // The sun travels: from day to night it sinks through the golden hour, and the other way it rises.
    const cur = (now.current ??= { dir: new THREE.Vector3(), night: 0, shade: 0, ...goal })
    const left = goal.altitude - cur.altitude, turn = ((goal.azimuth - cur.azimuth + 540) % 360) - 180, there = Math.abs(left) + Math.abs(turn) < 0.05
    const go = there || first || reducedMotion() ? 1 : 1 - Math.exp(-1.9 * dt)
    cur.altitude += left * go
    cur.azimuth += turn * go
    const sky = skyAt(cur, northDeg, dark, clouds), target = new THREE.Vector3(...sky.dir)
    if (first) Object.assign(cur, { dir: target.clone(), night: sky.night, shade: sky.shade })
    const k = first || reducedMotion() ? 1 : 1 - Math.exp(-5 * dt)
    const far = Math.abs(light.intensity - sky.intensity) + Math.abs(sky2.intensity - sky.hemi) + cur.dir.distanceTo(target) + Math.abs(cur.night - sky.night) + Math.abs(cur.shade - sky.shade)
    const done = there && far < 0.004
    const t = done ? 1 : k
    light.intensity += (sky.intensity - light.intensity) * t
    light.color.lerp(sky.color, t)
    sky2.intensity += (sky.hemi - sky2.intensity) * t
    sky2.color.lerp(sky.hemiSky, t)
    sky2.groundColor.lerp(sky.hemiGround, t)
    cur.night += (sky.night - cur.night) * t
    rt.night = cur.night
    cur.shade += (sky.shade - cur.shade) * t
    shadow.current!.opacity = (dark ? 0.42 : 0.2) * cur.shade
    // While the light is off (between sun and moon) its direction can jump unseen.
    if (light.intensity < 0.02) cur.dir.copy(target)
    else cur.dir.lerp(target, t).normalize()
    rt.sun.altitude = cur.altitude
    rt.sun.dir.copy(cur.dir)
    light.position.copy(center).addScaledVector(cur.dir, 90)
    light.target.position.copy(center)
    light.target.updateMatrixWorld()
    if (!done) invalidate()
  })

  return (
    <>
      <hemisphereLight ref={hemi} intensity={0} />
      <directionalLight ref={sun} intensity={0} castShadow shadow-radius={5} shadow-mapSize={[2048, 2048]} shadow-bias={-0.0004} shadow-normalBias={0.04} />
      <mesh geometry={ground} receiveShadow renderOrder={-1} visible={grounded}>
        <shadowMaterial ref={shadow} color={dark ? 0x000000 : 0x3a2f28} depthWrite={false} side={THREE.DoubleSide} />
      </mesh>
    </>
  )
}
