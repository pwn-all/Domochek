import { localize } from '../i18n/server'
import { locale, pick, strings, tr } from '../i18n'
import { kindOf } from './catalog'
import { isOutdoors } from '../scene/yard'
import type { Notice } from './api'
import type { Capability, Device, DeviceKind, Home, Id, Level, Room, Value } from './types'
import { table } from './table'

/** What rounds to nothing has no sign: "-0" is no number of watts. */
const n = (v: number, digits: number) => new Intl.NumberFormat(locale(), { maximumFractionDigits: digits }).format(Math.abs(v) < 0.5 / 10 ** digits ? 0 : v)
export const number = (v: number, digits = 1) => n(v, digits)
export const watts = (w: number) => (Math.abs(w) >= 1000 ? `${n(w / 1000, 2)} ${unit('kW')}` : `${n(w, 0)} ${unit('W')}`)
export const kwh = (v: number) => `${n(v, v < 10 ? 2 : v < 100 ? 1 : 0)} ${unit('kWh')}`
/** Water by the glass is said in litres. */
export const volume = (v: number, of: 'water' | 'gas') => (of === 'water' && v < 1 ? `${n(v * 1000, 0)} ${unit('L')}` : `${n(v, v < 10 ? 2 : 1)} ${unit('m³')}`)
export const money = (v: number, currency: string) => new Intl.NumberFormat(locale(), { style: 'currency', currency, maximumFractionDigits: Math.abs(v) >= 100 ? 0 : 2 }).format(v)
/** What one unit costs: a cubic metre of gas may be 1.0834. */
export const price = (v: number, currency: string) => new Intl.NumberFormat(locale(), { style: 'currency', currency, maximumFractionDigits: 4 }).format(v)
/** The time on the wall at the hub, `2026-03-29T02:00`, as it is: here that hour may not even exist. */
export const clock = (local: string, o: Intl.DateTimeFormatOptions) => new Date(local + 'Z').toLocaleString(locale(), { ...o, timeZone: 'UTC' })
/** The hours of a day. When the clocks go back, one comes twice: the second says so. */
export const clocks = (locals: string[], o: Intl.DateTimeFormatOptions) => locals.map((l, i) => clock(l, o) + (i && l === locals[i - 1] ? ' (2)' : ''))
export const time = (t: number) => new Date(t).toLocaleTimeString(locale(), { hour: '2-digit', minute: '2-digit' })
export const day = (t: number) => new Date(t).toLocaleDateString(locale(), { day: 'numeric', month: 'short' })
export function ago(t: number): string {
  const s = Math.round((t - Date.now()) / 1000)
  const f = new Intl.RelativeTimeFormat(locale(), { numeric: 'auto' })
  const a = Math.abs(s)
  return a < 60 ? f.format(0, 'minute') : a < 3600 ? f.format(Math.round(s / 60), 'minute') : a < 86400 ? f.format(Math.round(s / 3600), 'hour') : f.format(Math.round(s / 86400), 'day')
}

const RU_UNITS: Record<string, string> = table({ W: 'Вт', kW: 'кВт', kWh: 'кВт·ч', V: 'В', A: 'А', 'm/s': 'м/с', hPa: 'гПа', lx: 'лк', mm: 'мм', 'mm/h': 'мм/ч', 'µg/m³': 'мкг/м³', K: 'К', L: 'л', 'm³': 'м³', 'm³/h': 'м³/ч', 'L/min': 'л/мин', 'm²': 'м²', min: 'мин', h: 'ч', s: 'с', rpm: 'об/мин', g: 'г', mL: 'мл', bar: 'бар', dB: 'дБ', cb: 'сбар', 'Bq/m³': 'Бк/м³' })
export const unit = (u: string) => tr(u, RU_UNITS[u] ?? u)
/** 90 → “1 min 30 s” */
export const lasting = (sec: number) => [[Math.floor(sec / 60), 'min'], [sec % 60, 's']].flatMap(([n, u]) => (n ? [`${n} ${unit(u as string)}`] : [])).join(' ') || `0 ${unit('s')}`

