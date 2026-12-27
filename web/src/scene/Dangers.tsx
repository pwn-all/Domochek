// What a sensor warns about, drawn where it happens: water spreads over the floor, smoke, gas and stale air drift through the room.
import { useFrame, useThree } from '@react-three/fiber'
import { useEffect, useMemo, useRef } from 'react'
import * as THREE from 'three'
import { base, co2Of, dangerOf, type Danger as What } from '../lib/device-ui'
import type { Floor } from '../lib/geometry'
import type { Device, Home, Id, Pt } from '../lib/types'
import { Mesher } from './geo'
import { spotOf, type Roof } from './roof'
import { onward, reducedMotion, Spring, type Runtime, type Spot } from './runtime'
import { contoursOf, roomOf } from './scales'

const LOOK: Record<What, { color: number; onDark?: number; density: number; /** How far it comes in waves from the sensor, 0…1. */ waves: number }> = {
  leak: { color: 0x2f8db0, density: 0.86, waves: 1 },
  gas_leak: { color: 0xe3a01c, density: 0.5, waves: 0.75 },
  smoke: { color: 0x4f4742, onDark: 0xa99f98, density: 0.62, waves: 0.25 },
  co2: { color: 0x8b6fa6, onDark: 0xa58cc0, density: 0.42, waves: 0 },
}
const FLOOR = 0.035, HAZE = [0.25, 0.45, 0.65, 0.85, 1.05, 1.25], WHITE = new THREE.Color(1, 1, 1)

export const NOISE = `float hash(vec2 p) { p = fract(p * vec2(123.34, 456.21)); p += dot(p, p + 45.32); return fract(p.x * p.y); }
float noise(vec2 p) { vec2 i = floor(p), f = fract(p); f = f * f * (3.0 - 2.0 * f); return mix(mix(hash(i), hash(i + vec2(1, 0)), f.x), mix(hash(i + vec2(0, 1)), hash(i + vec2(1, 1)), f.x), f.y); }
float fbm(vec2 p) { return 0.55 * noise(p) + 0.3 * noise(p * 2.1 + 7.0) + 0.15 * noise(p * 4.3 + 19.0); }
`

const vertexShader = `varying vec2 vAt; varying float vH;
void main() { vAt = position.xz; vH = position.y; gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0); }`
const head = `varying vec2 vAt; varying float vH;
uniform vec2 uFrom; uniform vec3 uColor; uniform float uTime, uShow, uFade, uReach, uDensity, uWaves;
${NOISE}`
const WATER = head + `void main() {
  float d = distance(vAt, uFrom), edge = min(uReach, 2.6) * uShow * (0.6 + 0.8 * fbm(vAt * 1.2));
  float wet = smoothstep(edge, edge - 0.16, d);
  if (wet < 0.01) discard;
  float rings = sin(d * 10.0 - uTime * 4.0) * exp(-d * 0.7), chop = fbm(vAt * 2.6 + vec2(uTime * 0.32, -uTime * 0.21)) - 0.5;
  float rim = wet * (1.0 - smoothstep(0.0, 0.3, edge - d));
  gl_FragColor = vec4(mix(uColor, vec3(1.0), clamp(rings * 0.34 + chop * 0.75 + rim * 0.4, 0.0, 0.85)), wet * uDensity * uFade);
  #include <colorspace_fragment>
}`
const AIR = head + `void main() {
  float d = distance(vAt, uFrom), front = uReach * uShow;
  float near = smoothstep(front + 0.01, front - 1.4, d - 0.2);
  float n = fbm(vAt * 1.05 + vec2(uTime * 0.13, -uTime * 0.1) + vH * 2.3);
  float swell = mix(1.0, 0.35 + 0.65 * (0.5 + 0.5 * sin(d * 2.6 - uTime * 2.2 + n * 5.0)), uWaves);
  gl_FragColor = vec4(uColor, near * smoothstep(0.26, 0.72, n) * swell * (1.15 - vH * 0.55) * uDensity * uFade * uShow);
  #include <colorspace_fragment>
}`

/** Flat layers of the room's shape. From above they read as something that fills it. */
function layers({ polygon, holes }: Floor, heights: number[]) {
  const m = new Mesher()
  for (const h of heights) m.cap(polygon, h, true, WHITE, 0, holes)
  return m.build()
}

interface Place { id: Id; spot: Spot; floor: Floor; height: number }

