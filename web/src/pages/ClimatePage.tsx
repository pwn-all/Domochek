import { MapPin, Plus, Thermometer } from 'lucide-react'
import { useEffect, useMemo, useState, type ReactNode } from 'react'
import { locale, strings } from '../i18n'
import { get, type History, type Point } from '../lib/api'
import { insideNow, measured, outsideSensor, partsOf, placeOf, roomSensors, wholeStation, warmth } from '../lib/climate'
import { capName, locate, number, optionText, valueText } from '../lib/format'
import { go } from '../lib/router'
import { saveSettings, useStore } from '../lib/store'
import type { Capability, Device } from '../lib/types'
import { conditionIcon, skyIcon, useForecast, useWeather, type Forecast } from '../lib/weather'
import { Button, Card, Segmented, SelectField } from '../ui'
import { SourceLink } from '../ui/SourceLink'
import { HALF_HOUR, LineChart, type LineSeries } from '../ui/charts'
import { LocationField } from './settings-fields'

const t = strings({
  en: { title: 'Climate', outside: 'Outside', forecast: 'Next days', history: 'Weather history', rooms: 'In the rooms', compare: 'Rooms compared', day: '24 hours', week: '7 days', two: '14 days', metric: 'Reading', inside: 'Inside', mean: 'average of {n}', hot: 'Warmest', cold: 'Coolest', noPlace: 'Say where the home is, and the weather and the forecast appear here.', morePlace: 'Say where the home is, and the forecast appears too.', setPlace: 'Set the place', ownerPlace: 'The weather appears here once an administrator has set the place of the home.', addStation: 'Add a weather station', noForecast: 'The place is known, but the forecast is switched off.', useForecast: 'Switch on the forecast', later: 'The weather has not arrived yet.', silent: 'The sensors do not answer right now.', noSensor: 'Add the first temperature sensor, and the warmth and the humidity of the rooms appear here.', addSensor: 'Add a temperature sensor', source: 'Forecast and area history', fromStation: 'Measured by {name}', fromBoth: 'Measured by {name}, the rest from Open-Meteo', fromArea: 'For your area, from Open-Meteo', today: 'Today', min: 'low', max: 'high' },
  ru: { title: 'Климат', outside: 'Снаружи', forecast: 'Ближайшие дни', history: 'История погоды', rooms: 'В комнатах', compare: 'Сравнение комнат', day: '24 часа', week: '7 дней', two: '14 дней', metric: 'Показание', inside: 'Внутри', mean: 'в среднем, датчиков: {n}', hot: 'Теплее всего', cold: 'Прохладнее всего', noPlace: 'Укажите, где находится дом, и здесь появятся погода и прогноз.', morePlace: 'Укажите, где находится дом, и появится ещё и прогноз.', setPlace: 'Указать место', ownerPlace: 'Погода появится здесь, когда администратор укажет место дома.', addStation: 'Добавить метеостанцию', noForecast: 'Место известно, но прогноз выключен.', useForecast: 'Включить прогноз', later: 'Погода ещё не пришла.', silent: 'Датчики сейчас не отвечают.', noSensor: 'Добавьте первый датчик температуры, и здесь появятся тепло и влажность в комнатах.', addSensor: 'Добавить датчик температуры', source: 'Прогноз и история района', fromStation: 'Измеряет {name}', fromBoth: 'Измеряет {name}, остальное от Open-Meteo', fromArea: 'Для вашего района, по данным Open-Meteo', today: 'Сегодня', min: 'мин', max: 'макс' },
})
const DAY = 86_400_000

const AREA: [string, Capability][] = [
  ['temperature_2m', { id: 'temperature', type: 'number', unit: '°C' }], ['relative_humidity_2m', { id: 'humidity', type: 'number', unit: '%' }], ['precipitation', { id: 'rain', type: 'number', unit: 'mm' }],
  ['wind_speed_10m', { id: 'wind_speed', type: 'number', unit: 'm/s' }], ['uv_index', { id: 'uv_index', type: 'number' }], ['surface_pressure', { id: 'pressure', type: 'number', unit: 'hPa' }],
]
export default function ClimatePage() {
  const { devices, home } = useStore()
  const area = useForecast(), all = Object.values(devices)
  // A virtual station makes its numbers up, so a real forecast wins over it, and over one that is silent.
  const real = all.filter((d) => !area || d.adapter !== 'demo'), past = outsideSensor(home, real)
  const station = outsideSensor(home, real.filter((d) => d.online)) ?? (area ? undefined : past)
  const rooms = roomSensors(home, all), seen = station ?? past
  return (
    <div className="page-in">
      <h1>{t('title')}</h1>
      <div className="columns level">
        <Outside station={station && wholeStation(home, station, real)} area={area} />
        <Inside />
      </div>
      {area && <ForecastRow f={area} />}
      {(past || area) && <WeatherHistory parts={seen ? [seen, ...partsOf(home, seen, real, true).sort((a, b) => Number(b.online) - Number(a.online))] : []} area={area} />}
      {rooms.length > 0 && <Card title={t('rooms')}><ul className="rooms">{rooms.map((d) => <RoomClimate key={d.id} device={d} room={placeOf(home, d, rooms)} />)}</ul></Card>}
      {rooms.length > 1 && <Compare rooms={rooms} />}
      {area && <p className="hint">{t('source')}: <SourceLink /></p>}
    </div>
  )
}