const cap = strings({
  en: {
    temperature: 'Temperature', humidity: 'Humidity', pressure: 'Pressure', wind_speed: 'Wind', wind_gust: 'Gusts', wind_direction: 'Wind direction', uv_index: 'UV index', illuminance: 'Light level',
    rain: 'Rain', rain_rate: 'Rain now', condition: 'Weather', co2: 'CO₂', pm25: 'PM2.5', voc: 'VOC', noise: 'Noise', power: 'Power', phase_power: 'Phase power', energy: 'Energy used', yield: 'Energy produced', power_export: 'Power exported', energy_export: 'Energy exported', voltage: 'Voltage', current: 'Current', on: 'On', brightness: 'Brightness',
    color_temp: 'Colour temperature', color: 'Colour', motion: 'Motion', occupancy: 'Presence', contact: 'Opening', leak: 'Leak', smoke: 'Smoke', lock: 'Lock', position: 'Position', target_temperature: 'Target', mode: 'Mode',
    water: 'Meter reading', gas: 'Meter reading', gas_leak: 'Gas leak', flow: 'Flow', sensitivity: 'Sensitivity', soc: 'Charge', battery: 'Battery', stream: 'Video', person: 'Person', volume: 'Volume', effect: 'Effect',
    vehicle: 'Vehicle', animal: 'Animal', package: 'Parcel', doorbell: 'Doorbell',
    status: 'Status', action: 'What to do', program: 'Programme', progress: 'Done', remaining: 'Time left', duration: 'Duration', fan_mode: 'Fan', swing_mode: 'Swing', speed: 'Speed', intensity: 'Intensity', child_lock: 'Child lock', spin: 'Spin speed',
    target_humidity: 'Wanted humidity', water_temperature: 'Water', oven_temperature: 'In the oven', soil_moisture: 'Soil moisture', water_level: 'Water left', tank: 'Water tank is full', hot_water: 'Hot water left', waste: 'Waste bin is full', litter: 'Litter left', food: 'Food left', liquid: 'Liquid left', beans: 'Beans left',
    portions: 'Portions today', portion: 'Size of a portion', visits: 'Visits today', area: 'Cleaned', source: 'Source', mute: 'Mute', title: 'Now playing',
  },
  ru: {
    temperature: 'Температура', humidity: 'Влажность', pressure: 'Давление', wind_speed: 'Ветер', wind_gust: 'Порывы', wind_direction: 'Направление ветра', uv_index: 'УФ-индекс', illuminance: 'Освещённость',
    rain: 'Осадки', rain_rate: 'Дождь сейчас', condition: 'Погода', co2: 'CO₂', pm25: 'PM2.5', voc: 'ЛОС', noise: 'Шум', power: 'Мощность', phase_power: 'Мощность фазы', energy: 'Израсходовано', yield: 'Выработано', power_export: 'Отдаёт', energy_export: 'Отдано', voltage: 'Напряжение', current: 'Ток', on: 'Включено', brightness: 'Яркость',
    color_temp: 'Теплота света', color: 'Цвет', motion: 'Движение', occupancy: 'Присутствие', contact: 'Открытие', leak: 'Протечка', smoke: 'Дым', lock: 'Замок', position: 'Положение', target_temperature: 'Цель', mode: 'Режим',
    water: 'Показания', gas: 'Показания', gas_leak: 'Утечка газа', flow: 'Поток', sensitivity: 'Чувствительность', soc: 'Заряд', battery: 'Батарейка', stream: 'Видео', person: 'Человек', volume: 'Громкость', effect: 'Эффект',
    vehicle: 'Машина', animal: 'Животное', package: 'Посылка', doorbell: 'Звонок в дверь',
    status: 'Состояние', action: 'Что сделать', program: 'Программа', progress: 'Выполнено', remaining: 'Осталось', duration: 'Длительность', fan_mode: 'Вентилятор', swing_mode: 'Качание потока', speed: 'Скорость', intensity: 'Интенсивность', child_lock: 'Защита от детей', spin: 'Отжим',
    target_humidity: 'Нужная влажность', water_temperature: 'Вода', oven_temperature: 'В духовке', soil_moisture: 'Влажность почвы', water_level: 'Осталось воды', tank: 'Бак с водой заполнен', hot_water: 'Осталось горячей воды', waste: 'Контейнер заполнен', litter: 'Осталось наполнителя', food: 'Осталось корма', liquid: 'Осталось жидкости', beans: 'Осталось зёрен',
    portions: 'Порций сегодня', portion: 'Размер порции', visits: 'Посещений сегодня', area: 'Убрано', source: 'Источник', mute: 'Без звука', title: 'Сейчас играет',
  },
})
/** Carbon monoxide has no smell: whoever reads “gas” would look for another one. */
const isCo = (c: Pick<Capability, 'id' | 'name'>) => c.id.startsWith('gas_leak') && /carbon monoxide/i.test(c.name ?? '')
/** `kind`: panels use no energy, they give it. */
export function capName(c: Pick<Capability, 'id' | 'name'>, kind?: DeviceKind): string {
  // "on_2" is the second channel of "on".
  const [, base, channel] = /^(.*?)(?:_(\d+))?$/.exec(c.id)!
  const own = kind === 'solar' && base === 'energy' ? 'yield' : kind === 'boiler' && base === 'tank' ? 'hot_water' : base!
  const known = isCo(c) ? localize(c.name!) : (cap as (k: string) => string | undefined)(own)
  return known ? (channel ? `${known} ${channel}` : known) : (c.name ? localize(c.name) : c.id.replaceAll('_', ' '))
}
/** Inside a sentence: “temperature”, but “CO₂”. */
export const capInline = (c: Pick<Capability, 'id' | 'name'>, kind?: DeviceKind) => { const name = capName(c, kind); return /^\p{Lu}{2}/u.test(name) ? name : name.toLowerCase() }

