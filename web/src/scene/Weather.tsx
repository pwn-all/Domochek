// The weather over the yard: sun or moon, clouds, rain, snow, hail, lightning and fog. Everything that falls moves in the vertex shader.
import { useFrame, useThree } from '@react-three/fiber'
import { useEffect, useMemo, useRef } from 'react'
import * as THREE from 'three'
import { isNight } from '../lib/sun'
import { mergeGeometries } from 'three/examples/jsm/utils/BufferGeometryUtils.js'
import type { Condition, Weather as Now } from '../lib/weather'
import { NOISE } from './Dangers'
import { onward, reducedMotion, Spring, type Runtime } from './runtime'
import { skyVector } from './sun'
import { radial } from './textures'
import type { Lot } from './yard'

interface Look { clouds: number; /** How dark the clouds are. */ grey: number; rain: number; snow: number; hail: number; fog: number; bolts?: boolean }
const LOOK: Record<Condition, Look> = {
  sunny: { clouds: 0, grey: 0, rain: 0, snow: 0, hail: 0, fog: 0 },
  partly: { clouds: 0.45, grey: 0, rain: 0, snow: 0, hail: 0, fog: 0 },
  cloudy: { clouds: 1, grey: 0.4, rain: 0, snow: 0, hail: 0, fog: 0 },
  fog: { clouds: 0.3, grey: 0.3, rain: 0, snow: 0, hail: 0, fog: 1 },
  rain: { clouds: 1, grey: 0.6, rain: 1, snow: 0, hail: 0, fog: 0 },
  thunder: { clouds: 1, grey: 1, rain: 1, snow: 0, hail: 0, fog: 0, bolts: true },
  hail: { clouds: 1, grey: 0.85, rain: 0.2, snow: 0, hail: 1, fog: 0 },
  snow: { clouds: 1, grey: 0.35, rain: 0, snow: 1, hail: 0, fog: 0 },
}
export const cloudiness = (w: Now | null | undefined) => (w?.condition ? LOOK[w.condition].clouds : 0)
const CLEAR = LOOK.sunny

