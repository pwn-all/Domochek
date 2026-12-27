import { LocateFixed, Plus, Search, Trash2 } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { locale, strings } from '../i18n'
import { get, type Settings, type Zone } from '../lib/api'
import { same } from '../lib/geometry'
import { attempt, toast } from '../lib/store'
import { Button, IconButton, NumberField, SelectField, SwitchRow, TextField } from '../ui'

const t = strings({
  en: { price: 'Price per kWh', night: 'Price depends on the time', nightHint: 'Night, weekend or peak rates', currency: 'Currency', feedIn: 'Paid for exported kWh', zone: 'Name', from: 'From', to: 'To', zonePrice: 'Price', addZone: 'Add a rate', removeZone: 'Remove this rate', days: 'Days', nightName: 'Night', city: 'Town or city', cityHint: 'The name is looked up at open-meteo.com. Coordinates are kept on the hub.', find: 'Find', here: 'Use my position', hereDenied: 'This browser may not tell the position. Allow it in its settings, or enter the town.', hereUnknown: 'The position could not be found. Enter the town.', none: 'Nothing found', set: 'Set to {name}', forecast: 'Weather forecast', forecastHint: 'Asks open-meteo.com for this area, rounded to about a kilometre' },
  ru: { price: 'Цена за кВт·ч', night: 'Цена зависит от времени', nightHint: 'Ночной, выходной или пиковый тариф', currency: 'Валюта', feedIn: 'Платят за отданный кВт·ч', zone: 'Название', from: 'С', to: 'До', zonePrice: 'Цена', addZone: 'Добавить тариф', removeZone: 'Удалить тариф', days: 'Дни', nightName: 'Ночь', city: 'Город', cityHint: 'Название ищется на open-meteo.com. Координаты хранятся на хабе.', find: 'Найти', here: 'Моё местоположение', hereDenied: 'Браузеру не разрешено сообщать местоположение. Разрешите это в его настройках или введите город.', hereUnknown: 'Местоположение не определилось. Введите город.', none: 'Ничего не найдено', set: 'Выбрано: {name}', forecast: 'Прогноз погоды', forecastHint: 'Запрашивается на open-meteo.com для этого района, с точностью около километра' },
})
const weekday = (n: number) => new Date(2024, 0, n).toLocaleDateString(locale(), { weekday: 'short' })
/** “ (Sat, Sun)”, and nothing for every day. */
export const onDays = (days: number[]) => (days.length ? ` (${days.map(weekday).join(', ')})` : '')
/** None chosen means every day. */
export const Days = ({ value, onChange }: { value: number[]; onChange: (v: number[]) => void }) => (
  <div className="days" role="group" aria-label={t('days')}>{[1, 2, 3, 4, 5, 6, 7].map((n) => <button key={n} type="button" aria-pressed={!value.length || value.includes(n)} onClick={() => { const now = value.length ? value : [1, 2, 3, 4, 5, 6, 7]; const next = now.includes(n) ? now.filter((d) => d !== n) : [...now, n].sort(); onChange(next.length === 7 || !next.length ? [] : next) }}>{weekday(n)}</button>)}</div>
)
/** Only what differs. */
export const touched = <T extends object>(next: T, now: T) => Object.fromEntries(Object.entries(next).filter(([k, v]) => !same(v, now[k as keyof T]))) as Partial<T>

interface Props { value: Settings; onChange: (s: Settings) => void }

const CURRENCIES = ['EUR', 'USD', 'GBP', 'UAH', 'RUB', 'BYN', 'KZT', 'PLN', 'CZK', 'CHF', 'SEK', 'NOK', 'DKK', 'TRY', 'GEL', 'AMD', 'ILS', 'INR', 'CNY', 'JPY', 'CAD', 'AUD', 'BRL'] as const