const Fact = ({ name, children }: { name: string; children: ReactNode }) => <div><dt>{name}</dt><dd>{children}</dd></div>
const Big = ({ children }: { children: ReactNode }) => <div className="big"><dt className="sr">{capName({ id: 'temperature' })}</dt><dd>{children}</dd></div>

function Outside({ station, area }: { station: Device | undefined; area: Forecast | null }) {
  const now = useWeather(), sky = now?.condition, Icon = sky && conditionIcon(sky, now.strength, now.night)
  const caps = station?.capabilities.filter((c) => c.type !== 'stream' && c.id !== 'battery' && station.state[c.id] !== undefined && station.state[c.id] !== 'auto') ?? []
  const temp = caps.find((c) => c.id === 'temperature'), dir = station?.state.wind_direction
  // What the station lacks the forecast knows.
  const lacks = AREA.filter(([, c]) => area && ['temperature', 'humidity', 'wind_speed'].includes(c.id) && !caps.some((x) => x.id === c.id)).map(([, c]) => c.id)
  return (
    <Card title={t('outside')} actions={(station || area) && <span className="hint">{station ? t(lacks.length ? 'fromBoth' : 'fromStation', { name: station.name }) : t('fromArea')}</span>}>
      {(station || area) && (
        <dl className="weather-now">
          {temp ? <Big>{valueText(temp, station!.state.temperature)}</Big> : lacks.includes('temperature') && <Big>{number(area!.current.temperature_2m)}°</Big>}
          {Icon && <div className="sky-now"><Icon size={26} strokeWidth={1.5} aria-hidden />{optionText(sky)}</div>}
          {caps.filter((c) => c !== temp && c.id !== 'wind_direction').map((c) => (
            <Fact key={c.id} name={capName(c)}>{valueText(c, station!.state[c.id])}{c.id === 'wind_speed' && typeof dir === 'number' && <svg className="vane" viewBox="0 0 20 20" style={{ rotate: `${dir + 180}deg` }} aria-label={`${dir}°`}><path d="M10 2l5 15-5-3.5L5 17z" /></svg>}</Fact>
          ))}
          {lacks.includes('humidity') && <Fact name={capName({ id: 'humidity' })}>{area!.current.relative_humidity_2m}%</Fact>}
          {lacks.includes('wind_speed') && <Fact name={capName({ id: 'wind_speed' })}>{valueText(AREA[3]![1], area!.current.wind_speed_10m)}</Fact>}
        </dl>
      )}
      {station && !station.online && <p className="hint">{t('silent')}</p>}
      {!area && <AskPlace more={!!station} />}
    </Card>
  )
}

/** Where the home is, asked right in the card. `more`: a sensor already tells the weather, so only the forecast is missing. */
function AskPlace({ more }: { more: boolean }) {
  const settings = useStore((s) => s.settings), admin = useStore((s) => s.user?.admin)
  const [open, setOpen] = useState(false)
  if (!settings) return null
  const body = settings.location
    ? settings.forecast ? <p className="hint">{t('later')}</p> : <><p className="hint">{t('noForecast')}</p>{admin && <Button className="start" onClick={() => void saveSettings({ forecast: true })}>{t('useForecast')}</Button>}</>
    : !admin ? !more && <p className="hint">{t('ownerPlace')}</p>
    : more && !open ? <><p className="hint">{t('morePlace')}</p><Button className="start" icon={<MapPin size={18} />} onClick={() => setOpen(true)}>{t('setPlace')}</Button></>
    : <><p>{t(more ? 'morePlace' : 'noPlace')}</p><LocationField value={settings} onChange={(next) => void saveSettings({ location: next.location, forecast: next.forecast })} />{!more && <Button className="start" tone="quiet" icon={<Plus size={18} />} onClick={() => go('/?place=&kind=weather')}>{t('addStation')}</Button>}</>
  return body && <div className="place-ask stack">{body}</div>
}

