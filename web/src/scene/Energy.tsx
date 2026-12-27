// Power on the move: streams from the panels to the house, the battery and the car, panels that shimmer while they deliver, and the car at its charger.
import { useFrame, useThree } from '@react-three/fiber'
import { useEffect, useMemo, useRef } from 'react'
import * as THREE from 'three'
import { rad } from '../lib/geometry'
import type { Device, Home, Id } from '../lib/types'
import type { SceneMode } from './api'
import { CAR, parked, streams, wayOf, type EnergyNode, type Parked, type Stream } from './energy'
import { itemModel } from './furniture'
import { partMaterials, type Fx } from './materials'
import type { Roof } from './roof'
import { hung, reducedMotion, Spring, type Runtime, type Spot } from './runtime'
import type { FlowKind } from './scales'

/** Light page, dark page. The grid is blue: the charts' orange would drown in floors tinted by their use. */
const TONE: Record<FlowKind, [number, number]> = { solar: [0xf0a000, 0xffbe3d], battery: [0x00968a, 0x2cc9b8], meter: [0x3f6fd8, 0x86aaff], ev_charger: [0x3f6fd8, 0x86aaff] }
const toneOf = (kind: FlowKind, dark: boolean) => TONE[kind][dark ? 1 : 0]
const QUAD = new THREE.PlaneGeometry(2, 2)

const TUBE_VERTEX = `varying float vAlong; uniform float uLength, uPhase, uGrow;
void main() {
  vAlong = uv.x;
  // Each pulse swells the line as it passes.
  float s = fract(uv.x * uLength / 1.8 - uPhase);
  gl_Position = projectionMatrix * modelViewMatrix * vec4(position + normal * (uGrow + 0.06 * pow(s, 9.0) * smoothstep(1.0, 0.97, s)), 1.0);
}`
const TUBE_FRAGMENT = `varying float vAlong; uniform float uLength, uPhase, uAlpha, uGrow; uniform vec3 uColor;
void main() {
  float s = fract(vAlong * uLength / 1.8 - uPhase), pulse = pow(s, 3.0) * smoothstep(1.0, 0.97, s);
  float ends = smoothstep(0.0, 0.03, vAlong) * smoothstep(1.0, 0.97, vAlong);
  gl_FragColor = vec4(mix(uColor, vec3(1.0, 0.98, 0.9), 0.6 * pow(s, 14.0)), uAlpha * ends * (uGrow > 0.0 ? 0.05 + 0.24 * pulse : 0.3 + 0.7 * pulse));
  #include <colorspace_fragment>
}`
const PLANE_VERTEX = 'varying vec2 vAt; void main() { vAt = position.xy; gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0); }'
const SHEEN_FRAGMENT = `varying vec2 vAt; uniform float uPhase, uAlpha; uniform vec3 uColor; uniform vec2 uCells;
void main() {
  // Light runs up the panels and wakes the cells it passes.
  vec2 cell = abs(fract((vAt * 0.5 + 0.5) * uCells) - 0.5); float line = smoothstep(0.4, 0.5, max(cell.x, cell.y));
  float s = fract(0.45 * vAt.y - 0.14 * vAt.x - uPhase), wave = pow(s, 3.5) * smoothstep(1.0, 0.9, s);
  gl_FragColor = vec4(mix(uColor, vec3(1.0, 0.97, 0.85), wave * 0.5), uAlpha * (0.16 + 0.72 * wave + line * (0.3 + 0.4 * wave)));
  #include <colorspace_fragment>
}`
const RING_FRAGMENT = `varying vec2 vAt; uniform float uPhase, uAlpha; uniform vec3 uColor; uniform vec2 uHalf;
void main() {
  // A light runs round the car, over a glow that breathes. In 20 seconds both make whole turns, as does the cable: there the clock begins anew.
  vec2 p = vAt * (uHalf + 0.7), q = abs(p) - uHalf + 0.5; float r = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - 0.5 - 0.25;
  float turn = fract(atan(p.y / uHalf.y, p.x / uHalf.x) / 6.2832 - uPhase * 0.35), run = pow(turn, 4.0) * smoothstep(1.0, 0.97, turn);
  float line = smoothstep(0.07, 0.02, abs(r)), glow = exp(-abs(r) * 5.0) * (0.24 + 0.1 * sin(uPhase * 2.827433));
  gl_FragColor = vec4(mix(uColor, vec3(1.0, 0.98, 0.9), run * line * 0.5), uAlpha * smoothstep(0.43, 0.2, r) * max(line * (0.3 + 0.7 * run), glow + 0.4 * run * exp(-abs(r) * 7.0)));
  #include <colorspace_fragment>
}`

