import type { DeviceKind, Item, Placement, RoomType } from './types'
import { table } from './table'

export type CatalogGroup = 'bedroom' | 'living' | 'kitchen' | 'bath' | 'utility' | 'outdoor' | 'energy'
export interface CatalogEntry {
  group: CatalogGroup
  en: string
  ru: string
  w: number
  d: number
  h: number
  energy?: Item['energy']
  mount?: Item['mount']
  /** Extra words for the search in both languages. */
  search?: string
}

const e = (group: CatalogGroup, en: string, ru: string, w: number, d: number, h: number, extra: Partial<CatalogEntry> = {}): CatalogEntry =>
  ({ group, en, ru, w, d, h, ...extra })

/** Everything that can be put on the plan. Sizes are defaults in metres: width × depth × height. */
export const CATALOG = {
  bed_double: e('bedroom', 'Double bed', 'Двуспальная кровать', 1.6, 2.05, 0.5),
  bed_single: e('bedroom', 'Single bed', 'Односпальная кровать', 0.9, 2.05, 0.5),
  crib: e('bedroom', 'Crib', 'Детская кроватка', 0.7, 1.3, 0.9),
  nightstand: e('bedroom', 'Nightstand', 'Тумбочка', 0.45, 0.4, 0.5),
  wardrobe: e('bedroom', 'Wardrobe', 'Шкаф', 1.6, 0.6, 2.2),
  dresser: e('bedroom', 'Dresser', 'Комод', 1.0, 0.45, 0.85),
  desk: e('bedroom', 'Desk', 'Письменный стол', 1.4, 0.7, 0.75),
  office_chair: e('bedroom', 'Office chair', 'Рабочее кресло', 0.6, 0.6, 1.0),
  sofa: e('living', 'Sofa', 'Диван', 2.1, 0.95, 0.8),
  sofa_corner: e('living', 'Corner sofa', 'Угловой диван', 2.6, 1.8, 0.8),
  armchair: e('living', 'Armchair', 'Кресло', 0.85, 0.85, 0.85),
  coffee_table: e('living', 'Coffee table', 'Журнальный столик', 1.0, 0.6, 0.4),
  tv: e('living', 'TV on a stand', 'ТВ с тумбой', 1.6, 0.4, 1.3),
  bookshelf: e('living', 'Bookshelf', 'Книжный шкаф', 0.9, 0.3, 2.0),
  fireplace: e('living', 'Fireplace', 'Камин', 1.3, 0.5, 1.2),
  piano: e('living', 'Piano', 'Пианино', 1.5, 0.6, 1.2),
  rug: e('living', 'Rug', 'Ковёр', 2.4, 1.7, 0.02),
  plant: e('living', 'Plant', 'Растение', 0.45, 0.45, 1.2),
  dining_table: e('kitchen', 'Dining table', 'Обеденный стол', 1.6, 0.9, 0.75),
  round_table: e('kitchen', 'Round table', 'Круглый стол', 1.1, 1.1, 0.75),
  chair: e('kitchen', 'Chair', 'Стул', 0.45, 0.5, 0.9),
  counter: e('kitchen', 'Counter', 'Столешница', 1.2, 0.62, 0.9),
  island: e('kitchen', 'Kitchen island', 'Кухонный остров', 1.8, 0.9, 0.9),
  sink: e('kitchen', 'Kitchen sink', 'Кухонная мойка', 0.8, 0.62, 0.9),
  stove: e('kitchen', 'Stove', 'Плита', 0.6, 0.62, 0.9),
  fridge: e('kitchen', 'Fridge', 'Холодильник', 0.65, 0.65, 1.9),
  dishwasher: e('kitchen', 'Dishwasher', 'Посудомойка', 0.6, 0.62, 0.9),
  bathtub: e('bath', 'Bathtub', 'Ванна', 1.7, 0.75, 0.58),
  shower: e('bath', 'Shower', 'Душ', 0.9, 0.9, 2.05),
  toilet: e('bath', 'Toilet', 'Унитаз', 0.4, 0.65, 0.8),
  washbasin: e('bath', 'Washbasin', 'Раковина', 0.6, 0.48, 0.85),
  washing_machine: e('utility', 'Washing machine', 'Стиральная машина', 0.6, 0.58, 0.85),
  dryer: e('utility', 'Dryer', 'Сушильная машина', 0.6, 0.6, 0.85),
  boiler: e('utility', 'Boiler', 'Котёл', 0.5, 0.45, 1.1),
  radiator: e('utility', 'Radiator', 'Радиатор', 1.0, 0.1, 0.55),
  stairs: e('utility', 'Stairs', 'Лестница', 0.95, 3.0, 2.7),
  car: e('outdoor', 'Car', 'Автомобиль', 1.85, 4.5, 1.5),
  tree: e('outdoor', 'Tree', 'Дерево', 2.6, 2.6, 4.2),
  bush: e('outdoor', 'Bush', 'Куст', 0.9, 0.9, 0.8),
  pool: e('outdoor', 'Pool', 'Бассейн', 6.0, 3.0, 0.1),
  pond: e('outdoor', 'Pond or lake', 'Пруд или озеро', 7.0, 4.5, 0.14),
  fountain: e('outdoor', 'Fountain', 'Фонтан', 2.4, 2.4, 1.6),
  terrace: e('outdoor', 'Terrace deck', 'Терраса', 4.0, 3.0, 0.12),
  gazebo: e('outdoor', 'Gazebo', 'Беседка', 3.6, 3.6, 2.2, { search: 'pergola summerhouse wooden roof барбекю деревянная крыша ротонда' }),
  canopy: e('outdoor', 'Canopy', 'Навес, крыша', 4.0, 3.0, 2.3, { search: 'roof ceiling cover shelter carport walls перекрытие кровля потолок стены' }),
  garden_table: e('outdoor', 'Garden table', 'Садовый стол', 1.4, 0.8, 0.74),
  solar: e('energy', 'Solar panels', 'Солнечные панели', 3.4, 1.75, 0.1, { energy: { kwp: 1.32, tiltDeg: 30 }, mount: 'roof' }),
  battery: e('energy', 'Home battery', 'Домашний аккумулятор', 0.75, 0.25, 1.15, { energy: { kwh: 10 } }),
  inverter: e('energy', 'Inverter', 'Инвертор', 0.5, 0.2, 0.6, { energy: { kw: 5 } }),
  ev_charger: e('energy', 'EV charger', 'Зарядка для авто', 0.3, 0.18, 1.35, { energy: { kw: 11 } }),
  heat_pump: e('energy', 'Heat pump', 'Тепловой насос', 1.1, 0.45, 1.0, { energy: { kw: 8 } }),
  electric_panel: e('energy', 'Electric panel', 'Электрощит', 0.45, 0.14, 1.75),
} satisfies Record<string, CatalogEntry>