const val = strings({
  en: { yes: 'Yes', no: 'No', open: 'Open', closed: 'Closed', locked: 'Locked', unlocked: 'Unlocked', motion: 'Motion', still: 'Quiet', leak: 'Water!', dry: 'Dry', smoke: 'Smoke!', gas: 'Gas!', clear: 'Clear', on: 'On', off: 'Off' },
  ru: { yes: 'Да', no: 'Нет', open: 'Открыто', closed: 'Закрыто', locked: 'Заперт', unlocked: 'Открыт', motion: 'Движение', still: 'Спокойно', leak: 'Вода!', dry: 'Сухо', smoke: 'Дым!', gas: 'Газ!', clear: 'Чисто', on: 'Включено', off: 'Выключено' },
})
const BOOL: Record<string, [Parameters<typeof val>[0], Parameters<typeof val>[0]]> = table({
  contact: ['open', 'closed'], lock: ['locked', 'unlocked'], motion: ['motion', 'still'], occupancy: ['motion', 'still'], leak: ['leak', 'dry'], smoke: ['smoke', 'clear'], gas_leak: ['gas', 'clear'], on: ['on', 'off'],
})
/** It is only “yes” or “no”, which says nothing without its name. */
export const isBare = (c: Capability) => c.type === 'bool' && !BOOL[c.id.replace(/_\d+$/, '')]
/** Nobody reads the tenths of these. Of a unit that is not known here a small number must not become 0. */
const WHOLE = new Set(['%', '°', 'W', 'V', 'VA', 'var', 'W/m²', 'K', 'lx', 'lm', 'ppm', 'ppb', '\u00b5g/m³', '\u03bcg/m³', 'hPa', 'mbar', 'dB', 'dBA', 'dBm', 'rpm', 's', 'min', 'g', 'mL'])
/** `kind`: a valve is not switched on and off, it is open or closed. */
export function valueText(c: Capability, v: Value | undefined, kind?: DeviceKind): string {
  if (v === null || v === undefined) return '—'
  if (v === true && isCo(c)) return capName(c) + '!'
  const is = c.id.replace(/_\d+$/, '')
  if (typeof v === 'boolean') return val((BOOL[kind === 'valve' && is === 'on' ? 'contact' : is] ?? ['yes', 'no'])[v ? 0 : 1])
  // A song is called what it is called, and not “At home”.
  // Nor does the name of a wireless network look like another one, while a word that we know is told in the language of the page.
  const free = c.type === 'text' && !c.options?.length && !/^(status|program|mode)/.test(c.id)
  if (typeof v === 'string') return c.id.startsWith('title') ? v : free ? ((option as (k: string) => string | undefined)(v) ?? v) : optionText(v)
  // Two steps of a slider must not look the same, nor must 1500 W and 1504 W.
  const set = c.writable || c.setting
  if (c.unit === 'W' && !(set && v % 10)) return watts(v)
  if (c.unit === 'kWh' && !set) return kwh(v)
  if (c.unit === 'min' && v >= 60 && !(set && v % 1)) return [[Math.floor(Math.round(v) / 60), 'h'], [Math.round(v) % 60, 'min']].filter(([x]) => x).map(([x, u]) => `${x} ${unit(u as string)}`).join(' ')
  // A battery is empty two tenths of a volt below a full one.
  // And a kilowatt-hour costs a few cents.
  const digits = c.unit?.endsWith('/kWh') ? 4 : c.unit === 'min' && set ? 2 : c.unit?.startsWith('m³') ? 3 : c.unit === 'V' && Math.abs(v) < 100 ? 2 : ['°C', 'm/s', 'A', 'mm', 'mm/h', 'L/min', 'bar'].includes(c.unit ?? '') || !c.unit ? 1 : WHOLE.has(c.unit) ? 0 : Math.abs(v) < 1 ? 3 : Math.abs(v) < 100 ? 2 : 1
  // Five ninths, one degree of Fahrenheit, are no finer than a tenth.
  const fine = c.writable && c.step ? (String(c.step).split('.')[1]?.length ?? 0) : 0
  return `${n(v, Math.max(digits, fine > 6 ? 0 : fine))}${c.unit ? (/^[°%]/.test(c.unit) ? c.unit.replace('°C', '°') : ' ' + unit(c.unit)) : ''}`
}
/** What modes, programmes and states are called; the words makers have in common. */
const option = strings({
  en: {
    on: 'On', off: 'Off', auto: 'Auto', low: 'Low', medium: 'Medium', high: 'High', heat: 'Heating', cool: 'Cooling', heat_cool: 'Heating and cooling', dry: 'Drying', fan_only: 'Fan only', none: 'None', normal: 'Normal', sleep: 'Sleep', away: 'Away', home: 'At home', comfort: 'Comfort', boost: 'Boost', turbo: 'Turbo', vertical: 'Up and down', horizontal: 'Sideways', both: 'All ways',
    sunny: 'Clear', partly: 'Some clouds', cloudy: 'Overcast', fog: 'Fog', rain: 'Rain', thunder: 'Thunderstorm', hail: 'Hail', snow: 'Snow',
    idle: 'Idle', ready: 'Ready', standby: 'Standby', running: 'Running', heating: 'Heating up', paused: 'Paused', done: 'Finished', finished: 'Finished', error: 'Fault', docked: 'Docked', charging: 'Charging', cleaning: 'Cleaning', mowing: 'Mowing', returning: 'Going back', watering: 'Watering', feeding: 'Feeding', occupied: 'Occupied', playing: 'Playing', buffering: 'Loading',
    open: 'Open', closed: 'Closed', opening: 'Opening', closing: 'Closing', stopped: 'Stopped', do_open: 'Open', close: 'Close',
    start: 'Start', pause: 'Pause', stop: 'Stop', dock: 'To the dock', locate: 'Where are you?', play: 'Play', next: 'Next', previous: 'Previous', feed: 'Feed', water: 'Water', clean: 'Clean', press: 'Press',
    bake: 'Bake', grill: 'Grill', convection: 'Fan oven', defrost: 'Defrost', espresso: 'Espresso', coffee: 'Coffee', cappuccino: 'Cappuccino', eco: 'Eco', quick: 'Quick', intensive: 'Intensive', cotton: 'Cotton', synthetics: 'Synthetics', delicate: 'Delicate', quiet: 'Quiet', standard: 'Standard', strong: 'Strong', performance: 'Fast', electric: 'Electric', gas: 'Gas', heat_pump: 'Heat pump', high_demand: 'High demand', apps: 'Apps',
    delayed: 'Waiting to start', discharging: 'Discharging', keep_warm: 'Keeping warm', breeze: 'Breeze', silent: 'Silent', medium_low: 'Below medium', medium_high: 'Above medium', aux_heat: 'Extra heat', frost_guard: 'Frost protection', step_1: 'Step 1', step_2: 'Step 2', step_3: 'Step 3', boost_2: 'Boost 2',
    direct: 'Straight', natural: 'Natural', baby: 'Baby', level_1: 'Level 1', level_2: 'Level 2', level_3: 'Level 3', level_4: 'Level 4', manual: 'By hand', schedule: 'By schedule', smart: 'Smart', fast: 'Fast', slow: 'Slow', express: 'Express', stationary: 'Still', wet_cleaning: 'Mopping', dry_cleaning: 'Vacuuming', mixed_cleaning: 'Vacuuming and mopping', gentle: 'Gentle', spiral: 'Spiral', wall_follow: 'Along the walls', random: 'Random', white: 'White', colour: 'Colour', scene: 'Scene', music: 'Music', glass: 'Glasses', pre_rinse: 'Pre-rinse', double_espresso: 'Double espresso', americano: 'Americano', latte: 'Latte', max: 'Maximum', min: 'Minimum', one: '1', two: '2', three: '3', four: '4', five: '5', night: 'Night', humidity: 'By humidity',
    instant: 'At once', solar: 'From the sun', scheduled: 'To a set time', self_consumption: 'Own use first', autonomous: 'By price', backup: 'Kept for an outage', cooling: 'Cooling', circulate: 'Circulation', emergency_heat: 'Emergency heat',
    dhw: 'Hot water only', dhw_and_heating: 'Heating and hot water', dhw_and_heating_cooling: 'Heating, cooling and hot water', heating_cooling: 'Heating and cooling', efficient: 'Efficient', efficient_with_min_comfort: 'Efficient, never cold', luxury: 'Luxury', reduced: 'Lowered', holiday: 'Holiday',
  },
  ru: {
    on: 'Включено', off: 'Выключено', auto: 'Авто', low: 'Низкая', medium: 'Средняя', high: 'Высокая', heat: 'Нагрев', cool: 'Охлаждение', heat_cool: 'Нагрев и охлаждение', dry: 'Осушение', fan_only: 'Вентиляция', none: 'Нет', normal: 'Обычный', sleep: 'Сон', away: 'Никого нет', home: 'Дома', comfort: 'Комфорт', boost: 'Усиленный', turbo: 'Турбо', vertical: 'Вверх-вниз', horizontal: 'Вправо-влево', both: 'Во все стороны',
    sunny: 'Ясно', partly: 'Малооблачно', cloudy: 'Пасмурно', fog: 'Туман', rain: 'Дождь', thunder: 'Гроза', hail: 'Град', snow: 'Снег',
    idle: 'Ожидание', ready: 'Готово к работе', standby: 'Дежурный режим', running: 'Работает', heating: 'Разогрев', paused: 'Пауза', done: 'Готово', finished: 'Готово', error: 'Неисправность', docked: 'На базе', charging: 'Зарядка', cleaning: 'Уборка', mowing: 'Косит', returning: 'Едет на базу', watering: 'Полив', feeding: 'Выдача корма', occupied: 'Занято', playing: 'Играет', buffering: 'Загрузка',
    open: 'Открыто', closed: 'Закрыто', opening: 'Открывается', closing: 'Закрывается', stopped: 'Остановлено', do_open: 'Открыть', close: 'Закрыть',
    start: 'Пуск', pause: 'Пауза', stop: 'Стоп', dock: 'На базу', locate: 'Найти', play: 'Играть', next: 'Дальше', previous: 'Назад', feed: 'Покормить', water: 'Полить', clean: 'Очистить', press: 'Нажать',
    bake: 'Выпечка', grill: 'Гриль', convection: 'Конвекция', defrost: 'Разморозка', espresso: 'Эспрессо', coffee: 'Кофе', cappuccino: 'Капучино', eco: 'Эко', quick: 'Быстрая', intensive: 'Интенсивная', cotton: 'Хлопок', synthetics: 'Синтетика', delicate: 'Деликатная', quiet: 'Тихо', standard: 'Обычно', strong: 'Сильно', performance: 'Быстрый нагрев', electric: 'Электричество', gas: 'Газ', heat_pump: 'Тепловой насос', high_demand: 'Большой расход', apps: 'Приложения',
    delayed: 'Отложенный пуск', discharging: 'Разряжается', keep_warm: 'Подогрев', breeze: 'Бриз', silent: 'Тихий', medium_low: 'Ниже средней', medium_high: 'Выше средней', aux_heat: 'Дополнительный нагрев', frost_guard: 'Защита от замерзания', step_1: 'Ступень 1', step_2: 'Ступень 2', step_3: 'Ступень 3', boost_2: 'Усиленный 2',
    direct: 'Прямой поток', natural: 'Естественный', baby: 'Детский', level_1: 'Уровень 1', level_2: 'Уровень 2', level_3: 'Уровень 3', level_4: 'Уровень 4', manual: 'Вручную', schedule: 'По расписанию', smart: 'Умный', fast: 'Быстро', slow: 'Медленно', express: 'Экспресс', stationary: 'Неподвижно', wet_cleaning: 'Влажная уборка', dry_cleaning: 'Сухая уборка', mixed_cleaning: 'Сухая и влажная уборка', gentle: 'Бережный', spiral: 'По спирали', wall_follow: 'Вдоль стен', random: 'Случайный', white: 'Белый', colour: 'Цветной', scene: 'Сцена', music: 'Под музыку', glass: 'Стекло', pre_rinse: 'Ополаскивание', double_espresso: 'Двойной эспрессо', americano: 'Американо', latte: 'Латте', max: 'Максимум', min: 'Минимум', one: '1', two: '2', three: '3', four: '4', five: '5', night: 'Ночной', humidity: 'По влажности',
    instant: 'Сразу', solar: 'От солнца', scheduled: 'К заданному времени', self_consumption: 'Сначала для дома', autonomous: 'По тарифу', backup: 'Запас на случай отключения', cooling: 'Охлаждение', circulate: 'Циркуляция', emergency_heat: 'Аварийный нагрев',
    dhw: 'Только горячая вода', dhw_and_heating: 'Отопление и горячая вода', dhw_and_heating_cooling: 'Отопление, охлаждение и вода', heating_cooling: 'Отопление и охлаждение', efficient: 'Экономичный', efficient_with_min_comfort: 'Экономичный, без холода', luxury: 'Максимум', reduced: 'Пониженный', holiday: 'Отпуск',
  },
})
/** Makers write words as fan_only, medium-low or dhwAndHeating. A word nobody has translated is shown as they wrote it, only with spaces. */
export function optionText(o: string): string {
  const word = o.replace(/([a-z])([A-Z])/g, '$1_$2').replaceAll('-', '_').toLowerCase()
  return (option as (k: string) => string | undefined)(word) ?? (/^\w+$/.test(o) ? (word.includes('_') ? word : o).replaceAll('_', ' ') : o)
}

