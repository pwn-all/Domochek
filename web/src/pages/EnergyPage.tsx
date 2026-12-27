import { BatteryCharging, CarFront, ChartColumn, ChevronRight, Droplets, Flame, House, Lightbulb, Sun, TriangleAlert, UtilityPole, Zap } from 'lucide-react'
import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { strings } from '../i18n'
import { get, type Energy, type Volume } from '../lib/api'
import { standsOutside } from '../lib/climate'
import { KindIcon, counts } from '../lib/device-ui'
import { clocks, kwh, locate, money, number, price, unit, volume, watts } from '../lib/format'
import { insightText, useInsights } from '../lib/insights'
import { STATS, type Stat } from '../lib/period'
import { link } from '../lib/router'
import { measuresPower, powerNow, powerOf, unpriced } from '../lib/power'
import { attempt, useStore } from '../lib/store'
import type { Device, DeviceKind } from '../lib/types'
import { Button, Card, Empty, Figure, Segmented } from '../ui'
import { BarChart, type BarSeries } from '../ui/charts'

const t = strings({
  en: { title: 'Energy', day: 'Today', week: '7 days', month: '30 days', year: 'Year', used: 'Used', cost: 'Cost', earned: 'Earned by export', solar: 'From the sun', own: 'Own energy', ownHint: 'share of consumption that did not come from the grid', now: 'Right now', home: 'House', grid: 'Grid', gridOut: 'To the grid', battery: 'Battery', charging: 'Charging', discharging: 'Discharging', car: 'Car', chart: 'Where the energy came from', chartUse: 'Consumption', early: 'Without the main meter', import: 'From the grid', discharge: 'From the battery', export: 'To the grid', charge: 'Into the battery', by: 'What used it', devices: 'Devices', rooms: 'Rooms', other: 'Not measured', otherHint: 'Lights, sockets and appliances without their own meter', outside: 'Outside', noRoom: 'Without a room', others: '{n} more', none: 'Nothing measures electricity yet', silent: 'No numbers for this period', silentText: 'The hub has not sent them. The page asks again as soon as there is a connection.', again: 'Try again', noneText: 'Add a smart plug, a main meter or a solar inverter: the hub will start counting by itself.', noMeter: 'Only devices that measure themselves are counted. Add a main meter to see the whole house.', water: 'Water', gas: 'Gas', perHour: 'Use by the hour', perDay: 'Use by the day', perMonth: 'Use by the month', noPrice: 'Set the price per m³ in the settings of the meter to see the cost.', unpriced: 'Without {list}: no price is entered there.', tips: 'Worth knowing', tariff: 'Prices', compared: '{p} than the period before', more: '{n}% more', less: '{n}% less', yearAgo: '{p} than a year earlier', summary: 'Summary', electricity: 'Electricity', sun: 'Sun', details: 'All statistics' },
  ru: { title: 'Энергия', day: 'Сегодня', week: '7 дней', month: '30 дней', year: 'Год', used: 'Израсходовано', cost: 'Стоимость', earned: 'Заработано на отдаче', solar: 'От солнца', own: 'Своя энергия', ownHint: 'доля потребления, которая пришла не из сети', now: 'Прямо сейчас', home: 'Дом', grid: 'Сеть', gridOut: 'В сеть', battery: 'Аккумулятор', charging: 'Заряжается', discharging: 'Отдаёт', car: 'Авто', chart: 'Откуда пришла энергия', chartUse: 'Потребление', early: 'Без вводного счётчика', import: 'Из сети', discharge: 'Из аккумулятора', export: 'В сеть', charge: 'В аккумулятор', by: 'На что потрачено', devices: 'Устройства', rooms: 'Комнаты', other: 'Без измерения', otherHint: 'Свет, розетки и техника без своего счётчика', outside: 'Снаружи', noRoom: 'Без комнаты', others: 'Ещё {n}', none: 'Электричество пока никто не измеряет', silent: 'За этот период чисел нет', silentText: 'Хаб их не прислал. Как только связь появится, страница спросит снова.', again: 'Повторить', noneText: 'Добавьте умную розетку, вводной счётчик или солнечный инвертор: хаб начнёт считать сам.', noMeter: 'Учтены только устройства, которые измеряют себя сами. Чтобы видеть весь дом, добавьте вводной счётчик.', water: 'Вода', gas: 'Газ', perHour: 'Расход по часам', perDay: 'Расход по дням', perMonth: 'Расход по месяцам', noPrice: 'Чтобы видеть стоимость, укажите цену за м³ в настройках счётчика.', unpriced: 'Без учёта: {list}. Там не указана цена.', tips: 'Стоит знать', tariff: 'Цены', compared: '{p}, чем за предыдущий период', more: 'На {n}% больше', less: 'На {n}% меньше', yearAgo: '{p}, чем год назад', summary: 'Сводка', electricity: 'Электричество', sun: 'Солнце', details: 'Вся статистика' },
})
const TAB: Record<Stat, [Parameters<typeof t>[0], typeof Sun]> = { electricity: ['electricity', Zap], solar: ['sun', Sun], water: ['water', Droplets], gas: ['gas', Flame] }
/** What this home counts, and so which pages of statistics it has. */
export const statsOf = (devices: Device[]) => STATS.filter((s) => devices.some((d) => (s === 'electricity' ? measuresPower(d) : s === 'solar' ? d.kind === 'solar' : counts(d) === s)))

