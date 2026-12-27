// Water outdoors: ripples on a pond or a pool, and a fountain that plays.
import { useFrame, useThree } from '@react-three/fiber'
import { useEffect, useMemo, useRef } from 'react'
import * as THREE from 'three'
import { POND } from '../lib/geometry'
import type { Item } from '../lib/types'
import { NOISE } from './Dangers'
import { onward, reducedMotion, type Runtime } from './runtime'
import { table } from '../lib/table'

/** Kind → where its water lies: height as a part of the item's, and its share of the width. */
const SURFACES: Record<string, { y: (h: number) => number; part: number }[]> = table({
  pond: [{ y: () => 0.045, part: 1 }], pool: [{ y: (h) => h * 0.75, part: 1 }],
  fountain: [{ y: (h) => h * 0.26 + 0.01, part: 0.88 }, { y: (h) => h * 0.69 + 0.012, part: 0.34 }],
})
export const isWater = (kind: string) => kind in SURFACES

const VERTEX = 'varying vec2 vAt; void main() { vAt = position.xy; gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0); }'
const FRAGMENT = `varying vec2 vAt; uniform float uTime, uAlpha, uNight, uRings; uniform vec2 uSize;
${NOISE}
void main() {
  vec2 p = vAt * uSize; float r = length(p);
  vec3 deep = mix(vec3(0.20, 0.45, 0.52), vec3(0.05, 0.11, 0.17), uNight), light = mix(vec3(0.52, 0.76, 0.80), vec3(0.22, 0.34, 0.44), uNight);
  float a = noise(p * 1.6 + vec2(uTime * 0.22, uTime * 0.13)), b = noise(p * 2.9 - vec2(uTime * 0.17, -uTime * 0.26));
  // Where the two sets of waves meet, the sky glints.
  float crest = smoothstep(0.09, 0.0, abs(a - b)) * 0.55;
  if (uRings > 0.5) crest = max(crest * 0.6, 0.7 * smoothstep(0.72, 1.0, sin(r * 15.0 - uTime * 6.0)) * smoothstep(1.3, 0.2, r));
  gl_FragColor = vec4(mix(mix(deep, light, 0.25 + 0.5 * a), vec3(0.95, 0.98, 1.0) * (1.0 - 0.45 * uNight), crest), uAlpha * 0.92);
  #include <colorspace_fragment>
}`
const DROPS = 260
const SPRAY_VERTEX = `attribute vec4 aSeed; varying vec2 vAt; varying float vShow; uniform float uTime; uniform vec3 uBox;
void main() {
  float t = fract(aSeed.w + uTime * (0.55 + 0.15 * aSeed.z)), turn = aSeed.x * 6.2832, k = sqrt(aSeed.y); vec2 way = vec2(cos(turn), sin(turn)); vec3 at;
  if (aSeed.z < 0.45) at = vec3(way.x * uBox.x * 0.15 * k * t, uBox.y * (0.97 + 0.5 * t - 0.78 * t * t), way.y * uBox.z * 0.15 * k * t);
  else at = vec3(way.x * uBox.x * (0.19 + 0.14 * t), uBox.y * (0.69 + 0.04 * t - 0.47 * t * t), way.y * uBox.z * (0.19 + 0.14 * t));
  vec4 v = modelViewMatrix * vec4(at, 1.0); v.xy += position.xy * (0.016 + 0.014 * aSeed.y);
  gl_Position = projectionMatrix * v; vAt = position.xy; vShow = smoothstep(0.0, 0.08, t);
}`
const SPRAY_FRAGMENT = `varying vec2 vAt; varying float vShow; uniform float uAlpha, uNight;
void main() {
  float d = length(vAt); if (d > 1.0) discard;
  gl_FragColor = vec4(mix(vec3(0.80, 0.92, 0.96), vec3(0.45, 0.58, 0.68), uNight), uAlpha * vShow * smoothstep(1.0, 0.4, d) * 0.85);
  #include <colorspace_fragment>
}`

const DISC = new THREE.CircleGeometry(1, 40), QUAD = new THREE.PlaneGeometry(2, 2)
const LAKE = new THREE.ShapeGeometry(new THREE.Shape(POND.map((p) => new THREE.Vector2(p.x * 2, -p.y * 2))))
const material = (vertexShader: string, fragmentShader: string, more = {}) => new THREE.ShaderMaterial({ vertexShader, fragmentShader, transparent: true, depthWrite: false, uniforms: { uTime: { value: 0 }, uAlpha: { value: 0 }, uNight: { value: 0 }, ...more } })

/** A child of the item it belongs to, so it moves along. `on` is the key of Runtime.levels it stands on. */
export function Water({ item, on, rt }: { item: Item; on: string; rt: Runtime }) {
  const { kind, w, d, h } = item, invalidate = useThree((s) => s.invalidate), time = useRef(0)
  const parts = useMemo(() => {
    const out = SURFACES[kind]!.map(({ y, part }) => {
      const rim = kind === 'pool' ? 0.3 : kind === 'pond' ? 0.12 : 0, hw = Math.max(0.02, w / 2 - rim) * part, hd = Math.max(0.02, d / 2 - rim) * part
      const m = new THREE.Mesh<THREE.BufferGeometry, THREE.ShaderMaterial>(kind === 'pond' ? LAKE : kind === 'pool' ? QUAD : DISC, material(VERTEX, FRAGMENT, { uSize: { value: new THREE.Vector2(hw, hd) }, uRings: { value: kind === 'fountain' ? 1 : 0 } }))
      m.position.y = y(h)
      m.scale.set(hw, hd, 1)
      m.rotation.x = -Math.PI / 2
      return m
    })
    if (kind === 'fountain') {
      const g = new THREE.InstancedBufferGeometry()
      g.index = QUAD.index
      g.setAttribute('position', QUAD.getAttribute('position'))
      g.setAttribute('aSeed', new THREE.InstancedBufferAttribute(Float32Array.from({ length: DROPS * 4 }, () => Math.random()), 4))
      g.instanceCount = DROPS
      const spray = new THREE.Mesh(g, material(SPRAY_VERTEX, SPRAY_FRAGMENT, { uBox: { value: new THREE.Vector3(w, h, d) } }))
      spray.frustumCulled = false
      out.push(spray)
    }
    out.forEach((m) => (m.renderOrder = 2))
    return out
  }, [kind, w, d, h])
  useEffect(() => () => parts.forEach((m) => (m.material.dispose(), m.geometry instanceof THREE.InstancedBufferGeometry && m.geometry.dispose())), [parts])
  useEffect(() => invalidate())
  useFrame((_, delta) => {
    const fade = rt.levels.get(on)?.fade ?? 0
    if (!reducedMotion()) time.current = onward(time.current, Math.min(delta, 0.08))
    for (const m of parts) {
      m.visible = fade > 0.01
      const u = m.material.uniforms
      ;(u.uTime!.value = time.current), (u.uAlpha!.value = fade), (u.uNight!.value = rt.night)
    }
    if (fade > 0.01 && !reducedMotion()) rt.wake()
  })
  return parts.map((m) => <primitive key={m.uuid} object={m} />)
}
