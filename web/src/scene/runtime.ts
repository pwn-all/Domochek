// Mutable state shared by the canvas and the DOM overlay between React renders: what is animating right now.
import { useThree } from '@react-three/fiber'
import { useCallback } from 'react'
import * as THREE from 'three'
import type { Id, Pt } from '../lib/types'
import { NEVER, topAt } from './close'

// shortcut: @react-three/fiber 9 makes a THREE.Clock for itself, which three calls deprecated; this goes with fiber 10
THREE.setConsoleFunction((type, message, ...more) => { if (!String(message).startsWith('THREE.Clock:')) console[type](message, ...more) })

/** A point `h` above the floor of a level, or above one of the other keys of Runtime.levels. */
export interface Spot { levelId: Id; x: number; h: number; z: number; /** It hangs on a wall. */ wall?: boolean }

export interface Runtime {
  /** Per level: current height of its floor, visibility 0…1 and the height its walls reach. Roofs are in here too, as 'roof:<index>', and what is outdoors: 'yard:<level>' stands on the ground, 'face:<level>' hangs on the outside. */
  levels: Map<string, { y: number; fade: number; top: number; /** Highest place on its walls, also while they are cut open. */ limit?: number; /** It is the one looked into, so its walls make way for the camera. */ near?: boolean }>
  /** Which walls are lowered now, see close.ts. */
  near: THREE.Vector4
  /** Meshes a tap can land on; userData.pick says what they are, userData.cut marks walls (and `opening` what fills their doors and windows), userData.roof is the index of a roof. */
  pickables: Set<THREE.Object3D>
  /** Models by 'i:<item id>' or 'p:<placement id>', moved directly while dragged. */
  objects: Map<string, THREE.Object3D>
  /** Furniture that is a device: item id → placement id. */
  hosts: Map<Id, Id>
  /** Something is at work and wants the next frame. */
  wake: () => void
  /** Marker and label elements by key, with where their anchor was last drawn. */
  els: Map<string, HTMLElement>
  screen: Map<string, { x: number; y: number; /** Half the width of a chip; a dot lies beneath the others. */ half?: number }>
  /** Where each marker or label is anchored. */
  points: Map<string, Spot>
  /** World position of the marker being dragged, and of the ghost while placing, with the name of the place under it. */
  drag: { key: string; pos: THREE.Vector3 } | null
  ghost: { pos: THREE.Vector3; text: string } | null
  /** How lit each room is, 0…1. */
  roomLight: Map<Id, number>
  /** How hard each set of panels works, 0…1, by item or placement id. */
  sunshine: Map<Id, number>
  /** 0 by day … 1 at night, following the animated sky. */
  night: number
  /** Height of the sun in degrees and the way to whatever shines, both on their way there. */
  sun: { altitude: number; dir: THREE.Vector3 }
  /** How thick snow lies on what is outdoors, 0…1. A uniform of the materials. */
  snow: { value: number }
  /** Progress of the opening build-up, 0…1. */
  intro: number
}

/** The clock of a shader has 32 bits: one that never began anew would move in jerks after a week. Whole turns, so that no wave jumps. */
export const onward = (time: number, dt: number) => (time + dt) % (2000 * Math.PI)
/** So many px a marker floats above the place it stands for. */
export const FLOATS = 24

export const reducedMotion = () => typeof matchMedia !== 'undefined' && matchMedia('(prefers-reduced-motion: reduce)').matches

export const createRuntime = (): Runtime => ({
  levels: new Map(), near: NEVER.clone(), pickables: new Set(), objects: new Map(), hosts: new Map(), wake: () => {}, els: new Map(), screen: new Map(), points: new Map(), drag: null, ghost: null,
  roomLight: new Map(), sunshine: new Map(), night: 0, sun: { altitude: 45, dir: new THREE.Vector3(0, 1, 0) }, snow: { value: 0 }, intro: reducedMotion() ? 1 : 0,
})

/** A value that eases towards wherever it is told to go. */
export class Spring {
  constructor(public v: number) {}
  /** True while still on its way. */
  step(target: number, dt: number, lambda = 7): boolean {
    if (this.v === target) return false
    this.v = reducedMotion() ? target : THREE.MathUtils.damp(this.v, target, lambda, dt)
    if (Math.abs(this.v - target) < 1e-3) this.v = target
    return true
  }
}

/** Slice of the intro timeline as 0…1 with an ease-out. */
export const phase = (t: number, from: number, to: number) => {
  const k = Math.min(1, Math.max(0, (t - from) / (to - from)))
  return 1 - (1 - k) ** 3
}

/** When a storey begins to rise in the build-up: one after the other, the tops of tall houses closer together, so that the last one still gets there. */
export const risesAt = (index: number, levels: number) => index * Math.min(0.16, 0.45 / Math.max(1, levels - 1))

/** Vertical gap added between levels in the exploded view: enough to look into each from above. */
export const EXPLODE_GAP = 4.4
/** Where walls are cut: low while the levels are apart and seen from the side, higher on the one level looked into from above. */
export const CUT_HEIGHT = 1.1, OPEN_CUT = 1.7

/** Height above its floor at which something is drawn. On a wall cut open it slides down to the cut: higher up there is nothing left to hang on. */
export const hung = (h: number, wall: boolean | undefined, level: { limit?: number } | undefined) => (wall ? Math.min(h, level?.limit ?? h) : h)

/** Where a wall of this level ends at a place, with the walls lowered that would be in the way. */
export const wallTop = (rt: Runtime, levelId: Id, p: Pt) => { const l = rt.levels.get(levelId); return !l ? Infinity : l.near ? topAt(rt.near, l.top, p) : l.top }
/** The wall it hangs on is lowered just there: without it, it would float. */
export const unhung = (rt: Runtime, s: Spot) => { const l = s.wall ? rt.levels.get(s.levelId) : undefined; return !!l?.near && wallTop(rt, s.levelId, { x: s.x, y: s.z }) < hung(s.h, true, l) - 0.05 }

/** What is drawn of a thing and can be tapped, and the part that says where it is: of a robot that is the robot, not its dock. */
export function drawnOf(rt: Runtime, id: Id) {
  const own = [...rt.pickables].filter((o) => { const pick = o.userData.pick?.id; return !!pick && (pick === id || rt.hosts.get(pick) === id) })
  return { own, model: own.find((o) => o.userData.moves) ?? own.find((o) => o.userData.roof === undefined) ?? own[0] ?? null }
}

/** Asks for a frame after the scene itself changed. Shadows are redrawn only then, not while the camera orbits. */
export function useRedraw() {
  const gl = useThree((s) => s.gl), invalidate = useThree((s) => s.invalidate)
  return useCallback(() => {
    gl.shadowMap.needsUpdate = true
    invalidate()
  }, [gl, invalidate])
}
