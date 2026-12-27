// A small physical model and a marker icon for every kind of device.
import * as THREE from 'three'
import type { DeviceKind, Placement } from '../lib/types'
import { Builder, PAL } from './build'
import { bodyAt, LEVER, leverBody, valveBody } from './things'
import { table } from '../lib/table'

// Origin at the anchor point; wall devices have their back on the wall and face +z. `height` is the anchor's height above the floor, or 0 on a roof.
// Appliances are bigger than their anchor: see things.ts.
const MODELS: Partial<Record<DeviceKind, (b: Builder, height: number) => void>> = table({
  weather: (b, h) => {
    // Right on what it stands on, as on a roof, it brings a short mast along.
    const up = h ? 0 : 0.5
    b.cyl(0.025, 0.03, h || up, 0, -h, 0, PAL.metal, 8).cyl(0.09, 0.11, 0.16, 0, up, 0, PAL.white, 10)
    b.box(0.5, 0.02, 0.02, 0, up + 0.24, 0, PAL.metal).cyl(0.01, 0.01, 0.1, 0, up + 0.16, 0, PAL.metal, 6)
    for (const x of [-0.25, 0.25]) b.ball(0.045, 0.045, 0.045, x, up + 0.25, 0, PAL.dark, 0)
  },
  climate_sensor: (b) => b.box(0.08, 0.08, 0.025, 0, -0.04, 0.0125, PAL.white),
  camera: (b, h) => {
    // On a roof it stands on a post.
    const up = h ? 0 : 0.35
    if (up) b.cyl(0.02, 0.05, up, 0, 0, 0.05, PAL.metal, 8)
    b.box(0.07, 0.07, 0.1, 0, up - 0.035, 0.05, PAL.metal).box(0.1, 0.1, 0.22, 0, up - 0.1, 0.16, PAL.white, [0.3, 0, 0]).cyl(0.035, 0.035, 0.03, 0, up - 0.085, 0.37, PAL.black, 10, [Math.PI / 2 + 0.3, 0, 0])
  },
  plug: (b) => b.box(0.085, 0.085, 0.02, 0, -0.042, 0.01, PAL.white).cyl(0.028, 0.028, 0.012, 0, 0, 0.02, PAL.steel, 10, [Math.PI / 2, 0, 0]),
  light: (b, h) => {
    if (h > 2) b.cyl(0.006, 0.006, 0.3, 0, 0.05, 0, PAL.dark, 6).cyl(0.07, 0.2, 0.16, 0, -0.1, 0, PAL.linen, 12)
    // The least ones stand on a table or a counter.
    else if (h > 0.6) b.cyl(0.14, 0.16, 0.03, 0, -h, 0, PAL.dark, 12).cyl(0.012, 0.012, h - 0.2, 0, -h, 0, PAL.dark, 6).cyl(0.13, 0.2, 0.26, 0, -0.2, 0, PAL.linen, 12)
    else b.cyl(0.07, 0.08, 0.02, 0, -h, 0, PAL.dark, 10).cyl(0.012, 0.012, Math.max(0.02, h - 0.14), 0, -h, 0, PAL.dark, 6).cyl(0.09, 0.14, 0.18, 0, -0.16, 0, PAL.linen, 12)
  },
  switch: (b) => b.box(0.085, 0.085, 0.012, 0, -0.042, 0.006, PAL.white).box(0.04, 0.06, 0.008, 0, -0.03, 0.016, PAL.steel),
  thermostat: (b) => b.cyl(0.05, 0.05, 0.03, 0, 0, 0, PAL.white, 16, [Math.PI / 2, 0, 0]).cyl(0.035, 0.035, 0.005, 0, 0, 0.03, PAL.dark, 16, [Math.PI / 2, 0, 0]),
  motion: (b) => b.ball(0.05, 0.05, 0.045, 0, 0, 0.02, PAL.white).box(0.05, 0.05, 0.02, 0, -0.025, 0.01, PAL.steel),
  contact: (b) => b.box(0.028, 0.08, 0.022, -0.02, -0.04, 0.011, PAL.white).box(0.014, 0.045, 0.016, 0.012, -0.022, 0.008, PAL.white),
  leak: (b) => b.cyl(0.04, 0.045, 0.025, 0, 0, 0, PAL.white, 12).cyl(0.012, 0.012, 0.004, 0, 0.025, 0, PAL.water, 8),
  smoke: (b) => b.cyl(0.06, 0.065, 0.04, 0, -0.04, 0, PAL.white, 14).cyl(0.02, 0.02, 0.008, 0, -0.048, 0, PAL.steel, 8),
  gas_leak: (b) => b.box(0.1, 0.13, 0.04, 0, -0.065, 0.02, PAL.white).cyl(0.03, 0.03, 0.006, 0, 0.015, 0.042, PAL.dark, 14, [Math.PI / 2, 0, 0]).box(0.03, 0.008, 0.004, 0, -0.045, 0.041, PAL.terracotta),
  lock: (b) => b.box(0.065, 0.15, 0.035, 0, -0.075, 0.0175, PAL.dark).cyl(0.025, 0.025, 0.03, 0, 0.02, 0.035, PAL.metal, 12, [Math.PI / 2, 0, 0]),
  cover: (b) => b.box(0.9, 0.09, 0.09, 0, -0.045, 0.045, PAL.white),
  gate: (b) => b.box(0.34, 0.2, 0.16, 0, -0.1, 0.08, PAL.dark).box(0.26, 0.02, 0.01, 0, -0.04, 0.16, PAL.steel).cyl(0.045, 0.05, 0.07, 0, 0.1, 0.08, PAL.terracotta, 14),
  meter: (b) => b.box(0.22, 0.32, 0.1, 0, -0.16, 0.05, PAL.steel).box(0.14, 0.07, 0.01, 0, 0.02, 0.1, PAL.dark),
  water_meter: (b) => b.cyl(0.013, 0.013, 0.26, -0.13, 0, 0.045, PAL.steel, 10, [0, 0, -Math.PI / 2]).cyl(0.045, 0.05, 0.07, 0, 0, 0.02, PAL.white, 20, [Math.PI / 2, 0, 0]).cyl(0.034, 0.034, 0.006, 0, 0, 0.09, PAL.water, 20, [Math.PI / 2, 0, 0]),
  valve: (b) => leverBody(valveBody(b), ...LEVER),
  gas_meter: (b) => {
    for (const x of [-0.07, 0.07]) b.cyl(0.013, 0.013, 0.14, x, 0.1, 0.07, PAL.terracotta, 10)
    b.box(0.24, 0.24, 0.13, 0, -0.14, 0.075, PAL.white).box(0.13, 0.05, 0.01, 0, -0.01, 0.142, PAL.dark)
  },
  solar: (b) => b.box(0.36, 0.46, 0.14, 0, -0.23, 0.07, PAL.white).box(0.14, 0.06, 0.01, 0, 0.08, 0.14, PAL.dark),
  battery: (b) => b.box(0.1, 0.06, 0.03, 0, -0.03, 0, PAL.dark),
  ev_charger: (b) => b.box(0.22, 0.34, 0.11, 0, -0.17, 0.055, PAL.white).box(0.1, 0.1, 0.012, 0, 0, 0.11, PAL.dark),
  other: (b) => b.box(0.07, 0.07, 0.07, 0, -0.035, 0, PAL.steel),
})

