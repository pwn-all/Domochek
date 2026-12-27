// Pictures of devices for cards: the models of the 3D house, only rounder, photographed once and kept as images.
import * as THREE from 'three'
import type { DeviceKind } from '../lib/types'
import { Builder, PAL } from './build'
import { deviceModel } from './devices'
import { table } from '../lib/table'

const FRONT = Math.PI / 2
const disc = (b: Builder, r: number, h: number, y: number, z: number, hex: number, r2 = r) => b.cyl(r, r2, h, 0, y, z, hex, 64, [FRONT, 0, 0])

/** Kinds that deserve more than their few-pixel model in the house. Same frame: front at +z. */
const STUDIO: Partial<Record<DeviceKind, (b: Builder) => void>> = table({
  light: (b) => {
    for (const a of [0.4, 2.5, 4.6]) b.cyl(0.018, 0.024, 1.5, Math.cos(a) * 0.36, 0, Math.sin(a) * 0.36, PAL.woodDark, 16, [-Math.sin(a) * 0.235, 0, Math.cos(a) * 0.235])
    b.cyl(0.05, 0.05, 0.07, 0, 1.42, 0, PAL.black, 24).cyl(0.36, 0.42, 0.46, 0, 1.46, 0, PAL.linen, 64).cyl(0.03, 0.03, 0.05, 0, 1.92, 0, PAL.black, 16)
  },
  plug: (b) => {
    disc(b, 0.5, 0.28, 0, 0, PAL.white, 0.54)
    disc(b, 0.4, 0.02, 0, 0.27, PAL.steel)
    disc(b, 0.36, 0.02, 0, 0.275, PAL.cream)
    for (const x of [-0.12, 0.12]) b.cyl(0.035, 0.035, 0.02, x, 0, 0.29, PAL.black, 24, [FRONT, 0, 0])
  },
  camera: (b) => {
    b.cyl(0.2, 0.24, 0.05, 0, -0.62, 0, PAL.steel, 48).cyl(0.045, 0.045, 0.4, 0, -0.6, 0, PAL.metal, 24).ball(0.4, 0.4, 0.4, 0, 0, 0, PAL.white, 5)
    disc(b, 0.3, 0.1, 0, 0.29, PAL.black, 0.33)
    disc(b, 0.15, 0.03, 0, 0.38, PAL.dark)
    disc(b, 0.08, 0.03, 0, 0.4, PAL.glassDark)
  },
  gate: (b) => {
    b.box(1.3, 0.14, 0.3, 0, 0.42, 0, PAL.dark)
    for (const x of [-0.6, 0.6]) b.box(0.1, 0.92, 0.3, x, -0.5, 0, PAL.dark)
    for (let i = 0; i < 4; i++) b.box(1.08, 0.2, 0.08, 0, -0.3 + i * 0.22 - 0.08 * i * 0.4, 0, i ? PAL.white : PAL.steel)
    b.cyl(0.06, 0.07, 0.1, 0, 0.56, 0, PAL.terracotta, 32)
  },
  thermostat: (b) => {
    disc(b, 0.5, 0.16, 0, 0, PAL.white, 0.52)
    disc(b, 0.4, 0.02, 0, 0.155, PAL.black)
    disc(b, 0.4, 0.02, 0, 0.15, PAL.terracotta, 0.43)
  },
  climate_sensor: (b) => {
    disc(b, 0.48, 0.18, 0, 0, PAL.white, 0.5)
    disc(b, 0.33, 0.02, 0, 0.17, PAL.cream)
    disc(b, 0.03, 0.02, -0.2, 0.185, PAL.terracotta)
  },
  smoke: (b) => {
    disc(b, 0.5, 0.2, 0, 0, PAL.white, 0.54)
    disc(b, 0.36, 0.06, 0, 0.18, PAL.cream, 0.42)
    disc(b, 0.1, 0.03, 0, 0.23, PAL.steel)
  },
  motion: (b) => {
    disc(b, 0.42, 0.12, 0, 0, PAL.white, 0.46)
    b.ball(0.33, 0.33, 0.3, 0, 0, 0.12, PAL.cream, 5)
  },
  contact: (b) => {
    for (const x of [-0.47, 0.47]) b.box(0.07, 1.6, 0.12, x, -0.8, 0, PAL.cream)
    b.box(1.01, 0.07, 0.12, 0, 0.8, 0, PAL.cream)
    b.at(-0.42, 0, 0, -0.75).box(0.82, 1.56, 0.05, 0.42, -0.79, 0, PAL.white).cyl(0.02, 0.02, 0.13, 0.7, -0.05, 0.07, PAL.terracotta, 24, [0, 0, FRONT]).ball(0.032, 0.032, 0.032, 0.75, -0.05, 0.05, PAL.terracotta, 3)
  },
  lock: (b) => b.box(0.5, 1.1, 0.16, 0, -0.55, 0, PAL.dark).cyl(0.17, 0.17, 0.1, 0, 0.22, 0.08, PAL.steel, 48, [FRONT, 0, 0]).box(0.05, 0.16, 0.05, 0, 0.14, 0.17, PAL.terracotta),
  switch: (b) => b.box(0.9, 0.9, 0.1, 0, -0.45, 0, PAL.white).box(0.42, 0.66, 0.06, 0, -0.33, 0.07, PAL.cream, [0.06, 0, 0]).box(0.2, 0.02, 0.02, 0, 0.18, 0.1, PAL.terracotta),
  vacuum: (b) => {
    disc(b, 0.5, 0.16, 0, -0.08, PAL.white, 0.52)
    disc(b, 0.43, 0.02, 0, 0.075, PAL.steel)
    b.cyl(0.13, 0.13, 0.07, 0, 0.12, 0.09, PAL.black, 48, [FRONT, 0, 0]).cyl(0.045, 0.045, 0.02, 0, -0.2, 0.09, PAL.terracotta, 32, [FRONT, 0, 0])
  },
  media: (b) => b.cyl(0.36, 0.4, 0.95, 0, -0.5, 0, PAL.dark, 64).cyl(0.34, 0.36, 0.03, 0, 0.45, 0, PAL.black, 64).cyl(0.1, 0.1, 0.01, 0, 0.48, 0, PAL.terracotta, 40),
})