export function EnergyTabs({ at, search = '', since }: { at: Stat | null; search?: string; /** What was measured once keeps its page. */ since?: Energy['since'] }) {
  const devices = useStore((s) => s.devices), row = useRef<HTMLElement>(null)
  useEffect(() => { const on = row.current?.querySelector<HTMLElement>('[aria-current]'); if (on) row.current!.scrollLeft = on.offsetLeft - (row.current!.clientWidth - on.offsetWidth) / 2 }, [])
  const tab = (to: string, on: boolean, name: string, Icon: typeof Sun) => <a key={to} {...link(to)} aria-current={on ? 'page' : undefined}><Icon size={18} strokeWidth={1.75} aria-hidden />{name}</a>
  return (
    <nav className="stat-tabs" aria-label={t('title')} ref={row}>
      {tab('/energy', !at, t('summary'), ChartColumn)}
      {STATS.filter((s) => s === at || !!since?.[s] || statsOf(Object.values(devices)).includes(s)).map((s) => tab(`/energy/${s}${search}`, s === at, t(TAB[s][0]), TAB[s][1]))}
    </nav>
  )
}

/** Where the electricity came from and where it went, or only how much was used when no main meter says so. */
export function sources({ hasMeter, buckets }: Energy): BarSeries[] {
  const one = (name: Parameters<typeof t>[0], color: string, k: 'import' | 'solar' | 'discharge' | 'export' | 'charge' | 'consumption', down?: boolean) => ({ name: t(name), color: `var(--${color})`, down, values: buckets.map((b) => b[k]) })
  if (!hasMeter) return [one('chartUse', 'c1', 'consumption')]
  // Before there was a main meter, and while it is silent, devices are counted that measure themselves; nobody knows where theirs came from.
  const early = buckets.map((b) => b.unmetered)
  return [one('import', 'c1', 'import'), one('discharge', 'c2', 'discharge'), one('solar', 'c3', 'solar'), one('export', 'c4', 'export', true), one('charge', 'c5', 'charge', true), ...(early.some(Boolean) ? [{ name: t('early'), color: 'var(--ink-2)', values: early }] : [])]
}

/** What was used, by where it came from: together that is all of it. */
export function origins({ hasMeter, buckets }: Energy): BarSeries[] {
  if (!hasMeter) return [{ name: t('chartUse'), color: 'var(--c1)', values: buckets.map((b) => b.consumption) }]
  const slots = buckets.map((b) => ({ import: Math.max(0, +(b.consumption - b.fromSun - b.fromBattery - b.unmetered).toFixed(6)), discharge: b.fromBattery, solar: b.fromSun, early: b.unmetered }))
  const all = [['import', 'c1'], ['discharge', 'c2'], ['solar', 'c3'], ['early', 'ink-2']] as const
  return all.map(([k, color]) => ({ name: t(k), color: `var(--${color})`, values: slots.map((s) => s[k]) }))
}

