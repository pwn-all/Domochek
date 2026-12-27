// What the app gives the 3D scene. The scene owns no data: it draws `home` + `devices` and reports intents.
import type { RefObject } from 'react'
import type { Look } from './look'
import type { Device, DeviceKind, Home, Id, Placement } from '../lib/types'
import type { Weather } from '../lib/weather'

export type SceneMode = 'normal' | 'climate' | 'energy' | 'security'

export type Stacked = { kind: DeviceKind; at: Placement['anchor'] }

export interface HouseSceneProps {
  home: Home
  devices: Record<Id, Device>
  mode: SceneMode
  /** Show only this level and those below it, cut open. Null: the whole house with its roof. */
  levelId: Id | null
  /** Bring this room of the opened level close: the camera goes round its middle, and walls in between are lowered. */
  /** Set to a function that draws the picture once more and gives a copy of it. */
  shoot?: RefObject<(() => HTMLCanvasElement) | null>
  /** The next change of place is not flown but there at once. */
  jump?: boolean
  focus?: Id | null
  /** Go up to this thing and look it in the face, see look.ts. `levelId` has to be its level. */
  look?: Look | null
  /** The camera cannot be turned by hand: the scene lies in a card that is swiped and scrolled. Taps still work. */
  still?: boolean
  /** Lift the levels apart. Only meaningful with levelId === null; the roof lifts off too. */
  exploded: boolean
  /** Degrees. Azimuth is a compass bearing (0 = north, clockwise); altitude < 0 is night. */
  sun: { azimuth: number; altitude: number }
  /** Drawn over the yard while the whole house is in sight. */
  weather?: Weather | null
  dark: boolean
  selected: { type: 'placement' | 'item' | 'room'; id: Id } | null
  /** Items and placements can be dragged; walls cannot (that is the 2D editor's job). */
  editing: boolean
  /** When set, the pointer carries a ghost marker and the next tap on a wall, the roof, a floor or the ground places it. 'other' stays exactly where it was put. */
  placing: DeviceKind | null
  /** Shown off rather than used: the camera walks slowly round the house until it is touched. */
  showcase?: boolean
  /** Insets in CSS px covered by panels, so the house stays centred in the visible part. */
  inset: { top: number; right: number; bottom: number; left: number }
  /** Photos of what cameras have just noticed, by device: they float over the camera for a while. */
  caught?: Record<Id, string>
  onCaught?: (deviceId: Id) => void
  onSelect: (s: HouseSceneProps['selected']) => void
  /** `tapped`: the surface itself, for a device of another kind that may go there instead. `stacked`: where the machine goes that belongs on the one under the finger. */
  onPlace: (levelId: Id, anchor: Placement['anchor'], tapped: Placement['anchor'], stacked?: Stacked) => void
  onMoveItem: (levelId: Id, itemId: Id, to: { x: number; y: number; rot: number }) => void
  onMovePlacement: (levelId: Id, placementId: Id, anchor: Placement['anchor']) => void
}