const SIZE = 320
const done = new Map<DeviceKind, string>()
let studio: { gl: THREE.WebGLRenderer; scene: THREE.Scene; camera: THREE.PerspectiveCamera; mesh: THREE.Mesh } | null | undefined

function open() {
  try {
    const gl = new THREE.WebGLRenderer({ alpha: true, antialias: true })
    gl.setSize(SIZE, SIZE, false)
    gl.toneMapping = THREE.NeutralToneMapping
    const scene = new THREE.Scene(), key = new THREE.DirectionalLight(0xfff1e4, 3), rim = new THREE.DirectionalLight(0xffd9c2, 1.1)
    key.position.set(-2, 3, 3)
    rim.position.set(3, 1, -2)
    const mesh = new THREE.Mesh(new THREE.BufferGeometry(), new THREE.MeshStandardMaterial({ vertexColors: true, roughness: 0.62 }))
    scene.add(new THREE.HemisphereLight(0xffffff, 0xb9aca2, 1.7), key, rim, mesh)
    return { gl, scene, camera: new THREE.PerspectiveCamera(24, 1, 0.01, 100), mesh }
  } catch {
    // No WebGL: cards show the plain icon instead.
    return null
  }
}

export function portrait(kind: DeviceKind): string | null {
  const ready = done.get(kind)
  if (ready) return ready
  studio ??= open()
  if (!studio) return null
  const { gl, scene, camera, mesh } = studio, special = STUDIO[kind], b = new Builder()
  special?.(b)
  const g = special ? b.build() : deviceModel(kind, 1)
  g.computeBoundingSphere()
  const { center, radius } = g.boundingSphere!
  const away = radius / Math.sin(THREE.MathUtils.degToRad(12)) * 0.96
  camera.position.set(0.5, 0.3, 1).normalize().multiplyScalar(away).add(center)
  camera.lookAt(center)
  mesh.geometry = g
  gl.render(scene, camera)
  // shortcut: read back at once and kept as text, about 20 KB a kind; use blobs if there are ever hundreds of kinds.
  const url = gl.domElement.toDataURL('image/png')
  if (special) g.dispose()
  done.set(kind, url)
  return url
}
