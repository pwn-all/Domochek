// Devices at work: drums turn, ovens glow, warm and cold air flows, the robot drives round its room, blinds come down.
import { useFrame, useThree } from '@react-three/fiber'
import { useEffect, useMemo, useRef } from 'react'
import * as THREE from 'three'
import { base, cools, doing, gateAt, isOn, says, tellsPlace } from '../lib/device-ui'
import { heading, rad } from '../lib/geometry'
import type { Device, DeviceKind, Level, Placement, Pt } from '../lib/types'
import { NOISE } from './Dangers'
import { deviceModel } from './devices'
import type { PartMaterials } from './materials'
import { onward, reducedMotion, Spring, wallTop, type Runtime } from './runtime'
import { bodyOf, cat, DOCKED, facing, GLOBE, litterGlobe, LEVER, lever, lockKnob, robotBody, slats, valvePipe, type coveredOpening, type Size, type Stand, type Track } from './things'
import { table } from '../lib/table'

type V3 = [number, number, number]
type Tone = number | [light: number, dark: number]
/** Vapour or drops on their way from one place to another. */
interface Flow { from: V3; spread: V3; to: V3; size: number; count: number; speed: number; color: Tone; drops?: boolean; /** Jets that turn: `to` is how far and how high they reach. */ jets?: boolean; on: (d: Device) => number; tint?: (d: Device) => Tone; swings?: (d: Device) => [side: boolean, up: boolean] }
const LOOKS = ['oven', 'tv', 'laundry', 'spray', 'rings', 'liquid', 'plate', 'halo', 'shine', 'fan'] as const
/** A small picture on the front of a device; `half` is half its width and height. */
interface Pane { look: (typeof LOOKS)[number]; at: V3; half: [number, number]; color?: number; flat?: boolean; on: (d: Device) => number; level?: (d: Device) => number; tint?: (d: Device) => Tone }

const STEAM: Tone = [0xd3cdc7, 0xf2ece6], WARM: Tone = [0xee7a3c, 0xff9a5c], COLD: Tone = [0x4f9fca, 0x8fcdf0], WATER = 0x4a9cc4
const busy = (d: Device) => (doing(d) === 'work' ? 1 : 0)
/** There is something in it: also while it waits, and until it is emptied. */
const loaded = (d: Device) => (['work', 'pause', 'done'].includes(doing(d) ?? '') ? 1 : 0)
const lit = (d: Device) => (d.online && (loaded(d) || isOn(d)) ? 1 : 0)
const share = (d: Device, cap: string, otherwise: number) => (typeof d.state[cap] === 'number' ? Math.min(1, Math.max(0, (d.state[cap] as number) / 100)) : otherwise)
const airTone = (d: Device): Tone => {
  const { temperature: now, target_temperature: want, status } = d.state, modes = d.capabilities.find((c) => c.id === 'mode')?.options
  // Left to itself it may say what it does. Otherwise the two temperatures tell, if it knows both, and can do what they ask for.
  const needs = typeof now === 'number' && typeof want === 'number' ? (now < want ? 'heat' : 'cool') : ''
  const chosen = status === 'heating' ? 'heat' : status === 'cooling' ? 'cool' : modes && !modes.includes(needs) ? '' : needs
  const mode = d.state.mode === 'auto' || d.state.mode === 'heat_cool' ? chosen : d.state.mode
  return mode === 'heat' ? WARM : mode === 'cool' ? COLD : STEAM
}
/** Hotter water is redder. */
const waterTone = (d: Device): Tone => new THREE.Color(0x5aa9c9).lerp(new THREE.Color(0xe2572b), Math.min(1, Math.max(0, (Number(d.state.water_temperature ?? 50) - 20) / 45))).getHex()