export function Dangers({ home, devices, roofList, closed, dark, rt }: { home: Home; devices: Record<Id, Device>; roofList: Roof[]; closed: boolean; dark: boolean; rt: Runtime }) {
  const places = useMemo(() => home.levels.flatMap((level, index) => level.placements.flatMap((p): (Place & { deviceId: Id })[] => {
    const spot = p.deviceId ? spotOf(level, index, p, roofList) : null
    if (!spot) return []
    const room = roomOf(level, contoursOf(level), p), inside = contoursOf(level).find((c) => c.id === room)
    // Outside there are no walls to stop at: a patch round the sensor.
    const floor = inside ?? { polygon: Array.from({ length: 28 }, (_, i) => ({ x: spot.x + 1.8 * Math.cos((i / 14) * Math.PI), y: spot.z + 1.8 * Math.sin((i / 14) * Math.PI) })), holes: [] }
    return [{ id: p.id, deviceId: p.deviceId!, spot, floor, height: level.height }]
  })), [home, roofList])
  return places.map(({ deviceId, ...place }) => {
    const d = devices[deviceId]
    // Only what can raise an alarm costs anything.
    return d?.capabilities.some((c) => base(c.id) in LOOK) && <Danger key={place.id} {...place} what={dangerOf(d)} strong={Math.min(1, (co2Of(d) ?? 2000) / 2000)} closed={closed} dark={dark} rt={rt} />
  })
}

function Danger({ spot, floor, height, what, strong, closed, dark, rt }: Place & { what: What | null; /** How bad the air is, 0…1. */ strong: number; closed: boolean; dark: boolean; rt: Runtime }) {
  const invalidate = useThree((s) => s.invalidate)
  const group = useRef<THREE.Group>(null), glow = useRef<THREE.Mesh<THREE.BufferGeometry, THREE.MeshBasicMaterial>>(null)
  const show = useRef(new Spring(0)), last = useRef(what)
  // It fades out as what it was.
  if (what) last.current = what
  const kind = last.current, shape = JSON.stringify([floor.polygon, floor.holes])
  const parts = useMemo(() => {
    if (!kind) return null
    const { color, onDark, density, waves } = LOOK[kind], [polygon, holes] = JSON.parse(shape) as [Pt[], Pt[][]]
    const geometry = layers({ polygon, holes }, kind === 'leak' ? [FLOOR] : HAZE)
    const material = new THREE.ShaderMaterial({
      vertexShader, fragmentShader: kind === 'leak' ? WATER : AIR, transparent: true, depthWrite: false, side: THREE.DoubleSide,
      uniforms: {
        uFrom: { value: new THREE.Vector2(spot.x, spot.z) }, uColor: { value: new THREE.Color(dark ? (onDark ?? color) : color) }, uTime: { value: 0 }, uShow: { value: 0 }, uFade: { value: 0 },
        uReach: { value: Math.max(...polygon.map((p) => Math.hypot(p.x - spot.x, p.y - spot.z))) + 1.6 }, uDensity: { value: density }, uWaves: { value: waves },
      },
    })
    const box = new Mesher()
    box.cap(polygon, height, true, WHITE, 0, holes)
    box.sides(polygon, 0, height, () => WHITE)
    for (const h of holes) box.sides(h, 0, height, () => WHITE, 0, true)
    return { geometry, material, box: box.build(), color, density }
  }, [kind, shape, spot.x, spot.z, height, dark])
  useEffect(() => () => (parts?.geometry.dispose(), parts?.material.dispose(), parts?.box.dispose()), [parts])
  useEffect(() => invalidate())

  useFrame((_, delta) => {
    if (!parts || !group.current) return
    const dt = Math.min(delta, 0.05), s = show.current
    // Water and gas take a moment to spread and are gone sooner.
    const moving = s.step(what ? 1 : 0, dt, what ? 0.9 : 4)
    const level = rt.levels.get(spot.levelId.replace(/^face:/, '')), u = parts.material.uniforms
    group.current.visible = s.v > 0.004 && (level?.fade ?? 0) > 0.004
    if (!group.current.visible) return void (s.v !== (what ? 1 : 0) && invalidate())
    group.current.position.y = level!.y
    if (!reducedMotion()) u.uTime!.value = onward(u.uTime!.value, dt)
    u.uShow!.value = s.v
    u.uFade!.value = level!.fade
    u.uDensity!.value = parts.density * (kind === 'co2' ? strong : 1)
    // With the house closed the room itself lights up through the walls.
    const m = glow.current!
    m.visible = closed
    m.material.opacity = s.v * level!.fade * (0.24 + (reducedMotion() ? 0 : 0.12 * Math.sin(u.uTime!.value * 3.2)))
    if (moving) invalidate()
    else if (!reducedMotion()) rt.wake()
  })
  return parts && (
    <group ref={group} visible={false} dispose={null}>
      <mesh geometry={parts.geometry} material={parts.material} renderOrder={4} />
      <mesh ref={glow} geometry={parts.box} renderOrder={5} visible={false}><meshBasicMaterial color={parts.color} transparent opacity={0} depthTest={false} depthWrite={false} /></mesh>
    </group>
  )
}