const FALL_VERTEX = `attribute vec4 aSeed; varying vec2 vAt; varying float vShow;
uniform vec3 uFrom, uBox; uniform vec2 uView, uDrift; uniform float uTime, uAmount, uSpeed, uLength, uPx, uSway, uBounce;
void main() {
  float t = fract(aSeed.z + uTime * uSpeed * (0.8 + 0.4 * fract(aSeed.w * 7.0)) / uBox.y), y = uBox.y * (1.0 - t);
  vec2 at = aSeed.xy * uBox.xz; vShow = smoothstep(0.0, 0.1, t);
  if (uBounce > 0.0) {
    float hit = 0.7, u = max(0.0, (t - hit) / (1.0 - hit));
    y = t < hit ? uBox.y * (1.0 - t / hit) : 2.4 * uBounce * (0.5 + aSeed.w) * u * (1.0 - u);
    at += (aSeed.yx - 0.5) * u * 1.6; vShow *= 1.0 - u * u;
  }
  at += uDrift * (uBox.y - y) + uSway * vec2(sin(uTime * 0.9 + aSeed.z * 40.0), cos(uTime * 0.7 + aSeed.w * 40.0));
  at = mod(at, uBox.xz);
  vec4 low = projectionMatrix * viewMatrix * vec4(uFrom + vec3(at.x, y, at.y), 1.0);
  vec4 high = projectionMatrix * viewMatrix * vec4(uFrom + vec3(at.x - uDrift.x * uLength, y + uLength, at.y - uDrift.y * uLength), 1.0);
  vec2 along = uLength > 0.0 ? normalize((high.xy / high.w - low.xy / low.w) * uView) : vec2(0.0, 1.0);
  vec4 p = uLength > 0.0 && position.y > 0.0 ? high : low;
  vec2 off = vec2(along.y, -along.x) * position.x + (uLength > 0.0 ? vec2(0.0) : along * position.y);
  p.xy += off * uPx * (0.7 + 0.6 * aSeed.y) * 2.0 / uView * p.w;
  gl_Position = aSeed.w > uAmount ? vec4(2.0, 2.0, 2.0, 1.0) : p;
  vAt = position.xy;
}`
const FALL_FRAGMENT = `varying vec2 vAt; varying float vShow; uniform vec3 uColor, uRim; uniform float uAlpha, uLength;
void main() {
  float d = length(vAt), a = uLength > 0.0 ? 0.9 - 0.45 * (vAt.y + 1.0) * 0.5 : smoothstep(1.0, 0.75, d);
  gl_FragColor = vec4(uLength > 0.0 ? uColor : mix(uColor, uRim, smoothstep(0.35, 0.95, d)), a * vShow * uAlpha);
  #include <colorspace_fragment>
}`
const flatVertex = `varying vec2 vAt; varying float vH;
void main() { vec4 p = modelMatrix * vec4(position, 1.0); vAt = p.xz; vH = p.y; gl_Position = projectionMatrix * viewMatrix * p; }`
const FLAT = `varying vec2 vAt; varying float vH; uniform vec4 uLot; uniform float uTime, uWet, uSnow, uFog; uniform vec3 uMist;
${NOISE}
float inLot(float r) { vec2 q = abs(vAt - (uLot.xy + uLot.zw) * 0.5) - (uLot.zw - uLot.xy) * 0.5 + r; return -(length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r); }
`
const GROUND_FRAGMENT = FLAT + `float rings(vec2 p, float t) {
  vec2 cell = floor(p); float seed = hash(cell), k = fract(t + seed), r = k * 0.42;
  return smoothstep(0.045, 0.0, abs(distance(fract(p), vec2(0.5) + 0.12 * (vec2(seed, hash(cell + 3.7)) - 0.5)) - r)) * (1.0 - k);
}
void main() {
  float m = smoothstep(0.0, 0.06, inLot(1.4)); if (m < 0.01) discard;
  float ring = max(rings(vAt * 1.3, uTime * 1.3), rings(vAt * 1.7 + 11.3, uTime * 1.1 + 0.5)) * uWet;
  float puddle = smoothstep(0.45, 0.62, fbm(vAt * 0.45)) * uWet;
  float lying = smoothstep(1.02 - uSnow, 1.25 - uSnow, fbm(vAt * 0.9) + 0.35);
  vec4 c = vec4(mix(vec3(0.16, 0.22, 0.27), vec3(0.8, 0.88, 0.92), ring), 0.1 * uWet + 0.16 * puddle + 0.5 * ring);
  c = mix(c, vec4(0.93, 0.95, 0.98, 0.94), lying * step(0.001, uSnow));
  gl_FragColor = vec4(c.rgb, c.a * m);
  #include <colorspace_fragment>
}`
const FOG_FRAGMENT = FLAT + `void main() {
  float n = fbm(vAt * 0.33 + vec2(uTime * 0.09, uTime * 0.05) + vH * 1.7);
  gl_FragColor = vec4(uMist, smoothstep(0.0, 2.4, inLot(2.5)) * smoothstep(0.24, 0.66, n) * (1.0 - vH * 0.27) * 0.24 * uFog);
  #include <colorspace_fragment>
}`

/** Drops, flakes or stones: one small quad each, its size in CSS pixels, so that they read the same on every screen. */
const FALLS = {
  rain: { count: 1800, speed: 11, length: 0.75, px: 0.7, sway: 0, bounce: 0, alpha: 0.62, color: [0x547487, 0xbcd3df], rim: [0, 0] },
  snow: { count: 1250, speed: 1.1, length: 0, px: 2.4, sway: 0.35, bounce: 0, alpha: 0.95, color: [0xffffff, 0xffffff], rim: [0x9db0bf, 0xd5dee6] },
  hail: { count: 560, speed: 9, length: 0, px: 2.7, sway: 0, bounce: 0.5, alpha: 1, color: [0xffffff, 0xffffff], rim: [0x6f8796, 0xa7b8c4] },
} as const
type FallKind = keyof typeof FALLS