/** Whether the air sweeps from side to side, and up and down: these words do, while `off`, `fixedTop`, `mid_up` or a number stand still. */
export const swings = (x: Device): [boolean, boolean] => {
  const all = Object.entries(x.state).filter(([id]) => base(id) === 'swing_mode').map(([id, v]) => ({ v: String(v), name: x.capabilities.find((c) => c.id === id)?.name ?? '' }))
  // Where there is only one way, it is up and down. Beside one that is called so it is the other one.
  const aside = (name: string) => /horizontal/i.test(name) || (!/vertical/i.test(name) && all.some((o) => /vertical/i.test(o.name)))
  const ways = all.flatMap(({ v, name }) => {
    if (!/^(on$|all|both|auto|full|swing|sweep|range|vertical|horizontal)/i.test(v)) return []
    return /^(both|all)/i.test(v) ? ['side', 'up'] : [/^horizontal/i.test(v) || (!/^vertical/i.test(v) && aside(name)) ? 'side' : 'up']
  })
  return [ways.includes('side'), ways.includes('up')]
}
const PARTS: Partial<Record<DeviceKind, (s: Size, wall: boolean) => { flows?: Flow[]; panes?: Pane[] }>> = table({
  washer: ({ w, d, h }) => ({ panes: [{ look: 'laundry', at: [0, h * 0.44, d / 2 + 0.004], half: [w * 0.27, w * 0.27], color: WATER, on: loaded, level: () => 1 }] }),
  dryer: ({ w, d, h }) => ({ panes: [{ look: 'laundry', at: [0, h * 0.44, d / 2 + 0.004], half: [w * 0.27, w * 0.27], color: 0xf0a06a, on: loaded, level: () => 0 }], flows: [{ from: [0, h * 0.95, -d * 0.4], spread: [w * 0.6, 0.02, 0.04], to: [0, 0.45, 0], size: 0.07, count: 14, speed: 0.4, color: WARM, on: (x) => busy(x) * 0.6 }] }),
  dishwasher: ({ w, d, h }) => ({ panes: [{ look: 'spray', at: [0, h * 0.46, d / 2 + 0.004], half: [w * 0.34, h * 0.2], color: WATER, on: loaded }] }),
  stove: ({ w, d, h }) => ({
    panes: [{ look: 'oven', at: [0, 0.1 + (h - 0.14) * 0.39, d / 2 - 0.006], half: [w * 0.33, (h - 0.14) * 0.21], color: 0xff7a2a, on: (x) => Math.max(busy(x), Math.min(1, (Number(x.state.oven_temperature ?? 0) - 40) / 120)) }],
    flows: [{ from: [0, h + 0.02, 0], spread: [w * 0.6, 0.02, d * 0.5], to: [0, 0.75, 0], size: 0.09, count: 22, speed: 0.35, color: STEAM, on: busy }],
  }),
  microwave: () => ({ panes: [{ look: 'plate', at: [-0.055, 0.145, 0.174], half: [0.17, 0.095], color: 0xffc27a, on: (x) => (loaded(x) && doing(x) !== 'done' ? 1 : 0) }], flows: [{ from: [0, 0.29, 0], spread: [0.3, 0.01, 0.1], to: [0, 0.35, 0], size: 0.05, count: 10, speed: 0.4, color: STEAM, on: (x) => busy(x) * 0.7 }] }),
  coffee_machine: () => ({ flows: [
    { from: [0, 0.2, 0.08], spread: [0.012, 0.01, 0.012], to: [0, -0.1, 0], size: 0.008, count: 40, speed: 1.6, color: 0x4a2b17, drops: true, on: busy },
    { from: [0, 0.11, 0.1], spread: [0.05, 0.01, 0.05], to: [0, 0.5, 0.06], size: 0.05, count: 16, speed: 0.45, color: STEAM, on: loaded },
  ] }),
  tv: ({ w, h }, wall) => {
    const stand = Math.min(0.48, h * 0.36)
    return { panes: [{ look: 'tv', at: wall ? [0, 0.005, 0.066] : [0, stand + 0.085 + (h - stand - 0.1) / 2, 0.031], half: wall ? [w * 0.487, h * 0.47] : [(w * 0.86 - 0.03) / 2, (h - stand - 0.1) / 2], on: lit }, { look: 'shine', at: [0, 0.03, 1.15], half: [w * 0.75, 0.95], flat: true, on: lit }] }
  },
  media: () => ({ panes: [{ look: 'rings', at: [0, 0.035, 0.12], half: [0.95, 0.95], color: 0xf0834f, flat: true, on: busy }] }),
  ac: ({ w, d }, wall) => ({ flows: [{ from: wall ? [0, -0.14, 0.18] : [0, 0.3, d / 2], spread: [w * 0.8, 0.02, 0.04], to: wall ? [0, -1.15, 1.05] : [0, 0, 1.3], size: 0.13, count: 60, speed: 0.45, color: COLD, tint: airTone, on: busy, swings }] }),
  heater: ({ w, d, h }, wall) => ({ flows: [{ from: wall ? [0, h * 0.3, d * 0.8] : [0, h * 0.8, d * 0.3], spread: [w * 0.9, 0.05, 0.05], to: [0, 0.95, 0.12], size: 0.1, count: 40, speed: 0.4, color: WARM, on: busy }] }),
  boiler: ({ w, d, h }, wall) => ({ panes: [{ look: 'liquid', at: wall ? [0, -0.03, 0.452] : [0, h * 0.62, d / 2 + 0.004], half: wall ? [0.045, 0.15] : [w * 0.09, h * 0.18], tint: waterTone, level: () => 1, on: () => 1 }] }),
  heat_pump: ({ w, d, h }) => {
    // Where the furniture model has its fan. What it blows out is what is left of the air: cold while it heats the house.
    const r = Math.min(h - 0.08, w * 0.7) * 0.4 - 0.03, at: V3 = [-w * 0.14, 0.08 + (h - 0.08) / 2, d / 2 + 0.004]
    return {
      panes: [{ look: 'fan', at, half: [r, r], on: () => 1 }],
      flows: [{ from: at, spread: [r, r, 0.02], to: [0, 0.12, 1.1], size: 0.13, count: 46, speed: 0.5, color: COLD, tint: (x) => (x.state.defrost === true ? STEAM : cools(x) ? WARM : COLD), on: busy }],
    }
  },
  dehumidifier: ({ h }) => ({
    panes: [{ look: 'liquid', at: [0, 0.155, 0.123], half: [0.11, 0.065], color: WATER, level: (x) => share(x, 'tank', 0.4), on: () => 1 }],
    flows: [{ from: [0, h, 0], spread: [0.28, 0.01, 0.12], to: [0, 0.75, 0.1], size: 0.09, count: 24, speed: 0.4, color: COLD, on: busy }],
  }),
  freshener: ({ h }) => ({ flows: [{ from: [0, h, 0], spread: [0.03, 0.01, 0.03], to: [0, 0.75, 0], size: 0.1, count: 30, speed: 0.32, color: [0xd58aa0, 0xf0b6c6], on: (x) => busy(x) * (x.state.intensity === 'low' ? 0.45 : x.state.intensity === 'high' ? 1 : 0.75) }] }),
  planter: ({ w, h }) => ({
    panes: [{ look: 'halo', at: [0, 0.03, 0], half: [w * 1.5, w * 1.5], color: 0xe58ad0, flat: true, on: (x) => (x.online && x.state.on === true ? 1 : 0) }],
    flows: [{ from: [0, h * 0.95, 0], spread: [w * 0.7, 0.05, w * 0.7], to: [0, -h * 0.68, 0], size: 0.016, count: 46, speed: 1.1, color: WATER, drops: true, on: busy }],
  }),
  sprinkler: ({ h }) => ({
    panes: [{ look: 'halo', at: [0, 0.012, 0], half: [1.7, 1.7], color: WATER, flat: true, on: (x) => busy(x) * 0.5 }],
    flows: [{ from: [0, h - 0.04, 0], spread: [0.02, 0.01, 0.02], to: [1.7, 0.42, 0], size: 0.022, count: 320, speed: 0.95, color: [0x6fb4d6, 0xa9dcf3], drops: true, jets: true, on: busy }],
  }),
  feeder: () => ({ flows: [{ from: [0, 0.12, 0.07], spread: [0.05, 0.01, 0.02], to: [0, -0.07, 0.08], size: 0.012, count: 26, speed: 1.5, color: 0x9a6a43, drops: true, on: busy }] }),
})

