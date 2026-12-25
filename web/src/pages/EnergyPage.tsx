import { BatteryCharging, CarFront, ChartColumn, ChevronRight, Droplets, Flame, House, Lightbulb, Sun, TriangleAlert, UtilityPole, Zap } from 'lucide-react'
import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { locale, strings } from '../i18n'
import { get, type Energy, type Volume } from '../lib/api'
import { KindIcon, counts } from '../lib/device-ui'
import { kwh, locate, money, number, unit, volume, watts } from '../lib/format'
import { insightText, useInsights } from '../lib/insights'
import { STATS, type Stat } from '../lib/period'
import { link } from '../lib/router'
import { powerNow } from '../lib/power'
import { attempt, useStore } from '../lib/store'
import type { Device, DeviceKind } from '../lib/types'
import { Card, Empty, Figure, Segmented } from '../ui'
import { BarChart, type BarSeries } from '../ui/charts'

const t = strings({
  en: { title: 'Energy', day: 'Today', week: '7 days', month: '30 days', year: 'Year', used: 'Used', cost: 'Cost', earned: 'Earned by export', solar: 'From the sun', own: 'Own energy', ownHint: 'share of consumption that did not come from the grid', now: 'Right now', home: 'House', grid: 'Grid', gridOut: 'To the grid', battery: 'Battery', charging: 'Charging', discharging: 'Discharging', car: 'Car', chart: 'Where the energy came from', chartUse: 'Consumption', import: 'From the grid', discharge: 'From the battery', export: 'To the grid', charge: 'Into the battery', by: 'What used it', devices: 'Devices', rooms: 'Rooms', other: 'Not measured', otherHint: 'Lights, sockets and appliances without their own meter', outside: 'Outside', none: 'Nothing measures electricity yet', noneText: 'Add a smart plug, a main meter or a solar inverter: the hub will start counting by itself.', noMeter: 'Only devices that measure themselves are counted. Add a main meter to see the whole house.', water: 'Water', gas: 'Gas', perHour: 'Use by the hour', perDay: 'Use by the day', perMonth: 'Use by the month', noPrice: 'Set the price per m³ in the settings of the meter to see the cost.', tips: 'Worth knowing', tariff: 'Prices', compared: '{p} than the period before', more: '{n}% more', less: '{n}% less', yearAgo: '{p} than a year earlier', summary: 'Summary', electricity: 'Electricity', sun: 'Sun', details: 'All statistics' },
  ru: { title: 'Энергия', day: 'Сегодня', week: '7 дней', month: '30 дней', year: 'Год', used: 'Израсходовано', cost: 'Стоимость', earned: 'Заработано на отдаче', solar: 'От солнца', own: 'Своя энергия', ownHint: 'доля потребления, которая пришла не из сети', now: 'Прямо сейчас', home: 'Дом', grid: 'Сеть', gridOut: 'В сеть', battery: 'Аккумулятор', charging: 'Заряжается', discharging: 'Отдаёт', car: 'Авто', chart: 'Откуда пришла энергия', chartUse: 'Потребление', import: 'Из сети', discharge: 'Из аккумулятора', export: 'В сеть', charge: 'В аккумулятор', by: 'На что потрачено', devices: 'Устройства', rooms: 'Комнаты', other: 'Без измерения', otherHint: 'Свет, розетки и техника без своего счётчика', outside: 'Снаружи', none: 'Электричество пока никто не измеряет', noneText: 'Добавьте умную розетку, вводной счётчик или солнечный инвертор: хаб начнёт считать сам.', noMeter: 'Учтены только устройства, которые измеряют себя сами. Чтобы видеть весь дом, добавьте вводной счётчик.', water: 'Вода', gas: 'Газ', perHour: 'Расход по часам', perDay: 'Расход по дням', perMonth: 'Расход по месяцам', noPrice: 'Чтобы видеть стоимость, укажите цену за м³ в настройках счётчика.', tips: 'Стоит знать', tariff: 'Цены', compared: '{p}, чем за предыдущий период', more: 'На {n}% больше', less: 'На {n}% меньше', yearAgo: '{p}, чем год назад', summary: 'Сводка', electricity: 'Электричество', sun: 'Солнце', details: 'Вся статистика' },
})
const TAB: Record<Stat, [Parameters<typeof t>[0], typeof Sun]> = { electricity: ['electricity', Zap], solar: ['sun', Sun], water: ['water', Droplets], gas: ['gas', Flame] }
const isMeasured = (d: Device) => d.capabilities.some((c) => c.id === 'power' || c.id === 'energy')
/** What this home counts, and so which pages of statistics it has. */
export const statsOf = (devices: Device[]) => STATS.filter((s) => devices.some((d) => (s === 'electricity' ? isMeasured(d) : s === 'solar' ? d.kind === 'solar' : counts(d) === s)))