function quads(count: number) {
  const g = new THREE.InstancedBufferGeometry()
  g.setIndex([0, 1, 2, 2, 1, 3])
  g.setAttribute('position', new THREE.Float32BufferAttribute([-1, -1, 0, 1, -1, 0, -1, 1, 0, 1, 1, 0], 3))
  g.setAttribute('aSeed', new THREE.InstancedBufferAttribute(Float32Array.from({ length: count * 4 }, () => Math.random()), 4))
  g.instanceCount = count
  return g
}

const puffs: [number, number, number, number][][] = [
  [[0, 0.1, 0, 0.95], [1, 0, 0.15, 0.7], [-1.05, -0.02, 0.1, 0.72], [0.4, 0.5, -0.1, 0.62], [1.75, -0.12, 0, 0.44], [-1.75, -0.14, 0.05, 0.42]],
  [[0, 0, 0, 0.8], [0.85, 0.12, 0, 0.85], [-0.8, -0.05, 0.1, 0.6], [1.75, -0.08, 0.1, 0.55], [0.35, 0.45, 0.1, 0.55]],
  [[-0.5, 0.15, 0, 0.9], [0.6, 0, 0.1, 0.75], [-1.45, -0.05, 0, 0.62], [1.45, -0.1, 0, 0.5], [0, 0.5, 0, 0.5], [-2.15, -0.16, 0, 0.36]],
  // A tower, a scrap, a long bank, a big one that loses a piece, a lopsided one.
  [[0, 0, 0, 0.92], [0.95, -0.05, 0.1, 0.66], [-0.95, -0.06, 0, 0.62], [0.2, 0.75, 0, 0.74], [-0.4, 0.6, 0.12, 0.5], [0.3, 1.38, 0, 0.5], [1.55, -0.14, 0, 0.4]],
  [[0, 0, 0, 0.62], [0.6, -0.05, 0.05, 0.46], [-0.55, -0.08, 0, 0.4]],
  [[0, 0.02, 0, 0.56], [0.8, 0.08, 0.1, 0.6], [-0.85, 0.05, 0, 0.58], [1.65, -0.04, 0, 0.5], [-1.7, -0.02, 0.1, 0.5], [2.45, -0.12, 0, 0.36], [-2.55, -0.1, 0, 0.4], [-3.15, -0.16, 0, 0.26]],
  [[-0.7, 0.1, 0, 0.88], [0.15, 0.02, 0.1, 0.66], [-1.6, -0.05, 0, 0.56], [-0.4, 0.62, 0, 0.5], [1.75, 0.22, 0, 0.4], [2.2, 0.16, 0.05, 0.3], [2.95, 0.42, 0, 0.2]],
  [[-1.2, 0.3, 0, 0.98], [-0.2, 0.05, 0.1, 0.78], [0.75, -0.04, 0, 0.6], [1.5, -0.12, 0, 0.44], [2.1, -0.18, 0, 0.3], [-2.1, -0.02, 0, 0.55], [-1, 0.95, 0, 0.55]],
]
/** Every cloud on its own: shape, size, how tall, storey of the sky and depth (0…1), pace. */
const FLOCK = [[3, 1.5, 0.86, 0.35, 0.7, 1], [4, 1.25, 0.8, 0.95, 0.2, 1.5], [5, 1.5, 0.62, 0.7, 1, 0.7], [0, 1.75, 0.8, 0.1, 0.3, 1.1], [6, 1.35, 0.85, 0.5, 0.6, 0.9], [4, 0.85, 0.75, 0.05, 0.9, 1.8], [7, 1.65, 0.82, 0.2, 0, 1.2], [2, 1.2, 0.7, 1, 0.8, 0.8], [1, 1.55, 0.9, 0.4, 0.1, 1.3]] as const
/** Round on top, nearly flat below. */
const cloudShape = (list: (typeof puffs)[number]) => {
  const g = mergeGeometries(list.map(([x, y, z, r]) => new THREE.IcosahedronGeometry(r, 5).translate(x, y, z)))
  const p = g.getAttribute('position') as THREE.BufferAttribute
  for (let i = 0; i < p.count; i++) if (p.getY(i) < -0.3) p.setY(i, -0.3 + (p.getY(i) + 0.3) * 0.22)
  return g
}