const FLOW_VERTEX = `attribute vec4 aSeed; varying vec2 vAt; varying float vShow;
uniform vec3 uFrom, uSpread, uTo; uniform vec2 uLean; uniform float uTime, uSpeed, uSize, uDrops;
void main() {
  float t = fract(aSeed.w + uTime * uSpeed * (0.8 + 0.4 * aSeed.x));
  vec3 at = uFrom + (aSeed.xyz - 0.5) * uSpread;
  if (uDrops > 1.5) {
    float turn = floor(aSeed.x * 3.0) * 2.0944 + (aSeed.z - 0.5) * 0.24 + uTime * 1.5 - t * 0.7, far = uTo.x * (0.35 + 0.65 * aSeed.y) * t;
    at += vec3(cos(turn) * far, uTo.y * 4.0 * t * (1.0 - t) - uFrom.y * t, sin(turn) * far); vShow = 1.0;
  } else if (uDrops > 0.5) { at += vec3(uTo.xz * t, uTo.y * t * t).xzy; vShow = 1.0; }
  else {
    float s = sin(uLean.y), c = cos(uLean.y);
    at += t * vec3(uTo.x + uLean.x * length(uTo), uTo.y * c - uTo.z * s, uTo.y * s + uTo.z * c);
    at.xz += (aSeed.yx - 0.5) * t * 0.35 * length(uTo) + 0.03 * vec2(sin(t * 7.0 + aSeed.y * 20.0), cos(t * 6.0 + aSeed.z * 20.0));
    vShow = sin(3.1416 * t);
  }
  vec4 v = modelViewMatrix * vec4(at, 1.0);
  v.xy += position.xy * uSize * (uDrops > 0.5 ? 1.0 : 0.5 + 1.2 * t);
  gl_Position = projectionMatrix * v; vAt = position.xy;
}`
const FLOW_FRAGMENT = `varying vec2 vAt; varying float vShow; uniform vec3 uColor; uniform float uAlpha, uDrops;
void main() {
  float d = length(vAt); if (d > 1.0) discard;
  gl_FragColor = vec4(uColor, uAlpha * vShow * (uDrops > 0.5 ? smoothstep(1.0, 0.7, d) : 0.42 * (1.0 - d) * (1.0 - d) * 1.8));
  #include <colorspace_fragment>
}`
const PANE_VERTEX = 'varying vec2 vAt; void main() { vAt = position.xy; gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0); }'
const PANE_FRAGMENT = `varying vec2 vAt; uniform vec3 uColor; uniform float uTime, uAlpha, uLevel; uniform int uLook;
${NOISE}
mat2 turn(float a) { return mat2(cos(a), -sin(a), sin(a), cos(a)); }
vec3 cloth(int i) { return i == 0 ? vec3(0.82, 0.36, 0.18) : i == 1 ? vec3(0.93, 0.87, 0.78) : i == 2 ? vec3(0.27, 0.42, 0.53) : i == 3 ? vec3(0.9, 0.68, 0.33) : vec3(0.5, 0.53, 0.42); }
void main() {
  vec2 p = vAt; float r = length(p), a = 1.0; vec3 c = uColor;
  if (uLook == 0) {
    c *= 0.8 + 0.5 * noise(vec2(p.x * 2.5, p.y * 2.0 - uTime * 1.2)) - 0.25 * r;
    c = mix(c, vec3(0.62, 0.3, 0.1), step(length((p - vec2(0.0, -0.28)) / vec2(0.5, 0.42)), 1.0) * step(-0.28, p.y));
    c = mix(c, vec3(0.13, 0.05, 0.03), step(abs(p.y + 0.33), 0.05) * step(abs(p.x), 0.85));
  } else if (uLook == 1) {
    float s = floor(uTime / 6.0), k = hash(vec2(s, 3.0));
    c = mix(mix(vec3(0.98, 0.62, 0.3), vec3(0.55, 0.78, 0.86), step(0.5, k)), mix(vec3(0.3, 0.2, 0.42), vec3(0.16, 0.36, 0.62), step(0.4, k)), p.y * 0.5 + 0.5);
    c = mix(c, vec3(1.0, 0.93, 0.76), smoothstep(0.2, 0.17, length((p - vec2(0.7 * sin(uTime * 0.16 + s), 0.25)) * vec2(1.7, 1.0))));
    c = mix(c, vec3(0.32, 0.27, 0.38), step(p.y, 0.75 * noise(vec2(p.x * 2.2 + uTime * 0.18 + s * 7.0, s)) - 0.55));
    c = mix(c, vec3(0.12, 0.17, 0.16), step(p.y, 0.6 * noise(vec2(p.x * 3.1 + uTime * 0.42 + s * 3.0, s + 9.0)) - 0.8));
  } else if (uLook == 2) {
    if (r > 1.0) discard;
    vec2 q = turn(uTime * 2.6 + 1.6 * sin(uTime * 0.7)) * p;
    c = vec3(0.36, 0.34, 0.33) * (1.0 - 0.35 * r) + 0.07 * step(0.9, sin(q.x * 22.0) * sin(q.y * 22.0) + 0.35);
    for (int i = 0; i < 5; i++) {
      float n = float(i) * 1.2566; vec2 o = q - 0.5 * vec2(cos(n), sin(n));
      if (length(o * vec2(1.0, 1.35)) + 0.12 * sin(atan(o.y, o.x) * 3.0 + n) < 0.36) c = cloth(i) * (0.82 + 0.3 * noise(o * 6.0 + n));
    }
    float top = -0.12 + 0.05 * sin(p.x * 5.0 + uTime * 5.0);
    c = mix(c, uColor, uLevel * 0.55 * step(p.y, top)); c = mix(c, vec3(1.0), uLevel * 0.75 * smoothstep(0.09, 0.0, abs(p.y - top)));
    c += 0.16 * smoothstep(0.5, 0.0, length(p - vec2(-0.4, 0.45))); a = smoothstep(1.0, 0.96, r);
  } else if (uLook == 3) {
    c = vec3(0.12, 0.17, 0.2);
    float n = 0.5 + 0.5 * p.x; c = mix(c, vec3(0.9, 0.88, 0.84), step(0.45, fract(n * 7.0)) * step(abs(p.y - 0.18), 0.42) * step(abs(p.x), 0.84) * 0.75);
    float arm = cos(uTime * 4.0); c = mix(c, vec3(0.75, 0.76, 0.77), step(abs(p.y + 0.62), 0.05) * step(abs(p.x), abs(arm) * 0.85));
    float jet = noise(vec2(p.x * 16.0 + arm * 5.0, p.y * 3.0 - uTime * 7.0)); c = mix(c, uColor * 1.35, step(-0.6, p.y) * smoothstep(0.56, 0.74, jet) * 0.85);
  } else if (uLook == 4) {
    float w = fract(r * 2.0 - uTime * 0.9); a = smoothstep(0.32, 0.0, abs(w - 0.5)) * smoothstep(1.0, 0.3, r) * smoothstep(0.1, 0.2, r) * step(p.y, 0.0) * 0.8;
  } else if (uLook == 5) {
    float top = uLevel * 2.0 - 1.0 + 0.04 * sin(p.x * 4.0 + uTime * 3.0); vec2 q = vec2(p.x * 3.0, p.y * 6.0 - uTime * 1.8);
    vec2 cell = floor(q); float bubble = step(length(fract(q) - 0.5), 0.12 + 0.16 * hash(cell)) * step(0.62, hash(cell + 4.0));
    c = mix(uColor * (0.85 + 0.25 * p.x), vec3(1.0), bubble * 0.55 * step(0.01, uTime)); a = step(p.y, top);
  } else if (uLook == 6) {
    c = uColor * (0.95 - 0.35 * r); float t = uTime * 1.6;
    c = mix(c, vec3(0.93, 0.95, 0.96), step(length((p - vec2(0.0, -0.55)) / vec2(0.75, 0.2)), 1.0));
    vec2 cup = p - vec2(0.22 * cos(t), -0.18 + 0.06 * sin(t)); c = mix(c, vec3(0.74, 0.3, 0.16), step(abs(cup.x), 0.2) * step(abs(cup.y), 0.36));
    c = mix(c, vec3(0.74, 0.3, 0.16), step(abs(length((cup - vec2(0.22 * sin(t), 0.0)) / vec2(1.0, 1.6)) - 0.12), 0.035) * step(0.0, sin(t) * sin(t) - 0.02));
  } else if (uLook == 8) {
    float s = floor(uTime / 6.0), k = hash(vec2(s, 3.0)); c = mix(vec3(0.98, 0.72, 0.42), vec3(0.45, 0.68, 0.95), step(0.4, k));
    a = pow(max(0.0, 1.0 - length(vec2(p.x, (p.y - 0.75) * 0.6))), 1.4) * (0.75 + 0.25 * noise(vec2(uTime * 1.7, s)));
  } else if (uLook == 9) {
    if (r > 1.0) discard;
    float blade = smoothstep(0.35, 0.5, 0.5 + 0.5 * sin(atan(p.y, p.x) * 3.0 + r * 1.6 + uTime * 16.0));
    c = mix(vec3(0.09, 0.08, 0.075), vec3(0.46, 0.44, 0.42) * (0.7 + 0.4 * r), blade);
    c = mix(c, vec3(0.62, 0.6, 0.58), step(r, 0.2)); c = mix(c, vec3(0.7, 0.68, 0.66), 0.55 * smoothstep(0.1, 0.03, abs(fract(r * 5.0) - 0.5)));
  } else { a = pow(max(0.0, 1.0 - r), 1.6) * 0.75; }
  gl_FragColor = vec4(c, a * uAlpha);
  #include <colorspace_fragment>
}`