function Inside() {
  const { devices, home, user } = useStore()
  const all = Object.values(devices), now = insideNow(home, all), where = (d: Device) => placeOf(home, d, roomSensors(home, all))
  return (
    <Card title={t('inside')} actions={now.temp !== null && now.told > 1 && <span className="hint">{t('mean', { n: now.told })}</span>}>
      {now.temp !== null ? (
        <dl className="weather-now">
          <Big>{number(now.temp)}°</Big>
          {now.humidity !== null && <Fact name={capName({ id: 'humidity' })}>{number(now.humidity, 0)}%</Fact>}
          {now.hot && now.cold && <><Fact name={t('hot')}>{where(now.hot.d)} {number(now.hot.v)}°</Fact><Fact name={t('cold')}>{where(now.cold.d)} {number(now.cold.v)}°</Fact></>}
        </dl>
      ) : now.count ? <p className="hint">{t('silent')}</p> : <div className="stack"><p>{t('noSensor')}</p>{user?.admin && <Button className="start" tone="primary" icon={<Plus size={18} />} onClick={() => go('/?place=&kind=climate_sensor')}>{t('addSensor')}</Button>}</div>}
    </Card>
  )
}

function ForecastRow({ f }: { f: Forecast }) {
  // The day before the first that is still to come: the day on which the clocks go back has 25 hours.
  const next = f.daily.time.findIndex((x) => x * 1000 > Date.now()), from = next < 0 ? f.daily.time.findIndex((x) => x * 1000 > Date.now() - DAY) : Math.max(0, next - 1)
  const days = f.daily.time.map((x, i) => ({ t: x * 1000, code: f.daily.weather_code[i]!, hi: f.daily.temperature_2m_max[i]!, lo: f.daily.temperature_2m_min[i]!, rain: f.daily.precipitation_sum[i]! })).slice(Math.max(0, from), from + 7)
  // Nothing newer than yesterday: the hub has been without the internet.
  if (from < 0) return null
  // The day at the house, wherever this is read. Noon is on it in summer and in winter.
  const weekday = (t: number) => new Date(t + DAY / 2 + (f.utc_offset_seconds ?? 0) * 1000).toLocaleDateString(locale(), { weekday: 'short', timeZone: 'UTC' })
  const lo = Math.min(...days.map((d) => d.lo)), span = Math.max(...days.map((d) => d.hi)) - lo || 1
  return (
    <Card title={t('forecast')} actions={<SourceLink />}>
      <ol className="forecast">
        {days.map((d, i) => {
          const Icon = skyIcon(d.code)
          return <li key={d.t}><span>{i ? weekday(d.t) : t('today')}</span><Icon size={24} strokeWidth={1.5} aria-hidden /><small className="num">{d.rain >= 0.1 ? valueText(AREA[2]![1], d.rain) : ''}</small><b className="num">{Math.round(d.hi)}°</b><i aria-hidden><u style={{ top: `${(1 - (d.hi - lo) / span) * 100}%`, bottom: `${((d.lo - lo) / span) * 100}%` }} /></i><span className="num" aria-label={`${t('min')} ${Math.round(d.lo)}°`}>{Math.round(d.lo)}°</span></li>
        })}
      </ol>
    </Card>
  )
}

const RANGES = { 1: 'day', 7: 'week', 14: 'two' } as const
type Days = '1' | '7' | '14'
const rangeOptions = () => (Object.entries(RANGES) as [Days, (typeof RANGES)[1]][]).map(([d, k]) => [d, t(k)] as const)

function useHistories(list: Device[], cap: string, days: Days) {
  const [data, setData] = useState<{ of: string; from: number; to: number; points: Record<string, Point[]> } | null>(null)
  const ids = list.map((d) => d.id).join(), of = `${ids} ${cap} ${days}`, ready = useStore((s) => s.link === 'live'), [turn, setTurn] = useState(0)
  // The page may stay open on a wall for days.
  useEffect(() => {
    const i = setInterval(() => setTurn((n) => n + 1), 5 * 60_000)
    return () => clearInterval(i)
  }, [])
  useEffect(() => {
    if (!ready) return
    let live = true
    const to = Date.now(), from = to - Number(days) * DAY
    void Promise.all(list.map((d) => get<History>(`/devices/${d.id}/history?cap=${encodeURIComponent(cap)}&from=${from}&to=${to}`).then((h) => [d.id, h.points] as const, () => [d.id, []] as const))).then((r) => live && setData({ of, from, to, points: Object.fromEntries(r) }))
    return () => { live = false }
  }, [ids, cap, days, ready, turn])
  // Degrees are not shown as percent while the percent are on their way, nor a day as two weeks.
  return data?.of === of ? data : null
}

