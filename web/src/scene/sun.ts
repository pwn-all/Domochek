// Light for a time of day: where it comes from, how warm it is, what the sky does.
import * as THREE from 'three'

const lerp = (a: number, b: number, t: number) => a + (b - a) * t
const clamp01 = (t: number) => Math.min(1, Math.max(0, t))
const rad = (d: number) => (d * Math.PI) / 180

/** The shorter way round from one bearing to another, -180…180, after however many days. */
export const shortWay = (from: number, to: number) => ((((to - from) % 360) + 540) % 360) - 180

/** Unit vector towards a compass bearing at an altitude, in scene axes (plan-up is -z and points at `northDeg`). */
export function skyVector(azimuth: number, altitude: number, northDeg: number): [number, number, number] {
  const a = rad(azimuth - northDeg), h = rad(altitude)
  return [Math.sin(a) * Math.cos(h), Math.sin(h), -Math.cos(a) * Math.cos(h)]
}

export interface Sky {
  /** Towards the sun by day, towards the moon at night. */
  dir: [number, number, number]
  color: THREE.Color
  intensity: number
  hemiSky: THREE.Color
  hemiGround: THREE.Color
  hemi: number
  /** How clear shadows are, 0…1. */
  shade: number
  /** 0 by day … 1 in full night. */
  night: number
}

// Altitude keyframes: night, dusk, golden hour, day.
const DAY = [
  { alt: 3, color: 0xffdcc2, intensity: 1.9, sky: 0xf6eee8, ground: 0xbdb0a6, hemi: 2.7 },
  { alt: 28, color: 0xfff8f0, intensity: 3.1, sky: 0xf1eeec, ground: 0xcbc4bc, hemi: 2.0 },
]
const NIGHT = [
  { alt: -12, color: 0xcdc9d2, intensity: 1.05, sky: 0x74727a, ground: 0x352f2c, hemi: 1.1 },
  { alt: -4, color: 0xc2bccb, intensity: 0, sky: 0x9a8f92, ground: 0x4d423d, hemi: 1.6 },
]
// On a light page a house in the dark looks like a hole: there the evening only softens the light, and the lamps still show.
const EVENING = [
  { alt: -12, color: 0xf3e6da, intensity: 1.5, sky: 0xd9cfc8, ground: 0x9c8e85, hemi: 2.2 },
  { alt: -4, color: 0xf3e0d2, intensity: 0, sky: 0xe2d4cb, ground: 0xa5968c, hemi: 2.7 },
]

export function skyAt(sun: { azimuth: number; altitude: number }, northDeg: number, dark: boolean, /** How much of the sky they cover, 0…1. */ clouds = 0): Sky {
  const alt = sun.altitude, KEYS = [...(dark ? NIGHT : EVENING), ...DAY]
  const next = KEYS.findIndex((k) => alt < k.alt)
  const i = next < 0 ? KEYS.length - 1 : Math.max(1, next)
  const a = KEYS[i - 1]!, b = KEYS[i]!
  const t = clamp01((alt - a.alt) / (b.alt - a.alt))
  const mix = (p: number, q: number) => new THREE.Color(p).lerp(new THREE.Color(q), t)
  // The light swaps from sun to moon while its intensity passes through zero at -4°; a low sun is lifted: in winter its shadows would reach many times the size of the house.
  const dir = alt > -4 ? skyVector(sun.azimuth, Math.max(alt, 38), northDeg) : skyVector(sun.azimuth + 150, 42, northDeg)
  return {
    dir, color: mix(a.color, b.color), intensity: lerp(a.intensity, b.intensity, t) * (1 - 0.75 * clouds),
    hemiSky: mix(a.sky, b.sky).lerp(new THREE.Color(0xd9e0e6), 0.5 * clouds), hemiGround: mix(a.ground, b.ground), hemi: lerp(a.hemi, b.hemi, t),
    shade: 1 - 0.7 * clouds,
    night: clamp01((2 - alt) / 10),
  }
}