const QUAD = new THREE.PlaneGeometry(2, 2)
const tone = (t: Tone, dark: boolean) => (typeof t === 'number' ? t : t[dark ? 1 : 0])
function flowMesh(f: Flow) {
  const g = new THREE.InstancedBufferGeometry()
  g.index = QUAD.index
  g.setAttribute('position', QUAD.getAttribute('position'))
  g.setAttribute('aSeed', new THREE.InstancedBufferAttribute(Float32Array.from({ length: f.count * 4 }, () => Math.random()), 4))
  g.instanceCount = f.count
  const uniforms = { uFrom: { value: f.from }, uSpread: { value: f.spread }, uTo: { value: f.to }, uTime: { value: 0 }, uSpeed: { value: f.speed }, uSize: { value: f.size }, uDrops: { value: f.jets ? 2 : f.drops ? 1 : 0 }, uLean: { value: new THREE.Vector2() }, uColor: { value: new THREE.Color() }, uAlpha: { value: 0 } }
  const m = new THREE.Mesh(g, new THREE.ShaderMaterial({ vertexShader: FLOW_VERTEX, fragmentShader: FLOW_FRAGMENT, uniforms, transparent: true, depthWrite: false }))
  m.frustumCulled = false
  m.renderOrder = 4
  return m
}
function paneMesh(p: Pane) {
  const uniforms = { uTime: { value: 0 }, uAlpha: { value: 0 }, uLevel: { value: 0 }, uLook: { value: LOOKS.indexOf(p.look) }, uColor: { value: new THREE.Color() } }
  const m = new THREE.Mesh(QUAD, new THREE.ShaderMaterial({ vertexShader: PANE_VERTEX, fragmentShader: PANE_FRAGMENT, uniforms, transparent: true, depthWrite: false }))
  m.position.set(...p.at)
  m.scale.set(p.half[0], p.half[1], 1)
  if (p.flat) m.rotation.x = -Math.PI / 2
  m.renderOrder = 3
  return m
}