const plane = (fragmentShader: string, more: Record<string, THREE.IUniform>) => new THREE.ShaderMaterial({ vertexShader: PLANE_VERTEX, fragmentShader, transparent: true, depthWrite: false, uniforms: { uPhase: { value: 0 }, uAlpha: { value: 0 }, uColor: { value: new THREE.Color() }, ...more } })
const at = (rt: Runtime, s: Spot) => new THREE.Vector3(s.x, (rt.levels.get(s.levelId)?.y ?? 0) + hung(s.h, s.wall, rt.levels.get(s.levelId)), s.z)
const seen = (rt: Runtime, s: Spot) => rt.levels.get(s.levelId)?.fade ?? 0

/** Straight runs with rounded corners. */
function bent(pts: THREE.Vector3[]): THREE.Curve<THREE.Vector3> {
  const line = new THREE.CurvePath<THREE.Vector3>(), ways = pts.filter((p, i) => !i || p.distanceTo(pts[i - 1]!) > 0.02)
  let from = ways[0]!
  for (let i = 1; i < ways.length - 1; i++) {
    const p = ways[i]!, near = (q: THREE.Vector3) => p.clone().lerp(q, Math.min(0.45, 0.22 / p.distanceTo(q))), a = near(ways[i - 1]!), b = near(ways[i + 1]!)
    line.add(new THREE.LineCurve3(from, a))
    line.add(new THREE.QuadraticBezierCurve3(a, p, b))
    from = b
  }
  line.add(new THREE.LineCurve3(from, ways.at(-1)!))
  return line
}

/** A line with pulses running from one end to the other: a thin core inside a glow. `run` gives how strongly it shows and how far its pulses have come. */
function Pulses({ color, radius, path, run, rt, order }: { color: number; radius: number; path: () => { pts: THREE.Vector3[]; curve: (pts: THREE.Vector3[]) => THREE.Curve<THREE.Vector3> }; run: () => { on: boolean; fade: number; phase: number }; rt: Runtime; order: number }) {
  const invalidate = useThree((s) => s.invalidate)
  const show = useRef(new Spring(0)), drawn = useRef(''), tube = useRef<THREE.BufferGeometry>(null), core = useRef<THREE.Mesh>(null), glow = useRef<THREE.Mesh>(null)
  const mats = useMemo(() => [0, radius * 2.6].map((grow) => new THREE.ShaderMaterial({ vertexShader: TUBE_VERTEX, fragmentShader: TUBE_FRAGMENT, transparent: true, depthWrite: false, uniforms: { uPhase: { value: 0 }, uLength: { value: 1 }, uGrow: { value: grow }, uAlpha: { value: 0 }, uColor: { value: new THREE.Color() } } })), [radius])
  useEffect(() => () => mats.forEach((m) => m.dispose()), [mats])
  useEffect(() => () => tube.current?.dispose(), [])
  useEffect(() => invalidate())
  useFrame((_, delta) => {
    const dt = Math.min(delta, 0.05), { on, fade, phase } = run()
    if (show.current.step(on ? 1 : 0, dt, 4)) invalidate()
    const alpha = show.current.v * fade
    core.current!.visible = glow.current!.visible = alpha > 0.01
    if (alpha <= 0.01) return
    const { pts, curve } = path(), key = pts.map((p) => p.toArray().map((v) => v.toFixed(2)).join()).join()
    if (drawn.current !== key) {
      const line = curve(pts), length = line.getLength()
      tube.current?.dispose()
      core.current!.geometry = glow.current!.geometry = tube.current = new THREE.TubeGeometry(line, Math.min(400, Math.max(40, Math.ceil(length / 0.08))), radius, 6)
      mats.forEach((m) => (m.uniforms.uLength!.value = length))
      drawn.current = key
    }
    for (const m of mats) {
      m.uniforms.uPhase!.value = phase
      m.uniforms.uAlpha!.value = alpha
      m.uniforms.uColor!.value.set(color)
    }
    if (!reducedMotion()) rt.wake()
  })
  return <><mesh ref={glow} material={mats[1]} renderOrder={order} frustumCulled={false} /><mesh ref={core} material={mats[0]} renderOrder={order + 1} frustumCulled={false} /></>
}

const pace = (w: number) => 0.35 + Math.min(0.9, w / 4000)