export function EnergyTabs({ at, search = '' }: { at: Stat | null; search?: string }) {
  const devices = useStore((s) => s.devices), row = useRef<HTMLElement>(null)
  useEffect(() => { const on = row.current?.querySelector<HTMLElement>('[aria-current]'); if (on) row.current!.scrollLeft = on.offsetLeft - (row.current!.clientWidth - on.offsetWidth) / 2 }, [])
  const tab = (to: string, on: boolean, name: string, Icon: typeof Sun) => <a key={to} {...link(to)} aria-current={on ? 'page' : undefined}><Icon size={18} strokeWidth={1.75} aria-hidden />{name}</a>
  return (
    <nav className="stat-tabs" aria-label={t('title')} ref={row}>
      {tab('/energy', !at, t('summary'), ChartColumn)}
      {statsOf(Object.values(devices)).map((s) => tab(`/energy/${s}${search}`, s === at, t(TAB[s][0]), TAB[s][1]))}
    </nav>
  )
}

/** Where the electricity came from and where it went, or only how much was used when no main meter says so. */
export function sources({ hasMeter, buckets }: Energy): BarSeries[] {
  const one = (name: Parameters<typeof t>[0], color: string, k: 'import' | 'solar' | 'discharge' | 'export' | 'charge' | 'consumption', down?: boolean) => ({ name: t(name), color: `var(--${color})`, down, values: buckets.map((b) => b[k]) })
  return hasMeter ? [one('import', 'c1', 'import'), one('discharge', 'c2', 'discharge'), one('solar', 'c3', 'solar'), one('export', 'c4', 'export', true), one('charge', 'c5', 'charge', true)] : [one('chartUse', 'c1', 'consumption')]
}