interface View { p: Placement; d: Device | undefined; /** Its height above the floor as it was placed. */ height: number; /** Key of Runtime.levels it moves with. */ on: string; mats: PartMaterials; rt: Runtime; levelId: string; dark: boolean; /** Nobody can see it from outside the closed house. */ asleep: boolean }

/** Registers a group as the device itself: it can be dragged, and hangs lower on a wall cut open. */
const known = (rt: Runtime, id: string) => (o: THREE.Object3D | null) => {
  if (!o) return
  rt.objects.set('p:' + id, o)
  return () => void rt.objects.delete('p:' + id)
}
/** What stands before the camera is hidden, with all that moves in it. */
const shown = (o: THREE.Object3D | null): boolean => !o || (o.visible && shown(o.parent))
const touchable = (rt: Runtime) => (o: THREE.Object3D | null) => {
  if (!o) return
  rt.pickables.add(o)
  return () => void rt.pickables.delete(o)
}
const pickOf = (v: View) => ({ pick: { type: 'placement', id: v.p.id }, levelId: v.levelId, out: v.on !== v.levelId })

/** A device with a body of its own, or the moving parts for the furniture it is. */
export function Thing({ stand, track, ...v }: View & { stand: Stand; track?: Track | null }) {
  const { p, d, rt, mats, height, dark, asleep } = v, invalidate = useThree((s) => s.invalidate)
  const { w, d: deep, h } = stand.size, item = stand.item?.id
  const parts = useMemo(() => {
    const { flows = [], panes = [] } = PARTS[p.kind]?.({ w, d: deep, h }, stand.wall) ?? {}
    return [...flows.map((of) => ({ of, mesh: flowMesh(of), show: new Spring(0) })), ...panes.map((of) => ({ of, mesh: paneMesh(of), show: new Spring(0) }))]
  }, [p.kind, w, deep, h, stand.wall])
  useEffect(() => () => parts.forEach(({ mesh }) => (mesh.material.dispose(), mesh.geometry !== QUAD && mesh.geometry.dispose())), [parts])
  // A tap on the furniture is a tap on the device it is.
  useEffect(() => {
    if (!item) return
    rt.hosts.set(item, p.id)
    return () => void rt.hosts.delete(item)
  }, [rt, item, p.id])
  useEffect(() => invalidate())
  const time = useRef(0), globe = useRef<THREE.Mesh>(null), round = useMemo(() => { const known = touchable(rt); return (o: THREE.Mesh | null) => { globe.current = o; return known(o) } }, [rt]), guest = useRef<THREE.Mesh>(null), sits = useRef(new Spring(0))
  useFrame((_, delta) => {
    const fade = rt.levels.get(v.on)?.fade ?? 0, dt = Math.min(delta, 0.08), work = !!d && doing(d) === 'work'
    // What is hidden because it stands before the camera takes along what moves in it.
    const seen = !asleep && fade > 0.004 && rt.objects.get(item ? 'i:' + item : 'p:' + p.id)?.visible !== false
    let moving = false
    if (work && seen && !reducedMotion()) time.current = onward(time.current, dt)
    for (const { of, mesh, show } of parts) {
      if (seen && show.step(d ? of.on(d) : 0, dt, 3)) moving = true
      mesh.visible = seen && show.v > 0.01
      if (!mesh.visible || !d) continue
      // The light of a TV falls onto the floor, however high it hangs and wherever a cut wall has put it.
      if ('look' in of && of.look === 'shine') mesh.position.y = 0.03 - mesh.parent!.position.y - mesh.parent!.parent!.position.y
      const u = mesh.material.uniforms
      u.uTime!.value = time.current
      u.uAlpha!.value = show.v * fade
      u.uColor!.value.set(tone(of.tint?.(d) ?? of.color ?? 0xffffff, dark))
      if ('look' in of) u.uLevel!.value = of.level?.(d) ?? 0
      else {
        const [side, up] = of.swings?.(d) ?? [false, false], a = 0.45 * Math.sin(time.current * 1.1), b = 0.45 * Math.sin(time.current * 0.7)
        // One that stands on the floor blows up from it, not into it.
        ;(u.uLean!.value as THREE.Vector2).set(side ? a : 0, up ? (of.to[1] < 0 ? b : (b - 0.45) / 2) : 0)
      }
    }
    // The spot may have been given to another kind of thing.
    if (globe.current && guest.current) {
      const here = d?.state.status === 'occupied'
      if (d?.state.status === 'cleaning') globe.current.rotation.z = time.current * 1.4
      if (sits.current.step(here ? 1 : 0, dt, 5)) moving = true
      guest.current.visible = sits.current.v > 0.02
      guest.current.scale.setScalar(sits.current.v).multiply(new THREE.Vector3(1, 1 + 0.02 * Math.sin(time.current * 3), 1))
    }
    if (!seen) return
    if (moving) invalidate()
    // A fridge at work stands as still as before.
    else if (work && (parts.length > 0 || p.kind === 'litter_box') && !reducedMotion()) rt.wake()
  })
  const body = item ? null : bodyOf(p.kind, stand.wall, stand.cabinet)
  return (
    <group position={[stand.x, height, stand.z]} rotation-y={facing(stand.rot)} ref={item ? undefined : known(rt, p.id)}>
      <group position-y={stand.y - height}>
        {body && <mesh geometry={body} material={mats.solid} customDepthMaterial={mats.depth} castShadow receiveShadow userData={pickOf(v)} ref={touchable(rt)} />}
        {parts.map(({ mesh }) => <primitive key={mesh.uuid} object={mesh} />)}
        {p.kind === 'litter_box' && <><mesh ref={round} geometry={litterGlobe()} material={mats.solid} position={GLOBE} userData={pickOf(v)} /><mesh ref={guest} geometry={cat()} material={mats.solid} position={[0, 0.05, 0.27]} visible={false} /></>}
        {(p.kind === 'vacuum' || p.kind === 'mower') && <Robot {...v} stand={stand} track={track ?? null} />}
      </group>
    </group>
  )
}

