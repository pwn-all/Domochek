// The demo property: also the fixture for the scene and editor.
import { tr } from '../i18n'
import { catalogEntry } from './catalog'
import type { DeviceKind, Home, Item, Level, Opening, OpeningKind, Placement, Room, RoomType, Wall } from './types'

const wall = (id: string, x1: number, y1: number, x2: number, y2: number, thickness = 0.3): Wall => ({ id, a: { x: x1, y: y1 }, b: { x: x2, y: y2 }, thickness })
const fence = (id: string, x1: number, y1: number, x2: number, y2: number): Wall => ({ ...wall(id, x1, y1, x2, y2, 0.08), fence: 1.6 })
const open = (id: string, wallId: string, kind: OpeningKind, offset: number, width: number, height = kind === 'window' ? 1.4 : 2.1, sill = kind === 'window' ? 0.9 : 0): Opening =>
  ({ id, wallId, kind, offset, width, height, sill })
const room = (id: string, type: RoomType, name: string, x: number, y: number): Room => ({ id, type, name, anchor: { x, y } })
const item = (id: string, kind: string, x: number, y: number, rot = 0, over: Partial<Item> = {}): Item => {
  const c = catalogEntry(kind)!
  return { id, kind, x, y, rot, w: c.w, d: c.d, h: c.h, ...(c.energy && { energy: c.energy }), ...(c.mount && { mount: c.mount }), ...over }
}
const onWall = (id: string, kind: DeviceKind, wallId: string, offset: number, height: number, side: 1 | -1, over: Partial<Placement> = {}): Placement =>
  ({ id, deviceId: null, kind, rot: 0, anchor: { type: 'wall', wallId, offset, height, side }, ...over })
const at = (id: string, kind: DeviceKind, x: number, y: number, height: number): Placement => ({ id, deviceId: null, kind, rot: 0, anchor: { type: 'point', x, y, height } })