export function TariffFields({ value, onChange, compact }: Props & { compact?: boolean }) {
  const { tariff } = value
  const set = (patch: Partial<Settings['tariff']>) => onChange({ ...value, tariff: { ...tariff, ...patch } })
  // Switched off by mistake and on again, they are as they were.
  const was = useRef<Zone[]>([])
  const zone = (i: number, patch: Partial<Zone>) => set({ zones: tariff.zones.map((z, k) => (k === i ? { ...z, ...patch } : z)) })
  return (
    <div className="stack">
      <div className="grid2">
        <NumberField signed label={t('price')} value={tariff.price} onChange={(price) => set({ price })} />
        <SelectField label={t('currency')} value={value.currency as (typeof CURRENCIES)[number]} options={CURRENCIES.map((c) => [c, c] as const)} onChange={(currency) => onChange({ ...value, currency })} />
        {!compact && <NumberField signed label={t('feedIn')} value={tariff.feedIn} onChange={(feedIn) => set({ feedIn })} />}
      </div>
      <SwitchRow label={t('night')} hint={t('nightHint')} checked={tariff.zones.length > 0}
        onChange={(on) => { if (!on) was.current = tariff.zones; set({ zones: !on ? [] : was.current.length ? was.current : [{ name: t('nightName'), from: '23:00', to: '07:00', price: +(tariff.price / 2).toFixed(3), days: [] }] }) }} />
      {tariff.zones.map((z, i) => (
        <div key={i} className="zone">
          <TextField label={t('zone')} value={z.name} onChange={(name) => zone(i, { name })} />
          <TextField label={t('from')} type="time" value={z.from} onChange={(from) => zone(i, { from })} />
          <TextField label={t('to')} type="time" value={z.to} onChange={(to) => zone(i, { to })} />
          <NumberField signed label={t('zonePrice')} value={z.price} onChange={(price) => zone(i, { price })} />
          <IconButton label={t('removeZone')} onClick={() => { if (tariff.zones.length === 1) was.current = []; set({ zones: tariff.zones.filter((_, k) => k !== i) }) }}><Trash2 size={18} /></IconButton>
          <Days value={z.days} onChange={(days) => zone(i, { days })} />
        </div>
      ))}
      {tariff.zones.length > 0 && tariff.zones.length < 6 && <Button className="start" tone="quiet" icon={<Plus size={18} />} onClick={() => set({ zones: [...tariff.zones, { name: '', from: '17:00', to: '20:00', price: tariff.price, days: [] }] })}>{t('addZone')}</Button>}
    </div>
  )
}

interface Place { name: string; country?: string; admin1?: string; latitude: number; longitude: number }

export function LocationField({ value, onChange }: Props) {
  const [query, setQuery] = useState('')
  const [found, setFound] = useState<Place[] | null>(null)
  const [busy, setBusy] = useState(false)
  const latest = useRef({ value, onChange })
  latest.current = { value, onChange }
  // The satellites may answer when another section is open.
  const open = useRef(true), turn = useRef(0)
  useEffect(() => { open.current = true; return () => { open.current = false } }, [])
  const pick = (lat: number, lon: number, name: string) => {
    // Finding the place takes a while, and something else may have been typed meanwhile.
    turn.current++
    latest.current.onChange({ ...latest.current.value, location: { lat: +lat.toFixed(4), lon: +lon.toFixed(4), name }, forecast: true })
    setFound(null)
    setQuery('')
  }
  async function find(e: React.FormEvent) {
    e.preventDefault()
    if (!query.trim()) return
    setBusy(true)
    const r = await attempt(get<{ results?: Place[] }>(`/geocode?q=${encodeURIComponent(query.trim())}`))
    if (r) setFound(r.results ?? [])
    setBusy(false)
  }
  return (
    <div className="stack">
      <form className="find" onSubmit={find}>
        <TextField label={t('city')} hint={value.location ? t('set', { name: value.location.name || `${value.location.lat}, ${value.location.lon}` }) : t('cityHint')} value={query} onChange={setQuery} type="search" />
        <Button type="submit" busy={busy} icon={<Search size={18} />}>{t('find')}</Button>
      </form>
      {found && (found.length ? (
        <ul className="pick-list">{found.map((p, i) => <li key={i}><button type="button" onClick={() => pick(p.latitude, p.longitude, p.name)}><b>{p.name}</b><span>{[p.admin1, p.country].filter(Boolean).join(', ')}</span></button></li>)}</ul>
      ) : <p className="hint">{t('none')}</p>)}
      {isSecureContext && 'geolocation' in navigator && <Button className="start" tone="quiet" icon={<LocateFixed size={18} />} onClick={() => { const mine = ++turn.current; navigator.geolocation.getCurrentPosition((p) => open.current && mine === turn.current && pick(p.coords.latitude, p.coords.longitude, ''), (e) => { if (open.current && mine === turn.current) toast(t(e.code === e.PERMISSION_DENIED ? 'hereDenied' : 'hereUnknown'), 'error') }) }}>{t('here')}</Button>}
      {value.location && <SwitchRow label={t('forecast')} hint={t('forecastHint')} checked={value.forecast} onChange={(forecast) => onChange({ ...value, forecast })} />}
    </div>
  )
}