/** It leaves its dock to clean or to mow, waits where it was paused, and drives home. */
function Robot({ d, stand, track, rt, on, mats, asleep, ...v }: View & { stand: Stand; track: Track | null }) {
  const mesh = useRef<THREE.Mesh>(null), invalidate = useThree((s) => s.invalidate)
  const f = heading(stand.rot), dock = { x: stand.x + f.x * DOCKED, y: stand.z + f.y * DOCKED }
  const run = useRef({ at: dock, yaw: 0, path: [] as Pt[], goal: 'home' as 'home' | 'clean' | 'stay', track: null as Track | null, parked: '' })
  useFrame((_, delta) => {
    const r = run.current, now = d && doing(d), away = track && d?.online
    const goal = !away ? 'home' : now === 'work' && !/return/i.test(String(d.state.status)) ? 'clean' : now === 'pause' || now === 'fault' ? 'stay' : 'home'
    const parked = `${dock.x},${dock.y}`
    if (r.track !== track || r.parked !== parked) {
      // Somebody moved the furniture or the dock, or it is seen for the first time: it may already be on its way.
      Object.assign(r, { track, parked, goal, yaw: 0, path: goal === 'home' || !track ? [] : track.loop.slice(Math.floor(track.loop.length * 0.3)) })
      r.at = r.path[0] ?? dock
    } else if (goal !== r.goal && track) {
      if (goal === 'home') r.path = track.home(r.at)
      else if (goal === 'clean' && (r.goal === 'home' || !r.path.length)) r.path = [...r.path, ...track.loop]
      r.goal = goal
    }
    const m = mesh.current!
    // Nobody has seen it drive home: it is there.
    if (asleep || (rt.levels.get(on)?.fade ?? 0) <= 0.004 || !shown(m)) goal === 'home' && now !== 'work' && Object.assign(r, { at: dock, yaw: 0, path: [] })
    else {
      if (reducedMotion()) r.at = goal === 'home' ? dock : r.at
      else if (goal !== 'stay' && r.path.length) {
        // The hub says “docked” by its own clock: then it hurries.
        let left = Math.min(delta, 0.08) * (goal === 'clean' ? 0.55 : d?.state.status === 'docked' ? 1.6 : 0.7)
        while (left > 0 && r.path.length) {
          const to = r.path[0]!, dx = to.x - r.at.x, dy = to.y - r.at.y, far = Math.hypot(dx, dy)
          if (far > 0.01) {
            const want = Math.atan2(dx, dy) + rad(stand.rot), turn = Math.atan2(Math.sin(want - r.yaw), Math.cos(want - r.yaw))
            r.yaw += turn * Math.min(1, delta * 9)
          }
          if (far > left) (r.at = { x: r.at.x + (dx / far) * left, y: r.at.y + (dy / far) * left }), (left = 0)
          else (r.at = to), (left -= far), r.path.shift()
        }
        if (!r.path.length && goal === 'clean') r.path = [...track!.loop]
        if (goal === 'home' && !r.path.length) r.yaw = 0
        rt.wake()
      }
    }
    const x = r.at.x - stand.x, y = r.at.y - stand.z
    m.position.set(x * f.y - y * f.x, 0, x * f.x + y * f.y)
    m.rotation.y = r.yaw
  })
  useEffect(() => touchable(rt)(mesh.current), [rt])
  useEffect(() => invalidate())
  return <mesh ref={mesh} geometry={robotBody(v.p.kind)} material={mats.solid} userData={{ ...pickOf({ ...v, d, rt, on, mats, asleep }), moves: true }} />
}