/** A lamp outdoors: a lantern on a wall or a fence, or on a post. On a wall in a room it looks the same. */
const LANTERNS: Record<Placement['anchor']['type'], (b: Builder, height: number) => void> = {
  wall: (b) => b.box(0.1, 0.18, 0.02, 0, -0.09, 0.01, PAL.dark).box(0.03, 0.03, 0.13, 0, 0.1, 0.075, PAL.dark)
    .cyl(0.065, 0.065, 0.02, 0, -0.13, 0.14, PAL.dark, 8).cyl(0.075, 0.055, 0.17, 0, -0.11, 0.14, PAL.linen, 8).cyl(0.02, 0.105, 0.07, 0, 0.06, 0.14, PAL.dark, 8),
  point: (b, h) => b.cyl(0.1, 0.12, 0.04, 0, -h, 0, PAL.dark, 12).cyl(0.025, 0.03, Math.max(0.02, h - 0.2), 0, -h, 0, PAL.dark, 8)
    .cyl(0.07, 0.05, 0.03, 0, -0.2, 0, PAL.dark, 12).cyl(0.085, 0.065, 0.2, 0, -0.17, 0, PAL.linen, 12).cyl(0.02, 0.13, 0.07, 0, 0.03, 0, PAL.dark, 12),
}