export type ItemKind = keyof typeof CATALOG
export const catalogEntry = (kind: string): CatalogEntry | undefined => (Object.hasOwn(CATALOG, kind) ? CATALOG[kind as keyof typeof CATALOG] : undefined)

export const ROOM_TYPES: Record<RoomType, { en: string; ru: string }> = {
  living: { en: 'Living room', ru: 'Гостиная' },
  kitchen: { en: 'Kitchen', ru: 'Кухня' },
  dining: { en: 'Dining room', ru: 'Столовая' },
  bedroom: { en: 'Bedroom', ru: 'Спальня' },
  kids: { en: "Kids' room", ru: 'Детская' },
  office: { en: 'Office', ru: 'Кабинет' },
  bathroom: { en: 'Bathroom', ru: 'Ванная' },
  toilet: { en: 'Toilet', ru: 'Туалет' },
  hall: { en: 'Hall', ru: 'Прихожая' },
  laundry: { en: 'Laundry', ru: 'Постирочная' },
  storage: { en: 'Storage', ru: 'Кладовая' },
  boiler: { en: 'Boiler room', ru: 'Котельная' },
  garage: { en: 'Garage', ru: 'Гараж' },
  terrace: { en: 'Terrace', ru: 'Терраса' },
  other: { en: 'Room', ru: 'Комната' },
}

/** `mount` decides where a new dot snaps: onto a wall face at `height`, or freely on the floor or ground.
 *  `search` holds extra words for the type search in both languages. */