/** Slats in front of a window or a door, as far down as the device says. */
export function Blinds({ at, level, ...v }: View & { at: NonNullable<ReturnType<typeof coveredOpening>>; level: Level }) {
  const { d, rt } = v, mesh = useRef<THREE.Mesh>(null), invalidate = useThree((s) => s.invalidate)
  // Some tell only whether they are open. What they said before they went away still counts.
  const shut = d ? 1 - (tellsPlace(d) ? gateAt(d) : d.state.on === false ? 0 : 1) : 0, down = useRef(new Spring(shut))
  const o = at.opening, height = Math.max(0.01, Math.min(o.height, level.height - o.sill))
  useEffect(() => invalidate())
  useFrame((_, delta) => {
    const m = mesh.current!, moving = down.current.step(shut, Math.min(delta, 0.05), 2.2)
    const end = o.sill + height, low = end - Math.max(0.07, down.current.v) * height, top = Math.min(end, wallTop(rt, v.on, { x: at.x, y: at.z })) - low
    // A wall cut open takes the upper part of its blinds along.
    m.visible = top > 0.02
    // Held by its upper edge, so that going down does not count as moving away: the camera would follow.
    m.position.y = low + top
    m.scale.set(o.width + 0.08, Math.max(0.02, top), 1)
    if (moving) invalidate()
  })
  useEffect(() => touchable(rt)(mesh.current), [rt])
  return <group position={[at.x, 0, at.z]} rotation-y={facing(at.rot)}><mesh ref={mesh} geometry={slats()} material={v.mats.solid} userData={pickOf(v)} /></group>
}