/** `parts`: the station and whatever belongs to it, each with a history of its own. */
function WeatherHistory({ parts, area }: { parts: Device[]; area: Forecast | null }) {
  // Of several that could tell it, the first that does, and in its own unit.
  const all = parts.flatMap((d, i) => d.capabilities.filter((c) => c.type === 'number' && (!i || c.id !== 'battery') && (c.id !== 'temperature' || warmth(d))).map((c) => ({ d, c })))
  const found = [...new Set(all.map(({ c }) => c.id))].map((k) => { const of = all.filter(({ c }) => c.id === k); return of.find(({ d }) => d.state[k] !== undefined) ?? of[0]! })
  const caps = parts.length ? found.map(({ c }) => c) : AREA.map(([, c]) => c)
  const [id, setId] = useState('temperature')
  const [days, setDays] = useState<Days>('14')
  const cap = caps.find((c) => c.id === id) ?? caps[0]
  const source = found.find(({ c }) => c === cap)?.d
  const own = useHistories(source ? [source] : [], cap?.id ?? '', days)
  const series = useMemo((): { list: LineSeries[]; from: number; to: number } | null => {
    if (!cap) return null
    if (source) return own && { from: own.from, to: own.to, list: [{ name: capName(cap), color: 'var(--c1)', points: (own.points[source.id] ?? []).map((p) => ({ t: p.t, v: p.avg, min: p.min, max: p.max })) }] }
    const key = AREA.find(([, c]) => c.id === cap.id)?.[0], to = Date.now(), from = to - Number(days) * DAY
    if (!area || !key) return null
    return { from, to, list: [{ name: capName(cap), color: 'var(--c1)', points: area.hourly.time.map((x, i) => ({ t: x * 1000, v: area.hourly[key]![i]! })).filter((p) => p.t >= from && p.t <= to && p.v !== null) }] }
  }, [source, area, own, cap, days])
  if (!cap) return null
  return (
    <Card title={t('history')} actions={<Segmented label={t('history')} value={days} options={rangeOptions()} onChange={setDays} />}>
      <div className="metric"><SelectField label={t('metric')} value={cap.id} options={caps.map((c) => [c.id, capName(c)] as const)} onChange={setId} /></div>
      <div style={{ minHeight: 230 }}>{series && <LineChart every={HALF_HOUR} label={capName(cap)} series={series.list} from={series.from} to={series.to} format={(v) => valueText(cap, v)} />}</div>
    </Card>
  )
}

/** A device that was set up anew may still hold a reading it no longer names. */
const WARMTH: Capability = { id: 'temperature', type: 'number', unit: '°C' }

function RoomClimate({ device: d, room }: { device: Device; room: string }) {
  const temp = d.capabilities.find((c) => c.id === 'temperature') ?? WARMTH
  return (
    <li data-offline={!d.online}>
      <button type="button" onClick={() => (useStore.setState({ visit: d.id }), go('/'))}><Thermometer size={18} aria-hidden /><b>{room}</b></button>
      <span className="num big">{valueText(temp, d.state.temperature)}</span>
      {['humidity', 'co2'].map((id) => { const c = d.capabilities.find((c) => c.id === id); return <span key={id} className="num">{c && measured(d, id) ? valueText(c, d.state[id]) : ''}</span> })}
    </li>
  )
}

function Compare({ rooms }: { rooms: Device[] }) {
  const home = useStore((s) => s.home)
  const [days, setDays] = useState<Days>('1')
  // Three lines can be told apart by anyone; more rooms are one tap away in their own panels.
  const roomOf = (d: Device) => locate(home, d.id)?.room?.id ?? d.id, best = [...rooms].sort((a, b) => +b.online - +a.online || +(b.kind === 'climate_sensor') - +(a.kind === 'climate_sensor'))
  const list = best.filter((d, i) => best.findIndex((o) => roomOf(o) === roomOf(d)) === i).slice(0, 3)
  const data = useHistories(list, 'temperature', days)
  return (
    <Card title={t('compare')} actions={<Segmented label={t('compare')} value={days} options={rangeOptions()} onChange={setDays} />}>
      <div style={{ minHeight: 230 }}>{data && <LineChart every={HALF_HOUR} label={t('compare')} from={data.from} to={data.to} format={(v) => valueText(WARMTH, v)} series={list.map((d, i) => ({ name: locate(home, d.id)?.title ?? d.name, color: `var(--c${i + 1})`, points: (data.points[d.id] ?? []).map((p) => ({ t: p.t, v: p.avg })) }))} />}</div>
    </Card>
  )
}