type Range = 'day' | 'week' | 'month' | 'year'
export default function EnergyPage() {
  const { devices, home, settings, user } = useStore()
  const [range, setRange] = useState<Range>('day')
  const [by, setBy] = useState<'devices' | 'rooms'>('devices')
  const [data, setData] = useState<{ e: Energy; range: Range } | null>(null)
  // Also while the hub is away yesterday is not today.
  const [, look] = useState(0)
  useEffect(() => { const i = setInterval(() => look((n) => n + 1), 60_000); return () => clearInterval(i) }, [])
  // The question that was not answered, and how often somebody has asked again.
  const [failed, setFailed] = useState<Range | null>(null), [turn, setTurn] = useState(0)
  const insights = useInsights().filter((i) => ['base_load', 'usage_high', 'usage_low', 'open_while_heating'].includes(i.code))
  const currency = settings?.currency ?? 'EUR'

  const ready = useStore((s) => s.link === 'live')
  useEffect(() => {
    let live = true
    if (!ready) return
    const load = async () => {
      const e = await attempt(get<Energy>(`/energy?range=${range}`))
      if (!live) return
      setFailed(e ? null : range)
      if (e) setData({ e, range })
    }
    void load()
    const i = setInterval(load, 60_000)
    return () => { live = false; clearInterval(i) }
  }, [range, settings?.tariff, ready, turn])

  const chart = useMemo(() => {
    if (!data) return null
    const { buckets } = data.e
    const [opts, long]: [Intl.DateTimeFormatOptions, Intl.DateTimeFormatOptions] = data.range === 'day' ? [{ hour: '2-digit' }, { hour: '2-digit', minute: '2-digit' }]
      : data.range === 'year' ? [{ month: 'short' }, { month: 'long', year: 'numeric' }] : [data.range === 'week' ? { weekday: 'short' } : { day: 'numeric' }, { weekday: 'long', day: 'numeric', month: 'long' }]
    const text = (o: Intl.DateTimeFormatOptions) => clocks(buckets.map((b) => b.local), o)
    return { labels: text(opts), titles: text(long), series: sources(data.e) }
  }, [data])

  const all = Object.values(devices), live = all.some(measuresPower), since = data?.e.since
  // What was counted before stays, also when the device that did it was replaced by one that does not.
  const measured = live || !!since?.electricity, counted = (['water', 'gas'] as const).filter((k) => all.some((d) => counts(d) === k) || since?.[k])
  if (!measured && !counted.length) return <div className="page-in"><h1>{t('title')}</h1><Empty icon={<UtilityPole size={32} strokeWidth={1.25} />} title={t('none')}><p>{t('noneText')}</p></Empty></div>

  const total = data?.e.total
  // What is on the screen is pale until the figures of the chosen period are there, and goes when they do not come.
  const stale = !!data && (data.range !== range || Date.now() >= data.e.until), missing = (stale || !data) && (!ready || failed === range)
  const own = total && total.consumption > 0 ? Math.max(0, Math.min(1, 1 - total.paid / total.consumption)) : 0
  return (
    <div className="page-in">
      <header className="page-head"><h1>{t('title')}</h1><Segmented label={t('title')} value={range} onChange={setRange} options={[['day', t('day')], ['week', t('week')], ['month', t('month')], ['year', t('year')]]} /></header>
      <EnergyTabs at={null} since={data?.e.since} />
      {live && <NowStrip />}
      {missing && <Silent onAgain={ready && (() => (setFailed(null), setTurn(turn + 1)))} />}
      {measured && total && !missing && (
        <div className="energy-main" style={{ opacity: stale ? 0.55 : 1 }}>
          <Card className="figures">
            <Hero label={t('used')} text={kwh(total.consumption)}><Compared now={total.consumption} before={data.e.before.consumption} from={0.5} /></Hero>
            <dl className="figure-list">
              <div><dt>{t('cost')}</dt><dd>{money(total.cost, currency)}</dd></div>
              {total.income !== 0 && <div><dt>{t('earned')}</dt><dd>{money(total.income, currency)}</dd></div>}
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
      {data && chart && !missing && counted.map((k) => <Counted key={k} of={k} list={data.e.volumes.filter((v) => v.cap === k)} title={t(data.range === 'day' ? 'perHour' : data.range === 'year' ? 'perMonth' : 'perDay')} labels={chart.labels} titles={chart.titles} currency={currency} stale={stale} />)}
      <div className="columns" style={{ opacity: stale && !missing ? 0.55 : 1 }}>
        {measured && data && !missing && (
          <Card title={t('by')} actions={<Segmented label={t('by')} value={by} onChange={setBy} options={[['devices', t('devices')], ['rooms', t('rooms')]]} />}>
            <Users e={data.e} by={by} currency={currency} home={home} />
          </Card>
        )}
        {insights.length > 0 && <Card title={t('tips')}><ul className="tips">{insights.map((i) => <li key={i.code + i.deviceId} data-level={i.level}>{i.level === 'info' ? <Lightbulb size={18} aria-hidden /> : <TriangleAlert size={18} aria-hidden />}<span>{insightText(i, devices, currency)}</span></li>)}</ul></Card>}
      </div>
      <p className="hint">{user?.admin ? <a {...link('/settings/prices')}>{t('tariff')}</a> : t('tariff')}: {price(settings?.tariff.price ?? 0, currency)} / {unit('kWh')}{settings?.tariff.zones.map((z) => ` · ${z.name} ${price(z.price, currency)}`)}</p>
    </div>
  )
}

const Details = ({ of }: { of: Stat }) => <a className="to-stats" {...link('/energy/' + of)}>{t('details')}<ChevronRight size={16} aria-hidden /></a>

/** The figures of another period do not stand under the name of the one that was asked for. */
export const Silent = ({ onAgain }: { onAgain: false | (() => void) }) => <Empty icon={<UtilityPole size={32} strokeWidth={1.25} />} title={t('silent')}><p>{t('silentText')}</p>{onAgain && <Button onClick={onAgain}>{t('again')}</Button>}</Empty>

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
  // What is left out by its name is left out of the sum as well, whatever it has cost while it had a price.
  const cost = sum((v) => (unpriced(v, devices) ? 0 : v.cost))
  return (
    <div className="energy-main" style={{ opacity: stale ? 0.55 : 1 }}>
      <Card className="figures">
        <Hero label={t(of)} text={volume(sum((v) => v.total), of)}><Compared now={sum((v) => v.total)} before={sum((v) => v.before)} from={0.05} /></Hero>
        {(cost !== 0 || list.length > 1) && <dl className="figure-list">
          {cost !== 0 && <div><dt>{t('cost')}</dt><dd>{money(cost, currency)}</dd></div>}
          {list.length > 1 && list.map((v) => <div key={v.deviceId}><dt>{devices[v.deviceId]?.name}</dt><dd>{volume(v.total, of)}</dd></div>)}
        </dl>}
        {cost !== 0 && list.some((v) => unpriced(v, devices)) ? <p className="hint">{t('unpriced', { list: list.filter((v) => unpriced(v, devices)).map((v) => devices[v.deviceId]?.name ?? '').join(', ') })}</p>
          : list.some((v) => !devices[v.deviceId]?.price) && <p className="hint">{t('noPrice')}</p>}
      </Card>
      <Card title={title} className="grow" actions={<Details of={of} />}>
        <BarChart label={`${t(of)}: ${title}`} labels={labels} titles={titles} series={[{ name: t(of), color: 'var(--c1)', values: labels.map((_, i) => sum((v) => v.buckets[i] ?? 0)) }]} format={(v) => volume(v, of)} />
      </Card>
    </div>
  )
}

/** Rows of the list; what is left over shares the last one. */
const MOST = 12
export function Users({ e, by, currency, home }: { e: Energy; by: 'devices' | 'rooms'; currency: string; home: ReturnType<typeof useStore.getState>['home'] }) {
  const devices = useStore((s) => s.devices)
  const rows = useMemo(() => {
    const map = new Map<string, { name: string; kind: DeviceKind | null; kwh: number; cost: number }>()
    for (const d of e.devices) {
      const dev = devices[d.deviceId]
      if (!dev) continue
      const at = locate(home, dev.id), room = at?.room, outside = !room && standsOutside(home, dev)
      const key = by === 'devices' ? dev.id : (room?.id ?? (outside ? '-' : '?'))
      const r = map.get(key) ?? { name: by === 'devices' ? dev.name : (at?.title ?? t(outside ? 'outside' : 'noRoom')), kind: by === 'devices' ? dev.kind : null, kwh: 0, cost: 0 }
      r.kwh += d.kwh
      r.cost += d.cost
      map.set(key, r)
    }
    const all = [...map.entries()].map(([key, r]) => ({ key, ...r })).filter((r) => r.kwh > 0.001).sort((a, b) => b.kwh - a.kwh), small = all.length > MOST ? all.slice(MOST - 1) : []
    const sum = (f: (r: (typeof all)[number]) => number) => small.reduce((a, r) => a + f(r), 0)
    const list = small.length ? [...all.slice(0, MOST - 1), { key: '+', name: t('others', { n: small.length }), kind: null, kwh: sum((r) => r.kwh), cost: sum((r) => r.cost) }] : all
    const rest = e.hasMeter ? e.total.consumption - list.reduce((a, r) => a + r.kwh, 0) : 0
    return { list, rest }
  }, [e, by, devices, home])
  const top = Math.max(rows.rest, ...rows.list.map((r) => r.kwh), 0.001)
  return (
    <ul className="users">
      {rows.list.map((r) => <li key={r.key}><span className="user-name">{r.kind && <KindIcon kind={r.kind} size={18} />}{r.name}</span><span className="num">{kwh(r.kwh)}<small>{money(r.cost, currency)}</small></span><i style={{ width: `${(r.kwh / top) * 100}%` }} /></li>)}
      {rows.rest > 0.01 && <li className="rest"><span className="user-name" title={t('otherHint')}>{t('other')}</span><span className="num">{kwh(rows.rest)}</span><i style={{ width: `${(rows.rest / top) * 100}%` }} /></li>}
    </ul>
  )
}

/** Live power between the four places energy can be. Arrows follow the sign, movement its size. */
function NowStrip() {
  const devices = useStore((s) => s.devices)
  const { grid, sun, battery: bat, car, house } = powerNow(Object.values(devices))
  // Several batteries of different size have no common charge.
  const batteries = Object.values(devices).filter((d) => d.kind === 'battery' && powerOf(d) !== null), soc = batteries.length === 1 ? batteries[0]!.state.soc : null
  const cell = (key: string, icon: React.ReactNode, name: string, w: number | null, flow: 'in' | 'out' | null, extra?: string) =>
    w !== null && <div key={key} className="now-cell" data-flow={w ? flow : null} style={{ '--speed': `${Math.max(0.6, 3 - Math.log10(Math.abs(w) + 1) * 0.65)}s` } as React.CSSProperties}>{icon}<span>{name}</span><b className="num"><Figure text={watts(key === 'sun' ? w : Math.abs(w))} /></b>{extra && <small>{extra}</small>}</div>
  return (
    <section className="now" aria-label={t('now')}>
      {cell('sun', <Sun size={20} />, t('solar'), sun, (sun ?? 0) < 0 ? 'out' : 'in')}
      {cell('grid', <UtilityPole size={20} />, (grid ?? 0) < 0 ? t('gridOut') : t('grid'), grid, (grid ?? 0) < 0 ? 'out' : 'in')}
      {cell('bat', <BatteryCharging size={20} />, t('battery'), bat, (bat ?? 0) > 0 ? 'out' : 'in', [bat ? t(bat > 0 ? 'charging' : 'discharging') : '', typeof soc === 'number' ? `${number(soc, 0)}%` : ''].filter(Boolean).join(', '))}
      {cell('home', <House size={20} />, t('home'), house, 'out')}
      {car !== null && car > 0 && cell('car', <CarFront size={20} />, t('car'), car, 'out')}
    </section>
  )
}
