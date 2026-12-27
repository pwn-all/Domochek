// The contract shared by the editor, the 3D scene and the backend (src/model.rs mirrors it).
// Units: metres and degrees. Plan axes: x → right, y → down the screen. In 3D the plan point (x, y) is (x, 0, y).

export type Id = string
export interface Pt { x: number; y: number }

export interface Home {
  name: string
  kind: 'house' | 'apartment'
  /** Compass bearing of the plan's "up" direction, degrees clockwise from north. */
  northDeg: number
  roof: 'none' | 'flat' | 'gable'
  /** Ordered bottom → top. */
  levels: Level[]
}

export interface Level {
  id: Id
  name: string
  kind: 'basement' | 'floor' | 'attic'
  /** Height of this level's floor above the ground, metres (negative for a basement). */
  elevation: number
  /** Floor-to-ceiling height, metres. */
  height: number
  walls: Wall[]
  openings: Opening[]
  rooms: Room[]
  items: Item[]
  placements: Placement[]
}

export interface Wall { id: Id; a: Pt; b: Pt; thickness: number; /** Height in metres of a fence round the grounds. It closes no room and carries no roof. */ fence?: number }

export type OpeningKind = 'door' | 'window' | 'garage'
export interface Opening {
  id: Id
  wallId: Id
  kind: OpeningKind
  /** Distance from wall.a to the centre of the opening, along the wall. */
  offset: number
  width: number
  height: number
  /** Height of the bottom edge above the floor. */
  sill: number
  /** Doors: the side of the wall they swing to, 1 = left of a→b (the default), and the end their hinges are on, 1 = towards wall.a (the default). */
  side?: 1 | -1
  hinge?: 1 | -1
}

/** A label. It names whichever closed contour of walls contains `anchor`; contours are found automatically. */
export interface Room { id: Id; type: RoomType; name: string; anchor: Pt }
export type RoomType =
  | 'living' | 'kitchen' | 'bedroom' | 'kids' | 'bathroom' | 'toilet' | 'hall' | 'office' | 'dining'
  | 'laundry' | 'storage' | 'garage' | 'terrace' | 'boiler' | 'other'

/** Furniture and energy equipment. `kind` is a key of CATALOG in lib/catalog.ts. */
export interface Item {
  id: Id
  kind: string
  /** Centre on the plan. */
  x: number
  y: number
  /** Degrees clockwise on the plan. At 0 the item's front faces plan-down (+y). */
  rot: number
  /** Width (along local x), depth (along local y), height. */
  w: number
  d: number
  h: number
  /** Energy equipment only. */
  energy?: { kwp?: number; tiltDeg?: number; kwh?: number; kw?: number }
  /** Solar panels only. */
  mount?: 'roof' | 'ground'
}

/** Where a device sits. Created first (a dot on the plan), bound to a device later. */
export interface Placement {
  id: Id
  deviceId: Id | null
  kind: DeviceKind
  anchor:
    | { type: 'wall'; wallId: Id; offset: number; height: number; /** 1 = left of a→b, -1 = right */ side: 1 | -1 }
    /** `on: 'roof'`: the scene keeps it on the roof's surface, whatever shape the roof takes. */
    | { type: 'point'; x: number; y: number; height: number; on?: 'roof' }
  /** Facing direction, degrees clockwise on the plan, 0 = plan-down. Added to the wall normal for wall anchors. */
  rot: number
  camera?: { fov: number; range: number; tiltDeg: number }
  /** Filled in on save from the detected contours, so the backend can target "all lights in the kitchen". */
  roomId?: Id | null
}

export type DeviceKind =
  | 'weather' | 'climate_sensor' | 'camera' | 'plug' | 'light' | 'switch' | 'thermostat' | 'motion' | 'contact'
  | 'leak' | 'smoke' | 'gas_leak' | 'lock' | 'cover' | 'gate' | 'meter' | 'water_meter' | 'gas_meter' | 'solar' | 'battery' | 'ev_charger'
  | 'heater' | 'ac' | 'boiler' | 'heat_pump' | 'valve' | 'dehumidifier' | 'freshener' | 'vacuum' | 'washer' | 'dryer' | 'dishwasher' | 'stove' | 'microwave' | 'coffee_machine'
  | 'planter' | 'feeder' | 'litter_box' | 'mower' | 'sprinkler' | 'tv' | 'media' | 'appliance' | 'other'

export type Value = number | boolean | string | null

export interface Capability {
  /** Well-known ids: temperature humidity pressure wind_speed wind_gust wind_direction uv_index illuminance rain rain_rate condition
   *  co2 pm25 voc noise power power_export energy energy_export voltage current on brightness color_temp color motion occupancy vehicle animal package doorbell
   *  contact leak smoke lock position target_temperature mode soc battery stream person
   *  status action program progress remaining duration fan_mode swing_mode target_humidity water_temperature oven_temperature soil_moisture
   *  food water_level tank waste litter liquid beans portions visits area source title mute flow
   *  supply_temperature return_temperature outdoor_temperature compressor hot_water_boost defrost cop. `on` of a valve: water runs. Unknown ids are allowed. */
  id: string
  /** Label from the device; used when `id` is not well-known. */
  name?: string
  /** An action is a row of buttons: `options` are what it can be told to do, and it has no state. */
  type: 'number' | 'bool' | 'enum' | 'text' | 'stream' | 'action'
  unit?: string
  writable?: boolean
  min?: number
  max?: number
  step?: number
  options?: string[]
  /** One of the device's own settings (sensitivity, child lock), not for everyday use. */
  setting?: boolean
}

export interface Device {
  id: Id
  name: string
  kind: DeviceKind
  /** 'demo' | 'mqtt' | 'shelly' | 'camera' | 'bluetooth' | 'homeassistant' | 'plugin:<id>' | a maker's id (src/adapters/makers.rs) */
  adapter: string
  model?: string
  online: boolean
  /** Unix ms. */
  lastSeen: number | null
  capabilities: Capability[]
  /** What a cubic metre costs, for a water or gas meter. */
  price?: number
  state: Record<string, Value>
}

/** Something the hub has to ask before it can connect. `value` is what the field starts with; a stored secret comes as a mask. */
export interface Need { id: string; label: string; secret?: boolean; optional?: boolean; /** A list, one entry in a line. */ lines?: boolean; value?: string }

export type Transport = 'network' | 'internet' | 'bluetooth' | 'mqtt' | 'homeassistant' | 'demo' | `plugin:${string}`

/** Something discovery found. `key` identifies it for POST /api/devices. */
export interface Candidate {
  key: string
  adapter: string
  name: string
  model?: string
  kind: DeviceKind
  detail?: string
  capabilities: Capability[]
  /** Extra fields the user must fill in before pairing. */
  needs?: Need[]
  /** Already added. */
  deviceId?: Id
}