function sunTexture() {
  const c = document.createElement('canvas'), g = c.getContext('2d')!
  c.width = c.height = 256
  g.translate(128, 128)
  const glow = g.createRadialGradient(0, 0, 40, 0, 0, 126)
  glow.addColorStop(0, 'rgb(255 186 92 / 0.55)')
  glow.addColorStop(1, 'rgb(255 186 92 / 0)')
  g.fillStyle = glow
  g.fillRect(-128, -128, 256, 256)
  g.strokeStyle = '#ff9d47'
  g.lineWidth = 7
  g.lineCap = 'round'
  for (let i = 0; i < 12; i++) {
    g.rotate(Math.PI / 6)
    g.beginPath()
    g.moveTo(0, 68)
    g.lineTo(0, i % 2 ? 86 : 94)
    g.stroke()
  }
  const t = new THREE.CanvasTexture(c)
  t.colorSpace = THREE.SRGBColorSpace
  return t
}

const CLOUDS = FLOCK.length, BOLT = 11
const ORB = new THREE.SphereGeometry(0.95, 32, 24), BACK = 0.55, UP = new THREE.Vector3(0, 1, 0), away = new THREE.Vector3(), side = new THREE.Vector3(), at = new THREE.Vector3(), tint = new THREE.Color()
/** Screen-right in the view the house is first seen in: clouds cross the picture instead of coming at it. */
const ACROSS = { x: Math.cos(-0.62), z: -Math.sin(-0.62) }