type Range = 'day' | 'week' | 'month' | 'year'
export default function EnergyPage() {
  const { devices, home, settings } = useStore()
  const [range, setRange] = useState<Range>('day')
  const [by, setBy] = useState<'devices' | 'rooms'>('devices')
  const [data, setData] = useState<{ e: Energy; range: Range } | null>(null)
  const [stale, setStale] = useState(false)
  const insights = useInsights().filter((i) => ['base_load', 'usage_high', 'usage_low', 'open_while_heating'].includes(i.code))
  const currency = settings?.currency ?? 'EUR'

  useEffect(() => {
    let live = true
    const load = async () => {
      setStale(true)
      const e = await attempt(get<Energy>(`/energy?range=${range}`))
      if (live) setStale(false), e && setData({ e, range })
    }
    void load()
    const i = setInterval(load, 60_000)
    return () => { live = false; clearInterval(i) }
  }, [range, settings?.tariff])

  const chart = useMemo(() => {
    if (!data) return null
    const { buckets } = data.e
    const [opts, long]: [Intl.DateTimeFormatOptions, Intl.DateTimeFormatOptions] = data.range === 'day' ? [{ hour: '2-digit' }, { hour: '2-digit', minute: '2-digit' }]
      : data.range === 'year' ? [{ month: 'short' }, { month: 'long', year: 'numeric' }] : [data.range === 'week' ? { weekday: 'short' } : { day: 'numeric' }, { weekday: 'long', day: 'numeric', month: 'long' }]
    const text = (o: Intl.DateTimeFormatOptions) => buckets.map((b) => new Date(b.local).toLocaleString(locale(), o))
    return { labels: text(opts), titles: text(long), series: sources(data.e) }
  }, [data])

  const all = Object.values(devices), measured = all.some(isMeasured), counted = (['water', 'gas'] as const).filter((k) => all.some((d) => counts(d) === k))
  if (!measured && !counted.length) return <div className="page-in"><h1>{t('title')}</h1><Empty icon={<UtilityPole size={32} strokeWidth={1.25} />} title={t('none')}><p>{t('noneText')}</p></Empty></div>

  const total = data?.e.total
  const own = total && total.consumption > 0 ? Math.max(0, Math.min(1, 1 - total.import / total.consumption)) : 0
  return (
    <div className="page-in">
      <header className="page-head"><h1>{t('title')}</h1><Segmented label={t('title')} value={range} onChange={setRange} options={[['day', t('day')], ['week', t('week')], ['month', t('month')], ['year', t('year')]]} /></header>
      <EnergyTabs at={null} />
      {measured && <NowStrip />}
      {measured && total && (
        <div className="energy-main" style={{ opacity: stale && data.range !== range ? 0.55 : 1 }}>
          <Card className="figures">
            <Hero label={t('used')} text={kwh(total.consumption)}><Compared now={total.consumption} before={data.e.before.consumption} from={0.5} /></Hero>
            <dl className="figure-list">
              <div><dt>{t('cost')}</dt><dd>{money(total.cost, currency)}</dd></div>
              {total.income > 0 && <div><dt>{t('earned')}</dt><dd>{money(total.income, currency)}</dd></div>}
              {total.solar > 0 && <div><dt>{t('solar')}</dt><dd>{kwh(total.solar)}</dd></div>}
              {data.e.hasMeter && own > 0 && <div><dt title={t('ownHint')}>{t('own')}</dt><dd>{number(own * 100, 0)}%</dd></div>}
            </dl>
          </Card>
          <Card title={`${data.e.hasMeter ? t('chart') : t('chartUse')}, ${unit('kWh')}`} className="grow" actions={<Details of="electricity" />}>
            {chart && <BarChart label={t('chart')} labels={chart.labels} titles={chart.titles} series={chart.series} format={(v) => `${number(v, v < 10 ? 2 : 0)}`} />}
            {!data.e.hasMeter && <p className="hint">{t('noMeter')}</p>}
          </Card>
        </div>
      )}
      {data && chart && counted.map((k) => <Counted key={k} of={k} list={data.e.volumes.filter((v) => v.cap === k)} title={t(data.range === 'day' ? 'perHour' : data.range === 'year' ? 'perMonth' : 'perDay')} labels={chart.labels} titles={chart.titles} currency={currency} stale={stale && data.range !== range} />)}
      <div className="columns">
        {measured && data && (
          <Card title={t('by')} actions={<Segmented label={t('by')} value={by} onChange={setBy} options={[['devices', t('devices')], ['rooms', t('rooms')]]} />}>
            <Users e={data.e} by={by} currency={currency} home={home} />
          </Card>
        )}
        {insights.length > 0 && <Card title={t('tips')}><ul className="tips">{insights.map((i) => <li key={i.code} data-level={i.level}>{i.level === 'info' ? <Lightbulb size={18} aria-hidden /> : <TriangleAlert size={18} aria-hidden />}<span>{insightText(i, devices, currency)}</span></li>)}</ul></Card>}
      </div>
      <p className="hint"><a {...link('/settings/prices')}>{t('tariff')}</a>: {money(settings?.tariff.price ?? 0, currency)} / {unit('kWh')}{settings?.tariff.zones.map((z) => ` · ${z.name} ${money(z.price, currency)}`)}</p>
    </div>
  )
}

const Details = ({ of }: { of: Stat }) => <a className="to-stats" {...link('/energy/' + of)}>{t('details')}<ChevronRight size={16} aria-hidden /></a>

/** The one number of a card. Five years of kilowatt-hours are long, so they are set a little smaller. */
export const Hero = ({ label, text, children }: { label: string; text: string; children?: ReactNode }) => <div className="hero-figure"><span>{label}</span><b className="num" data-long={text.length > 9 || undefined}><Figure text={text} /></b>{children}</div>

/** Said only when there was enough before to compare with. */
export function Compared({ now, before, from, year }: { now: number; before: number; from: number; year?: boolean }) {
  const change = before > from ? Math.round((now / before - 1) * 100) : 0
  return change !== 0 && <small>{t(year ? 'yearAgo' : 'compared', { p: t(change > 0 ? 'more' : 'less', { n: Math.abs(change) }) })}</small>
}