/** The light on working panels; a child of theirs, so it moves with them. */
export function Sheen({ id, w, d, h, on, dark, rt }: { id: Id; w: number; d: number; h: number; on: string; dark: boolean; rt: Runtime }) {
  const mesh = useRef<THREE.Mesh>(null), show = useRef(new Spring(0)), invalidate = useThree((s) => s.invalidate)
  const mat = useMemo(() => plane(SHEEN_FRAGMENT, { uCells: { value: new THREE.Vector2(Math.max(1, Math.round(w / 1.13)) * 3, Math.max(1, Math.round(d / 1.75)) * 5) } }), [w, d])
  useEffect(() => () => mat.dispose(), [mat])
  useFrame((_, delta) => {
    const dt = Math.min(delta, 0.05), share = rt.sunshine.get(id) ?? 0, u = mat.uniforms
    if (show.current.step(share, dt, 3)) invalidate()
    u.uAlpha!.value = show.current.v * (rt.levels.get(on)?.fade ?? 0)
    mesh.current!.visible = u.uAlpha!.value > 0.01
    if (!mesh.current!.visible) return
    u.uColor!.value.set(toneOf('solar', dark))
    if (!reducedMotion()) (u.uPhase!.value = (u.uPhase!.value + dt * 0.32) % 1), rt.wake()
  })
  return <mesh ref={mesh} geometry={QUAD} material={mat} scale={[w / 2 - 0.03, d / 2 - 0.03, 1]} rotation-x={-Math.PI / 2} position-y={h + 0.012} renderOrder={3} />
}

/** The car comes when it starts to charge and leaves afterwards; one drawn on the plan just stays. */
function Charging({ car, source, active, dark, rt }: { car: Parked; source: FlowKind; active: boolean; dark: boolean; rt: Runtime }) {
  const invalidate = useThree((s) => s.invalidate), gl = useThree((s) => s.gl), group = useRef<THREE.Group>(null), body = useRef<THREE.Group>(null), cable = useRef<THREE.Mesh>(null), ring = useRef<THREE.Mesh>(null)
  const here = useRef(new Spring(car.on ? 1 : 0)), glows = useRef(new Spring(0))
  const fx = useMemo<Fx>(() => ({ uCut: { value: 0 }, uFade: { value: 0 }, uSnow: rt.snow }), [rt]), mats = useMemo(() => partMaterials(fx), [fx])
  useEffect(() => () => mats.dispose(), [mats])
  const mat = useMemo(() => plane(RING_FRAGMENT, { uHalf: { value: new THREE.Vector2(car.w / 2, car.d / 2) } }), [car.w, car.d])
  useEffect(() => () => mat.dispose(), [mat])
  const model = itemModel('car', CAR.w, CAR.d, CAR.h), color = toneOf(source, dark)
  const lead = () => {
    const a = at(rt, car.from), floor = rt.levels.get(car.levelId)?.y ?? 0, b = new THREE.Vector3(car.port.x, floor + 0.72, car.port.y)
    // It hangs down to the ground between the two.
    return [a, a.clone().lerp(b, 0.25).setY(floor + 0.32), a.clone().lerp(b, 0.7).setY(floor + 0.16), b]
  }
  const drawn = useRef(''), tube = useRef<THREE.BufferGeometry>(null), hang = (pts: THREE.Vector3[]) => new THREE.CatmullRomCurve3(pts)
  useEffect(() => () => tube.current?.dispose(), [])
  useEffect(() => invalidate())
  useFrame((_, delta) => {
    const dt = Math.min(delta, 0.05), fade = seen(rt, car.from), came = here.current.step(car.on ? 1 : 0, dt, 2.2)
    // Plugged in once it stands, unplugged before it leaves.
    const plugged = car.on && (car.item || here.current.v > 0.97)
    if (came) gl.shadowMap.needsUpdate = true
    if (glows.current.step(plugged ? 1 : 0, dt, 5) || came) invalidate()
    group.current!.position.y = rt.levels.get(car.levelId)?.y ?? 0
    fx.uFade.value = here.current.v * fade
    body.current!.visible = !car.item && fx.uFade.value > 0.01
    body.current!.position.z = (here.current.v - 1) * 5
    const g = glows.current.v * fade
    cable.current!.visible = ring.current!.visible = g > 0.01
    if (g <= 0.01) return
    const pts = lead(), key = pts.map((p) => p.toArray().map((v) => v.toFixed(2)).join()).join()
    if (drawn.current !== key) (drawn.current = key), tube.current?.dispose(), (cable.current!.geometry = tube.current = new THREE.TubeGeometry(hang(pts), 40, 0.022, 6))
    const u = mat.uniforms
    u.uAlpha!.value = active ? g : g * 0.5
    u.uColor!.value.set(color)
    if (!reducedMotion()) (u.uPhase!.value = (u.uPhase!.value + dt) % 20), rt.wake()
  })
  return (
    <>
      <group ref={group} position={[car.x, 0, car.z]} rotation-y={-rad(car.rot)}>
        <group ref={body} dispose={null}><mesh geometry={model.solid} material={mats.solid} customDepthMaterial={mats.depth} castShadow receiveShadow /></group>
        <mesh ref={ring} geometry={QUAD} material={mat} scale={[car.w / 2 + 0.7, car.d / 2 + 0.7, 1]} rotation-x={-Math.PI / 2} position-y={0.05} renderOrder={3} />
      </group>
      <mesh ref={cable}><meshStandardMaterial color={0x2b2725} roughness={0.7} /></mesh>
      <Pulses rt={rt} color={color} radius={0.03} order={4} path={() => ({ pts: lead(), curve: hang })} run={() => ({ on: active && glows.current.v > 0.5, fade: seen(rt, car.from), phase: mat.uniforms.uPhase!.value * 1.1 })} />
    </>
  )
}