export function Weather({ now, lot, top, view, low, northDeg, shown, dark, rt }: {
  now: Now | null; lot: Lot; /** Height of the house. */ top: number; /** What the camera frames: the sky is measured by it, or over a long yard the clouds would lie on the roof. */ view: { target: THREE.Vector3; radius: number }; /** In a small card buttons lie where the sky is: the sun keeps low, between them. */ low?: boolean; northDeg: number; shown: boolean; dark: boolean; rt: Runtime
}) {
  const { gl, camera, size, invalidate } = useThree()
  const look = shown && now?.condition ? LOOK[now.condition] : CLEAR
  const strength = now?.strength ?? 0, orb = shown && (!now?.condition || now.condition === 'sunny' || now.condition === 'partly')
  const { x0, y0, x1, y1 } = lot, w = x1 - x0, d = y1 - y0
  const reach = view.radius, unit = reach / 15, sky = Math.max(top + 2.9, view.target.y + reach * (low ? 0.58 : 0.66))
  const parts = useMemo(() => {
    const flat = { uTime: { value: 0 }, uLot: { value: new THREE.Vector4() }, uWet: { value: 0 }, uSnow: { value: 0 }, uFog: { value: 0 }, uMist: { value: new THREE.Color() } }
    const sheet = (fragmentShader: string) => new THREE.ShaderMaterial({ vertexShader: flatVertex, fragmentShader, uniforms: flat, transparent: true, depthWrite: false })
    const falls = (Object.keys(FALLS) as FallKind[]).map((kind) => {
      const f = FALLS[kind]
      const uniforms = {
        uFrom: { value: new THREE.Vector3() }, uBox: { value: new THREE.Vector3() }, uView: { value: new THREE.Vector2() }, uDrift: { value: new THREE.Vector2() }, uTime: { value: 0 }, uAmount: { value: 0 },
        uSpeed: { value: f.speed }, uLength: { value: f.length }, uPx: { value: f.px }, uSway: { value: f.sway }, uBounce: { value: f.bounce }, uColor: { value: new THREE.Color() }, uRim: { value: new THREE.Color() }, uAlpha: { value: f.alpha },
      }
      return { kind, geometry: quads(f.count), material: new THREE.ShaderMaterial({ vertexShader: FALL_VERTEX, fragmentShader: FALL_FRAGMENT, uniforms, transparent: true, depthWrite: false, side: THREE.DoubleSide }) }
    })
    const plane = new THREE.PlaneGeometry(1, 1).rotateX(-Math.PI / 2)
    return {
      flat, falls, plane, ground: sheet(GROUND_FRAGMENT), mist: sheet(FOG_FRAGMENT), mistLayers: mergeGeometries(Array.from({ length: 11 }, (_, i) => 0.15 + i * 0.29).map((h) => plane.clone().translate(0, h, 0))),
      clouds: puffs.map(cloudShape), cloud: new THREE.MeshLambertMaterial(), sunny: sunTexture(),
      bolt: new THREE.BufferGeometry().setAttribute('position', new THREE.BufferAttribute(new Float32Array((BOLT + 1) * 6), 3)).setIndex(Array.from({ length: BOLT }, (_, i) => [0, 1, 2, 2, 1, 3].map((k) => k + i * 2)).flat()),
    }
  }, [])
  useEffect(() => () => {
    for (const x of [parts.plane, parts.ground, parts.mist, parts.mistLayers, parts.cloud, parts.sunny, parts.bolt, ...parts.clouds, ...parts.falls.flatMap((f) => [f.geometry, f.material])]) x.dispose()
  }, [parts])

  const orbRef = useRef<THREE.Group>(null), rays = useRef<THREE.Sprite>(null), disc = useRef<THREE.MeshBasicMaterial>(null)
  const clouds = useRef<(THREE.Mesh | null)[]>([]), ground = useRef<THREE.Mesh>(null), mist = useRef<THREE.Mesh>(null), falls = useRef<(THREE.Mesh | null)[]>([])
  const bolt = useRef<THREE.Mesh>(null), flash = useRef<THREE.AmbientLight>(null)
  const s = useRef({ grey: new Spring(0), rain: new Spring(0), snow: new Spring(0), hail: new Spring(0), fog: new Spring(0), orb: new Spring(0), wet: new Spring(0), lying: new Spring(0), clouds: Array.from({ length: CLOUDS }, () => new Spring(0)) })
  const run = useRef({ time: 0, drift: 0, timer: 0, seen: true, strike: 1.5, since: 9 })
  useEffect(() => invalidate())
  // On a phone the house scrolls away, and weather nobody sees need not be drawn.
  useEffect(() => {
    const watch = new IntersectionObserver(([e]) => ((run.current.seen = e!.isIntersecting), e!.isIntersecting && invalidate()))
    watch.observe(gl.domElement)
    return () => (watch.disconnect(), clearTimeout(run.current.timer))
  }, [gl, invalidate])

  useFrame((_, delta) => {
    const r = run.current, v = s.current, dt = Math.min(delta, 0.08), calm = reducedMotion(), ready = rt.intro > 0.75
    if (!calm) r.time = onward(r.time, dt)
    let moving = false
    const step = (spring: Spring, target: number, speed: number) => { if (spring.step(ready ? target : 0, dt, speed)) moving = true; return spring.v }
    const quick = shown ? 1.6 : 7
    const grey = step(v.grey, look.grey, quick), fog = step(v.fog, look.fog, quick)
    const amount = { rain: step(v.rain, look.rain * strength, quick), snow: step(v.snow, look.snow * strength, quick), hail: step(v.hail, look.hail, quick) }
    const wet = step(v.wet, look.rain * strength > 0 ? 1 : 0, shown ? 0.8 : 7), lying = step(v.lying, look.snow, shown ? 0.4 : 7), orbit = step(v.orb, orb ? 1 : 0, shown ? 2.5 : 7)
    rt.snow.value = lying
    // Seen from high above, whatever floats over the roof would cover the house.
    camera.getWorldDirection(away)
    const aside = 1 - THREE.MathUtils.smoothstep(-away.y, 0.62, 0.86)
    away.setY(0).normalize()
    side.crossVectors(away, UP)
    const cx = (x0 + x1) / 2, cz = (y0 + y1) / 2

    // The orb keeps behind the house, on the side its light comes from.
    const o = orbRef.current!, alt = rt.sun.altitude, night = isNight(rt.sun), up = Math.min(1, Math.abs(alt + 4) / 9)
    // One sinks behind the house before the other comes up.
    o.visible = orbit * aside * up > 0.01
    if (o.visible) {
      o.position.copy(view.target).addScaledVector(UP, reach * ((low ? 0.5 : 0.62) + 0.2 * Math.max(0, night ? rt.sun.dir.y : Math.sin((alt * Math.PI) / 180)) - 0.3 * (1 - up))).addScaledVector(away, reach * BACK).addScaledVector(side, reach * (low ? 0.3 : 0.62 * Math.sign(at.copy(rt.sun.dir).dot(side) || 1) * Math.min(1, 0.45 + Math.abs(at.dot(side)))))
      o.scale.setScalar(unit * orbit * aside * up * (night ? 0.72 : 1))
      disc.current!.color.set(night ? (dark ? 0xf3ead9 : 0xb7aeb4) : 0xffa550)
      rays.current!.material.color.set(night ? 0xc9bfb0 : 0xffffff)
      rays.current!.material.opacity = night ? 0.35 : 1
      rays.current!.material.map = night ? radial() : parts.sunny
      rays.current!.material.rotation = r.time * 0.12
      rays.current!.scale.setScalar(5.2 + 0.25 * Math.sin(r.time * 1.3))
    }

    const wind = Math.min(16, now?.wind ?? 0), [toX, , toZ] = skyVector((now?.from ?? 0) + 180, 0, northDeg), across = Math.sign(toX * ACROSS.x + toZ * ACROSS.z) || 1
    // Added up, or a gust would move them for all the time before as well.
    if (!calm) r.drift += across * dt * (0.004 + 0.0014 * wind)
    // Their own share of light keeps the undersides soft.
    parts.cloud.color.set(0xffffff).lerp(tint.set(dark ? 0x5f5e68 : 0x8f949e), grey)
    parts.cloud.emissive.copy(parts.cloud.color).multiplyScalar(dark ? 0.12 : 0.42)
    clouds.current.forEach((m, i) => {
      const [, big, tall, storey, deep, pace] = FLOCK[i]!
      const k = step(v.clouds[i]!, i < Math.round(look.clouds * CLOUDS) ? 1 : 0, quick), run = (i * 0.618 + r.drift * pace) % 1, u = run < 0 ? run + 1 : run
      const size = k * aside * THREE.MathUtils.smoothstep(Math.min(u, 1 - u), 0, 0.1) * big * unit
      m!.visible = size > 0.01
      m!.scale.set(size, size * tall, size)
      const along = (u * 2 - 1) * reach, back = deep * reach / 3
      m!.position.set(view.target.x + ACROSS.x * along + ACROSS.z * back, sky + storey * reach * 0.16, view.target.z + ACROSS.z * along - ACROSS.x * back)
    })

    const f = parts.flat
    f.uTime.value = r.time
    f.uLot.value.set(x0, y0, x1, y1)
    f.uWet.value = wet
    f.uSnow.value = lying
    f.uFog.value = fog
    f.uMist.value.set(dark ? 0xa39b96 : 0xffffff)
    ground.current!.visible = wet > 0.004 || lying > 0.004
    mist.current!.visible = fog > 0.004
    for (const m of [ground.current!, mist.current!]) (m.position.set(cx, m === ground.current ? -0.012 : 0, cz), m.scale.set(w, 1, d))

    parts.falls.forEach(({ kind, material }, i) => {
      const m = falls.current[i]!, u = material.uniforms, a = amount[kind], theme = dark ? 1 : 0
      m.visible = a > 0.01
      if (!m.visible) return
      u.uTime!.value = r.time
      u.uAmount!.value = a
      u.uFrom!.value.set(x0, 0, y0)
      u.uBox!.value.set(w, sky + 0.3, d)
      u.uView!.value.set(size.width, size.height)
      const slant = wind * (kind === 'snow' ? 0.06 : 0.025)
      u.uDrift!.value.set(toX * slant, toZ * slant)
      u.uSpeed!.value = FALLS[kind].speed * unit
      u.uLength!.value = FALLS[kind].length * unit
      u.uColor!.value.set(FALLS[kind].color[theme])
      u.uRim!.value.set(FALLS[kind].rim[theme])
    })

    // Lightning: two flickers a strike and seconds between strikes, well below what harms people sensitive to flashes.
    r.since += dt
    if (look.bolts && ready && r.since > r.strike) {
      r.since = 0
      r.strike = 3.5 + Math.random() * 4
      const p = parts.bolt.getAttribute('position') as THREE.BufferAttribute, lean = (Math.random() - 0.5) * 1.5
      at.copy(view.target).setY(0).addScaledVector(away, reach * 0.5).addScaledVector(side, (Math.random() - 0.5) * reach * 1.3)
      let x = 0
      for (let i = 0; i <= BOLT; i++) {
        const k = i / BOLT, half = 0.1 * unit * (1 - k * 0.8)
        x += i && i < BOLT ? (Math.random() - 0.5) * 1.1 * unit : 0
        ;[-half, half].forEach((e, j) => p.setXYZ(i * 2 + j, at.x + side.x * (x + lean * k + e), (sky + 0.2) * (1 - k), at.z + side.z * (x + lean * k + e)))
      }
      p.needsUpdate = true
    }
    const lit = look.bolts && ready ? (calm ? 1 : r.since < 0.16 ? 1 : r.since > 0.24 && r.since < 0.5 ? 1 - (r.since - 0.24) / 0.26 : 0) : 0
    bolt.current!.visible = lit > 0.3
    flash.current!.intensity = calm ? 0 : lit * (dark ? 2.2 : 1.4)

    const alive = !calm && r.seen && (o.visible || (aside > 0.01 && look.clouds > 0) || fog > 0.01 || Math.max(amount.rain, amount.snow, amount.hail) > 0.01)
    if (moving) invalidate()
    // Falling things need a smooth picture; drifting clouds do with half of that and spare the battery.
    else if (alive && !r.timer) r.timer = window.setTimeout(() => ((r.timer = 0), invalidate()), look.rain + look.snow + look.hail > 0 ? 28 : 60)
  })

  return (
    <group dispose={null}>
      <group ref={orbRef} visible={false}>
        <mesh geometry={ORB}><meshBasicMaterial ref={disc} toneMapped={false} /></mesh>
        <sprite ref={rays} renderOrder={-1}><spriteMaterial map={parts.sunny} transparent depthWrite={false} toneMapped={false} /></sprite>
      </group>
      {Array.from({ length: CLOUDS }, (_, i) => <mesh key={i} ref={(o) => void (clouds.current[i] = o)} geometry={parts.clouds[FLOCK[i]![0]]} material={parts.cloud} rotation-y={-0.62 + (i % 2) * Math.PI} visible={false} />)}
      <mesh ref={ground} geometry={parts.plane} material={parts.ground} renderOrder={-1.5} visible={false} />
      <mesh ref={mist} geometry={parts.mistLayers} material={parts.mist} renderOrder={4} visible={false} />
      {parts.falls.map((f, i) => <mesh key={f.kind} ref={(o) => void (falls.current[i] = o)} geometry={f.geometry} material={f.material} frustumCulled={false} renderOrder={5} visible={false} />)}
      <mesh ref={bolt} geometry={parts.bolt} frustumCulled={false} visible={false}><meshBasicMaterial color={dark ? 0xfff1cf : 0xff9a3d} toneMapped={false} side={THREE.DoubleSide} /></mesh>
      <ambientLight ref={flash} intensity={0} color={0xfff4e2} />
    </group>
  )
}