/** Water or gas over the same period, all its meters together and each one by name. */
function Counted({ of, list, title, labels, titles, currency, stale }: { of: 'water' | 'gas'; list: Volume[]; title: string; labels: string[]; titles: string[]; currency: string; stale: boolean }) {
  const devices = useStore((s) => s.devices)
  const sum = (f: (v: Volume) => number) => list.reduce((a, v) => a + f(v), 0)
  const cost = sum((v) => v.cost)
  return (
    <div className="energy-main" style={{ opacity: stale ? 0.55 : 1 }}>
      <Card className="figures">
        <Hero label={t(of)} text={volume(sum((v) => v.total), of)}><Compared now={sum((v) => v.total)} before={sum((v) => v.before)} from={0.05} /></Hero>
        {(cost > 0 || list.length > 1) && <dl className="figure-list">
          {cost > 0 && <div><dt>{t('cost')}</dt><dd>{money(cost, currency)}</dd></div>}
          {list.length > 1 && list.map((v) => <div key={v.deviceId}><dt>{devices[v.deviceId]?.name}</dt><dd>{volume(v.total, of)}</dd></div>)}
        </dl>}
        {list.some((v) => !devices[v.deviceId]?.price) && <p className="hint">{t('noPrice')}</p>}
      </Card>
      <Card title={title} className="grow" actions={<Details of={of} />}>
        <BarChart label={`${t(of)}: ${title}`} labels={labels} titles={titles} series={[{ name: t(of), color: 'var(--c1)', values: labels.map((_, i) => sum((v) => v.buckets[i] ?? 0)) }]} format={(v) => volume(v, of)} />
      </Card>
    </div>
  )
}

export function Users({ e, by, currency, home }: { e: Energy; by: 'devices' | 'rooms'; currency: string; home: ReturnType<typeof useStore.getState>['home'] }) {
  const devices = useStore((s) => s.devices)
  const rows = useMemo(() => {
    const map = new Map<string, { name: string; kind: DeviceKind | null; kwh: number; cost: number }>()
    for (const d of e.devices) {
      const dev = devices[d.deviceId]
      if (!dev) continue
      const room = locate(home, dev.id)?.room
      const key = by === 'devices' ? dev.id : (room?.id ?? '-')
      const r = map.get(key) ?? { name: by === 'devices' ? dev.name : (room?.name ?? t('outside')), kind: by === 'devices' ? dev.kind : null, kwh: 0, cost: 0 }
      r.kwh += d.kwh
      r.cost += d.cost
      map.set(key, r)
    }
    const list = [...map.entries()].map(([key, r]) => ({ key, ...r })).filter((r) => r.kwh > 0.001).sort((a, b) => b.kwh - a.kwh)
    const rest = e.hasMeter ? e.total.consumption - list.reduce((a, r) => a + r.kwh, 0) : 0
    return { list, rest }
  }, [e, by, devices, home])
  const top = Math.max(rows.rest, rows.list[0]?.kwh ?? 0, 0.001)
  return (
    <ul className="users">
      {rows.list.slice(0, 12).map((r) => <li key={r.key}><span className="user-name">{r.kind && <KindIcon kind={r.kind} size={18} />}{r.name}</span><span className="num">{kwh(r.kwh)}<small>{money(r.cost, currency)}</small></span><i style={{ width: `${(r.kwh / top) * 100}%` }} /></li>)}
      {rows.rest > 0.01 && <li className="rest"><span className="user-name" title={t('otherHint')}>{t('other')}</span><span className="num">{kwh(rows.rest)}</span><i style={{ width: `${(rows.rest / top) * 100}%` }} /></li>}
    </ul>
  )
}

/** Live power between the four places energy can be. Arrows follow the sign, movement its size. */
function NowStrip() {
  const devices = useStore((s) => s.devices)
  const { grid, sun, battery: bat, car, house } = powerNow(Object.values(devices))
  const soc = Object.values(devices).find((d) => d.kind === 'battery')?.state.soc
  const cell = (key: string, icon: React.ReactNode, name: string, w: number | null, flow: 'in' | 'out' | null, extra?: string) =>
    w !== null && <div key={key} className="now-cell" data-flow={w ? flow : null} style={{ '--speed': `${Math.max(0.6, 3 - Math.log10(Math.abs(w) + 1) * 0.65)}s` } as React.CSSProperties}>{icon}<span>{name}</span><b className="num"><Figure text={watts(Math.abs(w))} /></b>{extra && <small>{extra}</small>}</div>
  return (
    <section className="now" aria-label={t('now')}>
      {cell('sun', <Sun size={20} />, t('solar'), sun, 'in')}
      {cell('grid', <UtilityPole size={20} />, (grid ?? 0) < 0 ? t('gridOut') : t('grid'), grid, (grid ?? 0) < 0 ? 'out' : 'in')}
      {cell('bat', <BatteryCharging size={20} />, t('battery'), bat, (bat ?? 0) > 0 ? 'out' : 'in', [bat ? t(bat > 0 ? 'charging' : 'discharging') : '', typeof soc === 'number' ? `${soc}%` : ''].filter(Boolean).join(', '))}
      {cell('home', <House size={20} />, t('home'), house, 'out')}
      {car !== null && car > 0 && cell('car', <CarFront size={20} />, t('car'), car, 'out')}
    </section>
  )
}