export const DEVICE_KINDS: Record<DeviceKind, { en: string; ru: string; mount: 'wall' | 'free'; height: number; search: string }> = table({
  weather: { en: 'Weather station', ru: 'Метеостанция', mount: 'free', height: 1.8, search: 'outdoor temperature sensor датчик температуры снаружи уличный термометр ветер влажность погода' },
  climate_sensor: { en: 'Climate sensor', ru: 'Датчик климата', mount: 'wall', height: 1.5, search: 'temperature humidity co2 air термометр температура влажность воздух комната' },
  camera: { en: 'Camera', ru: 'Камера', mount: 'wall', height: 2.5, search: 'video rtsp onvif видео наблюдение' },
  plug: { en: 'Smart plug', ru: 'Умная розетка', mount: 'wall', height: 0.3, search: 'socket outlet power розетка потребление' },
  light: { en: 'Light', ru: 'Свет', mount: 'free', height: 1.5, search: 'lamp bulb floor lamp lighting outdoor garden yard street lantern floodlight торшер лампа люстра светильник освещение улица уличный фонарь прожектор двор сад подсветка' },
  switch: { en: 'Wall switch', ru: 'Выключатель', mount: 'wall', height: 1.0, search: 'relay button реле кнопка' },
  thermostat: { en: 'Thermostat', ru: 'Термостат', mount: 'wall', height: 1.4, search: 'heating climate radiator valve отопление радиатор термоголовка' },
  motion: { en: 'Motion sensor', ru: 'Датчик движения', mount: 'wall', height: 2.2, search: 'pir presence mmwave присутствие' },
  contact: { en: 'Door or window sensor', ru: 'Датчик открытия', mount: 'wall', height: 2.0, search: 'contact opening smart window умное окно дверь геркон' },
  leak: { en: 'Leak sensor', ru: 'Датчик протечки', mount: 'free', height: 0.03, search: 'water вода' },
  smoke: { en: 'Smoke detector', ru: 'Датчик дыма', mount: 'free', height: 2.6, search: 'fire co пожар' },
  gas_leak: { en: 'Gas leak sensor', ru: 'Датчик утечки газа', mount: 'wall', height: 2.3, search: 'methane propane метан пропан' },
  lock: { en: 'Smart lock', ru: 'Умный замок', mount: 'wall', height: 1.05, search: 'smart door умная дверь' },
  cover: { en: 'Blinds', ru: 'Шторы и жалюзи', mount: 'wall', height: 2.2, search: 'curtain shutter smart window жалюзи рольставни умное окно' },
  gate: { en: 'Gate or garage door', ru: 'Ворота', mount: 'wall', height: 2.4, search: 'garage door sliding automatic barrier opener driveway гаражные автоматические откатные распашные калитка шлагбаум привод гараж' },
  meter: { en: 'Electricity meter', ru: 'Счётчик электричества', mount: 'wall', height: 1.5, search: 'grid energy сеть ввод энергия' },
  water_meter: { en: 'Water meter', ru: 'Счётчик воды', mount: 'wall', height: 0.7, search: 'cold hot consumption холодная горячая расход водосчётчик' },
  gas_meter: { en: 'Gas meter', ru: 'Счётчик газа', mount: 'wall', height: 1.5, search: 'consumption расход' },
  solar: { en: 'Solar panels', ru: 'Солнечные панели', mount: 'wall', height: 1.5, search: 'pv inverter инвертор' },
  battery: { en: 'Home battery', ru: 'Домашний аккумулятор', mount: 'free', height: 0.6, search: 'storage powerwall накопитель' },
  ev_charger: { en: 'EV charger', ru: 'Зарядка для авто', mount: 'wall', height: 1.2, search: 'wallbox car электромобиль' },
  heater: { en: 'Heater', ru: 'Обогреватель', mount: 'wall', height: 0.35, search: 'heating radiator convector радиатор отопление конвектор батарея тёплый пол' },
  ac: { en: 'Air conditioner', ru: 'Кондиционер', mount: 'wall', height: 2.2, search: 'climate cooling split климат охлаждение сплит' },
  boiler: { en: 'Water heater', ru: 'Бойлер', mount: 'wall', height: 1.5, search: 'boiler hot water водонагреватель горячая вода котёл' },
  heat_pump: { en: 'Heat pump', ru: 'Тепловой насос', mount: 'free', height: 1.0, search: 'heating cooling hot water outdoor unit air to water geothermal отопление охлаждение горячая вода наружный блок воздух вода геотермальный котёл' },
  valve: { en: 'Water valve', ru: 'Кран для воды', mount: 'wall', height: 0.7, search: 'smart tap shut-off stopcock main water leak protection умный кран вентиль клапан перекрыть воду защита от протечек ввод' },
  dehumidifier: { en: 'Dehumidifier', ru: 'Осушитель воздуха', mount: 'free', height: 0.56, search: 'humidity dry влажность' },
  freshener: { en: 'Air freshener', ru: 'Освежитель воздуха', mount: 'free', height: 0.5, search: 'purifier humidifier diffuser очиститель увлажнитель aroma аромат диффузор' },
  vacuum: { en: 'Robot vacuum', ru: 'Робот-пылесос', mount: 'free', height: 0.12, search: 'cleaner mop уборка моющий' },
  washer: { en: 'Washing machine', ru: 'Стиральная машина', mount: 'free', height: 0.85, search: 'laundry washer стиралка стирка' },
  dryer: { en: 'Tumble dryer', ru: 'Сушильная машина', mount: 'free', height: 0.85, search: 'laundry сушилка бельё' },
  dishwasher: { en: 'Dishwasher', ru: 'Посудомоечная машина', mount: 'free', height: 0.9, search: 'kitchen посудомойка кухня' },
  stove: { en: 'Oven', ru: 'Плита', mount: 'free', height: 0.9, search: 'kitchen stove hob духовка cooker cooktop кухня духовой шкаф варочная панель' },
  microwave: { en: 'Microwave', ru: 'Микроволновка', mount: 'free', height: 1.2, search: 'kitchen oven кухня свч печь' },
  coffee_machine: { en: 'Coffee machine', ru: 'Кофемашина', mount: 'free', height: 1.25, search: 'kitchen espresso кухня кофеварка' },
  planter: { en: 'Smart flower pot', ru: 'Умный горшок', mount: 'free', height: 0.9, search: 'plant soil moisture watering растение цветок цветы полив влажность почвы' },
  feeder: { en: 'Pet feeder', ru: 'Кормушка', mount: 'free', height: 0.4, search: 'животные питомец cat dog food кошка собака корм' },
  litter_box: { en: 'Pet toilet', ru: 'Туалет для питомца', mount: 'free', height: 0.56, search: 'животные cat litter box кошка лоток' },
  mower: { en: 'Robot mower', ru: 'Газонокосилка', mount: 'free', height: 0.25, search: 'lawn garden grass робот газон сад трава косилка' },
  sprinkler: { en: 'Sprinkler', ru: 'Полив', mount: 'free', height: 0.12, search: 'irrigation watering valve garden lawn поливалка орошение клапан газон сад' },
  tv: { en: 'TV', ru: 'Телевизор', mount: 'wall', height: 1.3, search: 'smart television screen projector смарт тв проектор' },
  media: { en: 'Speaker', ru: 'Колонка', mount: 'free', height: 0.95, search: 'music player receiver музыка ресивер' },
  appliance: { en: 'Other appliance', ru: 'Другая техника', mount: 'free', height: 0.85, search: 'fridge холодильник freezer kettle бытовая морозильник чайник' },
  other: { en: 'Other device', ru: 'Другое устройство', mount: 'free', height: 1.0, search: 'generic custom прочее' },
})