export function Energy({ home, devices, roofList, nodes, hub, demand, loose, mode, quiet, dark, rt }: {
  home: Home; devices: Record<Id, Device>; roofList: Roof[]; nodes: EnergyNode[]; loose: EnergyNode[]; hub: Spot | null; demand: number; mode: SceneMode; /** Something is being placed or moved: nothing may cover it. */ quiet: boolean; dark: boolean; rt: Runtime
}) {
  const fed = useMemo(() => streams(nodes, hub, demand, loose), [nodes, hub, demand, loose]), all = useMemo(() => fed.filter((s) => !s.unseen), [fed]), cars = useMemo(() => parked(home, devices, roofList), [home, devices, roofList])
  // Everyday view: what the sun gives, and whatever goes into a car. The energy view has every stream.
  const active = !quiet && (mode === 'normal' || mode === 'energy'), shown = new Set(all.filter((s) => active && (mode === 'energy' || s.source === 'solar' || s.toKind === 'ev_charger')).map((s) => s.id))
  const invalidate = useThree((s) => s.invalidate)
  useEffect(() => {
    rt.sunshine = new Map(active ? nodes.flatMap((n) => (n.panels && n.power > 1 ? [[n.panels, Math.min(1, 0.45 + n.power / 3000)]] : [])) : [])
    invalidate()
  }, [rt, active, nodes, invalidate])
  // A stream that ended is kept until it has faded out.
  const kept = useRef(new Map<string, Stream & { way: Spot[] }>())
  useMemo(() => all.forEach((s) => kept.current.set(s.id, { ...s, way: wayOf(home, roofList, s) })), [all, home, roofList])
  const there = (id: Id) => id === 'house' || nodes.some((n) => n.id === id)
  for (const id of kept.current.keys()) if (!id.split('>').every(there)) kept.current.delete(id)
  // Streams of one source keep step: where they share their way they are one line that branches off later.
  const phases = useRef(new Map<Id, number>())
  useFrame((_, delta) => {
    for (const id of phases.current.keys()) if (!there(id)) phases.current.delete(id)
    if (active && all.length && !reducedMotion()) for (const n of nodes) phases.current.set(n.id, ((phases.current.get(n.id) ?? 0) + Math.min(delta, 0.05) * pace(Math.abs(n.power))) % 1)
  })
  const best = (id: Id) => fed.filter((s) => s.id.endsWith('>' + id)).sort((a, b) => +(b.source === 'solar') - +(a.source === 'solar') || b.power - a.power)[0]?.source ?? 'meter'
  return (
    <>
      {[...kept.current.values()].map((s) => (
        <Pulses key={s.id} rt={rt} color={toneOf(s.source, dark)} radius={0.03} order={6} path={() => ({ pts: s.way.map((p) => at(rt, p)), curve: bent })} run={() => ({ on: shown.has(s.id), fade: Math.min(seen(rt, s.from), seen(rt, s.to)), phase: phases.current.get(s.id.split('>')[0]!) ?? 0 })} />
      ))}
      {cars.map((car) => <Charging key={car.id} car={car} source={best(car.id)} active={active} dark={dark} rt={rt} />)}
    </>
  )
}