/** The label of a button. “Open” is a state too, and Russian has two words for the two. */
export const actionText = (o: string) => optionText(o === 'open' ? 'do_open' : o)
/** A button that can only be pressed is called by its name; one that has none says what it does. */
export const buttonName = (c: Pick<Capability, 'id' | 'name'>) => capName(c).replace(capName({ id: 'action' }), actionText('press'))

/** What a room is called, with its floor where another floor has one of the same name. */
export const titleOf = (home: Home | null, level: Level, room?: Room) => (room?.name && home?.levels.some((l) => l.rooms.some((r) => r !== room && r.name === room.name)) ? `${room.name}, ${level.name}` : room?.name)
/** Where a device stands: its placement, level and room, and what that is called. */
export function locate(home: Home | null, deviceId: Id) {
  for (const level of home?.levels ?? [])
    for (const p of level.placements)
      if (p.deviceId === deviceId) { const room = level.rooms.find((r) => r.id === p.roomId); return { level, placement: p, room, title: titleOf(home, level, room) } }
  return undefined
}
export const kindName = (d: Pick<Device, 'kind'>) => kindOf(d.kind)

const place = strings({ en: { outside: 'Outside' }, ru: { outside: 'Снаружи' } })
/** The room, the floor where nobody has given the room a name yet, or that it is outside. */
export const whereabouts = (at: NonNullable<ReturnType<typeof locate>>, outside = place('outside')) => at.title || (isOutdoors(at.level, at.placement) ? outside : at.level.name)
/** Where a device is, unless its name has said so already. */
export function placeOf(home: Home | null, d: Pick<Device, 'id' | 'name'>): string {
  const at = locate(home, d.id), where = at && whereabouts(at)
  return where && !matches(where, d.name) ? where : ''
}
/** A message of the hub in the language of the page. An automation has words of its own, so the device that set it off is named as well. */
export function told(n: Pick<Notice, 'title' | 'body' | 'deviceId'>, devices: Record<Id, Device>, home: Home | null) {
  const d = n.deviceId ? devices[n.deviceId] : undefined
  const text = [n.body && localize(n.body), d && !n.body.includes(d.name) && d.name].filter(Boolean).join(' · ')
  return { title: localize(n.title), text, place: d ? placeOf(home, { id: d.id, name: text }) : '' }
}

/** Every word somebody typed has to be there, in any order. */
export function matches(query: string, text: string): boolean {
  const plain = (s: string) => s.toLowerCase().replaceAll('ё', 'е')
  return plain(query).split(/\s+/).every((w) => plain(text).includes(w))
}

/** All that a device may be looked for by: its name, its room, and what it is, in the language of the page and in both of the code. */
export function deviceWords(d: Device, home: Home | null): string {
  const kind = kindOf(d.kind)
  return `${d.name} ${locate(home, d.id)?.title ?? ''} ${pick(kind)} ${kind.en} ${kind.ru} ${kind.search}`
}