const cache = new Map<string, THREE.BufferGeometry>()
/** `outside`: what it is fixed to, for a device outdoors or on any wall. Shared geometry. Lights, weather stations and what stands on the floor depend on their height. */
export function deviceModel(kind: DeviceKind, height: number, outside?: Placement['anchor']['type']): THREE.BufferGeometry {
  const h = kind === 'light' || kind === 'weather' ? Math.round(height * 20) / 20 : kind === 'camera' ? Number(height > 0) : MODELS[kind] ? 0 : Math.round(height * 100) / 100
  const lantern = kind === 'light' && outside, key = `${kind}:${h}:${lantern || ''}`
  let g = cache.get(key)
  if (!g) {
    // A new device held over the house takes every height on its way. What is still shown is sent to the graphics card again.
    if (cache.size > 300) cache.forEach((old) => old.dispose()), cache.clear()
    const b = new Builder(), make = lantern ? LANTERNS[lantern] : MODELS[kind]
    make?.(b, h)
    cache.set(key, (g = make ? b.build() : (bodyAt(kind, h) ?? deviceModel('other', height))))
  }
  return g
}

/** 24 × 24 line icons, drawn with a 1.8 px round stroke. */
export const ICONS: Record<DeviceKind | 'home', string> = table({
  weather: 'M7 19h9.5a4 4 0 0 0 .6-7.95A5.5 5.5 0 0 0 6.4 12.3 3.4 3.4 0 0 0 7 19ZM12 2v1.5M5 4.5l1 1M19 4.5l-1 1',
  climate_sensor: 'M10 13.5V5a2 2 0 1 1 4 0v8.5a4 4 0 1 1-4 0ZM12 9v8',
  camera: 'M3.5 8h11v8h-11zM14.5 11l6-3v8l-6-3',
  plug: 'M9 3v5M15 3v5M6 8h12v3a6 6 0 0 1-12 0ZM12 17v4',
  light: 'M9.5 18h5M10.5 21h3M12 3a6 6 0 0 0-3.6 10.8c.7.5 1.1 1.3 1.1 2.2h5c0-.9.4-1.7 1.1-2.2A6 6 0 0 0 12 3Z',
  switch: 'M6.5 3h11v18h-11zM10 8h4v8h-4zM12 10v1',
  thermostat: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18ZM12 12l3.5-3.5M12 6.5v1M6.5 12h1M17.5 12h-1',
  motion: 'M12 14a2 2 0 1 0 0-4 2 2 0 0 0 0 4ZM7.5 7.5a6.4 6.4 0 0 0 0 9M16.5 7.5a6.4 6.4 0 0 1 0 9M4.6 5a10 10 0 0 0 0 14M19.4 5a10 10 0 0 1 0 14',
  contact: 'M6 21V4h9v17M4 21h16M12 12v1.5M18.5 8v6',
  leak: 'M12 3s6 6.5 6 11a6 6 0 0 1-12 0c0-4.5 6-11 6-11ZM9.5 14.5a2.5 2.5 0 0 0 2.5 2.5',
  smoke: 'M3 8h18M5.5 8a6.5 6.5 0 0 0 13 0M9 18c0 1.400 1.400 1.400 1.400 2.800M13.600 18c0 1.400 1.400 1.400 1.400 2.800',
  gas_leak: 'M3 9h10.500a2.500 2.500 0 1 0-2.300-3.500M3 13h15a2.700 2.700 0 1 1-2.500 3.700M3 17h7.500a2 2 0 1 1-1.800 2.900',
  lock: 'M7.5 11V8a4.5 4.5 0 0 1 9 0v3M5 11h14v9.5H5zM12 15v2',
  cover: 'M4 4h16M6 4v15h12V4M6 9h12M6 14h12M12 19v2',
  gate: 'M3 21V9l9-5 9 5v12M7 21v-9h10v9M7 15h10M7 18h10',
  meter: 'M4 18a8 8 0 1 1 16 0ZM12 18l4-6.5M7 18v-1M17 18v-1',
  water_meter: 'M12 4a8 8 0 1 0 0 16 8 8 0 0 0 0-16ZM1.500 12H4M20 12h2.500M12 8.500s2.500 2.600 2.500 4.400a2.500 2.500 0 0 1-5 0c0-1.800 2.500-4.400 2.500-4.400Z',
  gas_meter: 'M12 3c.4 3.400 5.500 5.200 5.500 10.500a5.500 5.500 0 0 1-11 0c0-2.200 1-3.600 2.200-4.600.2 1.600 1 2.500 2 2.800C10 8.500 10.500 5.200 12 3Z',
  solar: 'M6 5h12l3 12H3ZM12 5v12M4.5 11h15M12 17v3.5M9 20.5h6',
  battery: 'M6 7h12v13.5H6zM10 4h4v3h-4zM12.5 10l-2.5 4h4l-2.5 4',
  ev_charger: 'M5 21V5a2 2 0 0 1 2-2h5a2 2 0 0 1 2 2v16M3 21h13M14 11h1.5a2 2 0 0 1 2 2v3a1.5 1.5 0 0 0 3 0V9l-3-3M10 7.5 8 11.5h3l-2 4',
  heater: 'M5 6h14v11H5zM8.500 6v11M12 6v11M15.500 6v11M6.500 17v3M17.500 17v3',
  ac: 'M3 5h18v7H3zM6 9h12M7 15c0 2-1.500 2-1.500 4M12 15v4.500M17 15c0 2 1.500 2 1.500 4',
  boiler: 'M7 4.500h10a1.500 1.500 0 0 1 1.500 1.500v11a1.500 1.500 0 0 1-1.500 1.500H7A1.500 1.500 0 0 1 5.500 17V6A1.500 1.500 0 0 1 7 4.500ZM9 18.500V21M15 18.500V21M12 8s2 2.100 2 3.600a2 2 0 0 1-4 0C10 10.100 12 8 12 8Z',
  heat_pump: 'M3 6h18v12H3zM5.500 18v2M18.500 18v2M9.500 16.500a4.500 4.500 0 1 0 0-9 4.500 4.500 0 0 0 0 9ZM9.500 12V7.500M9.500 12l3.900 2.200M9.500 12l-3.900 2.200M17 9.500h1.500M17 12h1.500M17 14.500h1.500',
  valve: 'M2 15h5M17 15h5M7 11.500h10v7H7zM12 11.500V6M8 6h8',
  dehumidifier: 'M11 4s5 5.500 5 9.500a5 5 0 0 1-10 0C6 9.500 11 4 11 4ZM18 5v5M20.500 7.500 18 10l-2.500-2.500',
  freshener: 'M8 10h7v10.500H8zM9.500 10V7h4v3M13.500 7h-2V4.500h3M18 4h.010M20.500 6h.010M18 8h.010M20.500 3h.010',
  vacuum: 'M12 3.500a8.500 8.500 0 1 0 0 17 8.500 8.500 0 0 0 0-17ZM12 9.500a2.500 2.500 0 1 0 0 5 2.500 2.500 0 0 0 0-5ZM6 6.500c3.500-1.600 8.500-1.600 12 0',
  washer: 'M5 3h14v18H5zM12 18a4.500 4.500 0 1 0 0-9 4.500 4.500 0 0 0 0 9ZM8 6h2M8 13.500c1.500-1.200 2.700 1.200 4 0s2.500-1.200 4 0',
  dryer: 'M5 3h14v18H5zM12 18a4.500 4.500 0 1 0 0-9 4.500 4.500 0 0 0 0 9ZM8 6h2M10.700 11.500c-1 1.400 1 2.600 0 4M13.300 11.500c-1 1.400 1 2.600 0 4',
  dishwasher: 'M5 3h14v18H5zM5 7.500h14M8 5.300h.010M11 5.300h.010M8 18v-2.500a4 4 0 0 1 8 0V18ZM12 9.500v2',
  stove: 'M5 3h14v18H5zM5 8h14M8 5.500h.010M12 5.500h.010M16 5.500h.010M8 11.500h8v6H8z',
  microwave: 'M3 6h18v12H3zM16 6v12M6 9h7v6H6zM18.500 9.500h.010M18.500 12h.010M18.500 14.500h.010',
  coffee_machine: 'M5 10h11v5a4.500 4.500 0 0 1-4.500 4.500h-2A4.500 4.500 0 0 1 5 15ZM16 11.500h1.500a2.500 2.500 0 0 1 0 5H16M8.500 7c0-1.500 1-1.500 1-3M12.500 7c0-1.500 1-1.500 1-3',
  planter: 'M7 14h10l-1.200 6.500H8.200ZM12 14V9M12 10C12 6.500 9.500 5 6 5c0 3.500 2 5 6 5ZM12 9c0-3 2-5 5.500-5 0 3.500-2 5-5.500 5Z',
  feeder: 'M4 14h16l-2 5.500H6ZM8 11h.010M12 10h.010M16 11h.010M10 7.500h.010M14 7.500h.010M12 4.500h.010',
  litter_box: 'M6 20V9L5 4l4 2.500h6L19 4l-1 5v11ZM9.500 11.500h.010M14.500 11.500h.010M12 14v1M9.500 16.500c1.500 1 3.500 1 5 0',
  mower: 'M2.500 15.500C2.500 11 5.500 8.500 10 8.500c4 0 6.500 2.500 6.500 7M8.700 16.500h4.600M6 19a2.700 2.700 0 1 0 0-5.400A2.700 2.700 0 0 0 6 19ZM15 19a1.700 1.700 0 1 0 0-3.400 1.700 1.700 0 0 0 0 3.400ZM10 8.500V6.500M20 19c0-2-.500-3.500-1.500-4.500M20 19c0-3.500.500-5.500 1.500-7',
  sprinkler: 'M12 21v-7M9 21h6M9.500 14h5M12 11V9.500M9.500 11 6.500 7M14.500 11l3-4M12 6V4.500M4.500 11 3 9.500M19.500 11 21 9.500',
  tv: 'M3 5h18v12H3zM8 21h8M12 17v4',
  media: 'M7 3h10v18H7zM12 17.500a3 3 0 1 0 0-6 3 3 0 0 0 0 6ZM12 7.500h.010',
  appliance: 'M6 3h12v18H6zM6 9.500h12M9 6v1M9 12.500v3',
  other: 'M12 3l8 4.5v9L12 21l-8-4.5v-9ZM12 12l8-4.5M12 12v9M12 12L4 7.5',
  home: 'M4 11l8-7 8 7M6 9.5V20h12V9.5M10 20v-5h4v5',
})