/** The knob turns, and a light says whether the door is locked. A jammed lock says neither, and it stops half-way. */
export function LockView({ x, z, rot, ...v }: View & { x: number; z: number; rot: number }) {
  const { d, rt } = v, knob = useRef<THREE.Mesh>(null), invalidate = useThree((s) => s.invalidate)
  const to = !d ? 0 : says(d, 'lock', false) ? 1 : says(d, 'lock') ? 0 : 0.5, turned = useRef(new Spring(to))
  useEffect(() => invalidate())
  useFrame((_, delta) => {
    const moving = turned.current.step(to, Math.min(delta, 0.05), 6)
    knob.current!.rotation.z = turned.current.v * (Math.PI / 2)
    if (moving) invalidate()
  })
  return (
    <group position={[x, v.height, z]} rotation-y={facing(rot)} ref={known(rt, v.p.id)}>
      <mesh geometry={deviceModel('lock', v.height)} material={v.mats.solid} userData={pickOf(v)} ref={touchable(rt)} />
      <mesh ref={knob} geometry={lockKnob()} material={v.mats.solid} position={[0, 0.02, 0.07]} />
      <mesh geometry={QUAD} position={[0, -0.05, 0.037]} scale={[0.02, 0.006, 1]}><meshBasicMaterial color={!d?.online ? 0x8a827c : d.state.jammed === true ? 0xd8412f : [0x7fc08a, 0x8a827c, 0xf0834f][to * 2]} toneMapped={false} /></mesh>
    </group>
  )
}

const DROPS = [0, 1, 2, 3, 4, 5]
/** The lever turns with the water, and what the meter in it counts runs through the pipe. It stops half-way while nobody knows whether it is open. */
export function ValveView({ x, z, rot, ...v }: View & { x: number; z: number; rot: number }) {
  const { d, rt, asleep } = v, handle = useRef<THREE.Mesh>(null), water = useRef<THREE.Group>(null), time = useRef(0), invalidate = useThree((s) => s.invalidate)
  const open = (!!d && isOn(d)) || (d?.state.on === undefined && Number(d?.state.position) > 0), unknown = !!d && !open && typeof d.state.on !== 'boolean' && typeof d.state.position !== 'number', to = open ? 1 : unknown ? 0.5 : 0, turned = useRef(new Spring(to))
  // Without a meter nobody knows whether a tap behind it is open: then the water stands.
  const runs = !!d?.online && open && Number(d.state.flow) > 0
  useEffect(() => invalidate())
  useFrame((_, delta) => {
    const dt = Math.min(delta, 0.05), moving = turned.current.step(to, dt, 3.5)
    handle.current!.rotation.z = (1 - turned.current.v) * (Math.PI / 2)
    const flows = runs && !asleep && shown(handle.current) && (rt.levels.get(v.on)?.fade ?? 0) > 0.004 && !reducedMotion()
    if (flows) time.current += dt
    water.current!.visible = open && !!d?.online
    water.current!.children.forEach((m, i) => (m.position.x = (((i / DROPS.length + time.current * 0.5) % 1) - 0.5) * 0.32))
    if (moving) invalidate()
    else if (flows) rt.wake()
  })
  return (
    <group position={[x, v.height, z]} rotation-y={facing(rot)} ref={known(rt, v.p.id)}>
      <mesh geometry={valvePipe()} material={v.mats.solid} userData={pickOf(v)} ref={touchable(rt)} />
      <mesh ref={handle} geometry={lever()} material={v.mats.solid} position={LEVER} />
      <group ref={water}>{DROPS.map((i) => <mesh key={i} geometry={QUAD} position={[0, 0, 0.0595]} scale={[0.014, 0.0045, 1]}><meshBasicMaterial color={0x5fb6dc} toneMapped={false} /></mesh>)}</group>
      <mesh geometry={QUAD} position={[0, -0.028, 0.0765]} scale={[0.02, 0.006, 1]}><meshBasicMaterial color={!d?.online || unknown ? 0x8a827c : open ? 0x5fb6dc : 0xf0834f} toneMapped={false} /></mesh>
    </group>
  )
}

/** Draws the next frame for whatever is at work, at a calm pace and only while the house is in sight. */
export function Ticker({ rt }: { rt: Runtime }) {
  const { gl, invalidate } = useThree()
  useEffect(() => {
    let seen = true, timer = 0
    rt.wake = () => { if (seen && !timer) timer = window.setTimeout(() => ((timer = 0), invalidate()), 30) }
    const watch = new IntersectionObserver(([e]) => ((seen = e!.isIntersecting), seen && invalidate()))
    watch.observe(gl.domElement)
    return () => (watch.disconnect(), clearTimeout(timer), void (rt.wake = () => {}))
  }, [gl, invalidate, rt])
  return null
}