export function sampleHome(): Home {
  const ground: Level = {
    id: 'l0', name: tr('Ground floor', 'Первый этаж'), kind: 'floor', elevation: 0, height: 2.8,
    walls: [
      wall('g-n', 0, 0, 10, 0), wall('g-e', 10, 0, 10, 8), wall('g-s', 10, 8, 0, 8), wall('g-w', 0, 8, 0, 0),
      wall('g-1', 6, 0, 6, 8, 0.15), wall('g-2', 6, 4.6, 10, 4.6, 0.15), wall('g-3', 8.2, 4.6, 8.2, 8, 0.15),
      wall('gar-n', 10, 1.5, 14, 1.5, 0.25), wall('gar-e', 14, 1.5, 14, 8, 0.25), wall('gar-s', 14, 8, 10, 8, 0.25),
      fence('f-n', -6.5, -4.5, 18.5, -4.5), fence('f-e', 18.5, -4.5, 18.5, 14), fence('f-s', 18.5, 14, -6.5, 14), fence('f-w', -6.5, 14, -6.5, -4.5),
    ],
    openings: [
      open('o1', 'g-n', 'window', 2, 2.0), open('o2', 'g-n', 'window', 8, 1.4), open('o3', 'g-w', 'window', 5.6, 2.4, 2.1, 0.1), open('o4', 'g-w', 'window', 2.2, 1.4),
      open('o5', 'g-s', 'window', 7, 2.0), { ...open('o6', 'g-s', 'door', 2.9, 1.0), side: -1 }, open('o7', 'g-1', 'door', 5.6, 0.9), open('o8', 'g-1', 'door', 2.6, 1.6),
      open('o9', 'g-3', 'door', 1.6, 0.8), open('o10', 'gar-s', 'garage', 2, 2.8, 2.2), open('o11', 'g-e', 'door', 6.2, 0.9),
      open('o12', 'f-s', 'garage', 6.5, 3.6, 1.45), open('o13', 'f-s', 'door', 11.4, 1.1, 1.45),
    ],
    rooms: [
      room('r-living', 'living', tr('Living room', 'Гостиная'), 3, 4), room('r-kitchen', 'kitchen', tr('Kitchen', 'Кухня'), 8, 2.3),
      room('r-hall', 'hall', tr('Hall', 'Прихожая'), 7.1, 6.3), room('r-wc', 'bathroom', tr('Bathroom', 'Ванная'), 9.1, 6.3), room('r-garage', 'garage', tr('Garage', 'Гараж'), 12, 5),
    ],
    items: [
      item('i1', 'sofa_corner', 1.9, 3.1, 0), item('i2', 'coffee_table', 2.6, 4.6), item('i3', 'tv', 2.6, 7.6, 180), item('i4', 'rug', 2.6, 4.7), item('i5', 'plant', 0.6, 7.4),
      item('i6', 'bookshelf', 5.7, 6.9, 90), item('i7', 'dining_table', 7.7, 2.9), item('i8', 'chair', 7.3, 2.2, 0), item('i9', 'chair', 8.1, 2.2, 0), item('i10', 'chair', 7.3, 3.6, 180), item('i11', 'chair', 8.1, 3.6, 180),
      item('i12', 'fridge', 6.45, 0.55), item('i13', 'counter', 7.45, 0.5), item('i14', 'sink', 8.45, 0.5), item('i15', 'stove', 9.2, 0.5),
      item('i16', 'toilet', 9.5, 5.1, 0), item('i17', 'washbasin', 8.8, 4.95), item('i18', 'shower', 9.35, 7.35), item('i19', 'stairs', 5.35, 1.8, 0),
      item('i20', 'car', 12, 5.1), item('i21', 'battery', 13.7, 2.4, 90), item('i22', 'inverter', 13.75, 3.3, 90), item('i29', 'pond', -2.6, 11, 0, { w: 5.6, d: 3.6 }), item('i30', 'fountain', 7.1, 11),
      item('i24', 'tree', -3.2, 1.4), item('i25', 'tree', 16.6, -0.6, 0, { w: 2.2, d: 2.2, h: 3.6 }), item('i26', 'bush', -1.1, 7.6), item('i27', 'bush', 3.2, 8.8), item('i31', 'bush', -4.9, 8.9), item('i32', 'gazebo', 3.05, 11.85, 0, { w: 3.4, d: 3.3 }), item('i33', 'round_table', 3.05, 12), item('i34', 'solar', 3.05, 12.9, 0, { w: 2.27, energy: { kwp: 0.88 } }), item('i28', 'terrace', -2.1, 4.7, 90),
    ],
    placements: [
      at('p-weather', 'weather', 3.5, -2.6, 1.8), onWall('p-cam', 'camera', 'g-s', 1.6, 2.5, 1, { camera: { fov: 110, range: 9, tiltDeg: 18 } }),
      onWall('p-cam2', 'camera', 'g-n', 0.4, 2.5, 1, { camera: { fov: 95, range: 10, tiltDeg: 18 } }),
      onWall('p-plug-tv', 'plug', 'g-s', 8.5, 0.3, -1), onWall('p-plug-kitchen', 'plug', 'g-n', 7.2, 1.1, -1), at('p-lamp', 'light', 0.7, 2.2, 1.5), at('p-kitchen-light', 'light', 7.8, 2.4, 2.4), at('p-hall-light', 'light', 7.1, 6.3, 2.4),
      onWall('p-climate', 'climate_sensor', 'g-1', 4.2, 1.5, 1), onWall('p-door', 'contact', 'g-s', 3.55, 2.0, 1), onWall('p-meter', 'meter', 'gar-n', 3, 1.5, -1), onWall('p-water', 'water_meter', 'gar-n', 1.8, 0.7, -1), onWall('p-valve', 'valve', 'gar-n', 1.35, 0.7, -1), onWall('p-gas', 'gas_meter', 'gar-n', 2.4, 1.5, -1),
      at('p-smoke', 'smoke', 3.4, 3.4, 2.75), onWall('p-gas-leak', 'gas_leak', 'g-e', 1.2, 2.3, -1),
      onWall('p-solar', 'solar', 'gar-e', 1.8, 1.5, 1), at('p-battery', 'battery', 13.7, 2.4, 0.6), onWall('p-ev', 'ev_charger', 'gar-e', 4.2, 1.2, 1), onWall('p-thermo', 'thermostat', 'g-1', 6.6, 1.4, 1),
      at('p-tv', 'tv', 2.6, 7.6, 1.3), at('p-speaker', 'media', 4.3, 7.65, 0.75), at('p-plant', 'planter', 0.6, 7.4, 0.9), at('p-vacuum', 'vacuum', 5.7, 3.9, 0.12), onWall('p-ac', 'ac', 'g-w', 3.7, 2.3, -1), onWall('p-blinds', 'cover', 'g-n', 2, 2.35, -1),
      at('p-microwave', 'microwave', 7.15, 0.42, 1.2), at('p-coffee', 'coffee_machine', 7.78, 0.42, 1.25), at('p-oven', 'stove', 9.2, 0.5, 0.9), at('p-dishwasher', 'dishwasher', 9.5, 1.45, 0.9), at('p-feeder', 'feeder', 9.6, 3.7, 0.4),
      onWall('p-lock', 'lock', 'g-s', 2.32, 1.05, 1), at('p-freshener', 'freshener', 7.95, 4.9, 0.5), onWall('p-gate', 'gate', 'gar-s', 2, 2.5, -1),
      onWall('p-cam3', 'camera', 'f-n', 21, 1.6, -1, { camera: { fov: 90, range: 9, tiltDeg: 18 } }), onWall('p-gate2', 'gate', 'f-s', 4.3, 1.2, -1), onWall('p-yard-light', 'light', 'f-s', 9.2, 1.5, -1),
      at('p-mower', 'mower', -0.62, 1.2, 0.25), at('p-sprinkler', 'sprinkler', -5, 5.6, 0.12), at('p-heat-pump', 'heat_pump', 14.45, 6.2, 1),
    ],
  }
  const upper: Level = {
    id: 'l1', name: tr('First floor', 'Второй этаж'), kind: 'floor', elevation: 3.1, height: 2.6,
    walls: [
      wall('u-n', 0, 0, 10, 0), wall('u-e', 10, 0, 10, 8), wall('u-s', 10, 8, 0, 8), wall('u-w', 0, 8, 0, 0),
      wall('u-1', 4.6, 0, 4.6, 8, 0.15), wall('u-2', 0, 4, 4.6, 4, 0.15), wall('u-3', 6.4, 0, 6.4, 8, 0.15), wall('u-4', 6.4, 4.4, 10, 4.4, 0.15),
    ],
    openings: [
      open('uo1', 'u-n', 'window', 2.3, 1.6), open('uo2', 'u-w', 'window', 2, 1.4), open('uo3', 'u-s', 'window', 7.8, 1.6), open('uo4', 'u-n', 'window', 8.2, 1.6), open('uo5', 'u-s', 'window', 1.9, 1.2),
      open('uo6', 'u-1', 'door', 3.3, 0.8), open('uo7', 'u-1', 'door', 5, 0.8), open('uo8', 'u-3', 'door', 3.6, 0.8), open('uo9', 'u-3', 'door', 5.4, 0.8), open('uo10', 'u-s', 'window', 4.5, 1.0),
    ],
    rooms: [
      room('r-bed', 'bedroom', tr('Bedroom', 'Спальня'), 2.2, 2), room('r-kids', 'kids', tr("Kids' room", 'Детская'), 2.2, 6), room('r-uhall', 'hall', tr('Landing', 'Холл'), 5.5, 6),
      room('r-office', 'office', tr('Office', 'Кабинет'), 8.2, 2), room('r-bath', 'bathroom', tr('Bathroom 2', 'Ванная 2'), 8.2, 6.4),
    ],
    items: [
      item('u1', 'bed_double', 1.35, 1.95, 270), item('u2', 'nightstand', 0.45, 0.6, 270), item('u3', 'wardrobe', 3.5, 3.6, 180), item('u4', 'bed_single', 0.75, 6.7, 180), item('u5', 'desk', 3.6, 7.45, 180),
      item('u6', 'desk', 8.2, 0.65), item('u7', 'office_chair', 8.2, 1.4, 180), item('u8', 'bookshelf', 9.7, 2.8, 90), item('u9', 'bathtub', 9.45, 6.4, 90), item('u10', 'washbasin', 7.2, 4.75), item('u11', 'toilet', 8.2, 4.85),
      item('u12', 'solar', 2.9, 6.1), item('u13', 'solar', 7.1, 6.1),
    ],
    placements: [
      at('p-bed-light', 'light', 0.45, 3.2, 0.7), at('p-office-light', 'light', 8.8, 0.6, 1.1), onWall('p-climate-bed', 'climate_sensor', 'u-1', 1.2, 1.5, -1), onWall('p-motion', 'motion', 'u-3', 6.9, 2.2, 1),
      onWall('p-window', 'contact', 'u-n', 3.2, 2.1, -1), onWall('p-plug-office', 'plug', 'u-n', 9.3, 0.3, -1), at('p-leak', 'leak', 9.0, 7.4, 0.03),
      at('p-washer', 'washer', 8.86, 4.8, 0.85), at('p-dryer', 'dryer', 9.48, 4.8, 0.85), onWall('p-boiler', 'boiler', 'u-4', 2.77, 1.7, -1), at('p-dehumidifier', 'dehumidifier', 6.75, 6.7, 0.56), onWall('p-heater', 'heater', 'u-2', 2.4, 0.35, -1), at('p-litter', 'litter_box', 6.05, 6.7, 0.56),
    ],
  }
  return { name: tr('Demo house', 'Демо-дом'), kind: 'house', northDeg: 0, roof: 'gable', levels: [ground, upper] }
}