/** A page that was open while the hub was updated meets types it has never heard of. */
export const kindOf = (kind: DeviceKind) => DEVICE_KINDS[kind] ?? DEVICE_KINDS.other

/** Where a tap can land. */
export type Spot = 'roof' | 'ground' | 'fence' | 'facade' | 'wall' | 'floor'
/** What can stand or hang there, the likeliest first: this is what a new dot is offered before everything else. */
export const FITS: Record<Spot, DeviceKind[]> = {
  roof: ['solar', 'weather', 'camera'],
  ground: ['light', 'sprinkler', 'mower', 'camera', 'gate', 'motion', 'weather', 'solar', 'ev_charger', 'heat_pump'],
  fence: ['camera', 'light', 'gate', 'motion', 'lock', 'weather'],
  facade: ['camera', 'light', 'motion', 'ev_charger', 'gate', 'climate_sensor', 'ac', 'cover', 'heat_pump', 'lock', 'contact', 'solar', 'weather', 'meter', 'gas_meter'],
  wall: ['climate_sensor', 'thermostat', 'switch', 'plug', 'light', 'motion', 'contact', 'cover', 'lock', 'camera', 'tv', 'ac', 'heater', 'smoke', 'gas_leak', 'boiler', 'valve', 'meter', 'water_meter', 'gas_meter', 'battery', 'heat_pump', 'ev_charger'],
  floor: ['light', 'climate_sensor', 'leak', 'smoke', 'motion', 'plug', 'vacuum', 'media', 'heater', 'freshener', 'dehumidifier', 'planter', 'washer', 'dryer', 'dishwasher', 'stove', 'microwave', 'coffee_machine', 'appliance', 'tv', 'boiler', 'heat_pump', 'battery', 'feeder', 'litter_box'],
}

/** Things that stand in the open: they never jump to a wall. */
export const FREE = new Set<string>(['rug', 'coffee_table', 'dining_table', 'round_table', 'chair', 'island', 'office_chair', 'armchair', 'plant', 'car', 'tree', 'bush', 'pool', 'pond', 'fountain', 'terrace', 'gazebo', 'canopy', 'garden_table', 'solar'])

/** What looks somewhere, so turning it makes a difference. */
export const canTurn = (p: Placement) => p.kind === 'camera' || (p.kind === 'solar' && p.anchor.type === 'point')
