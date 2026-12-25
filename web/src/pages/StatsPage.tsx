import { ChevronLeft, ChevronRight, Download, UtilityPole } from 'lucide-react'
import { useEffect, useMemo, useState } from 'react'
import { getLang, locale, strings } from '../i18n'
import { get, type Energy } from '../lib/api'
import { kwh, money, number, unit, volume } from '../lib/format'
import { begin, daysIn, move, periodName, readPeriod, type Span, type Stat } from '../lib/period'
import { go, link } from '../lib/router'
import { attempt, useStore } from '../lib/store'
import { Button, Card, Dialog, Empty, IconButton, Segmented } from '../ui'
import { BarChart, type BarSeries } from '../ui/charts'
import { Compared, EnergyTabs, Hero, Users, sources, statsOf } from './EnergyPage'

const t = strings({
  en: {
    electricity: 'Electricity', solar: 'Solar power', water: 'Water', gas: 'Gas', day: 'Day', month: 'Month', year: 'Year', years: '5 years', period: 'Period', earlier: 'Earlier', later: 'Later', used: 'Used', produced: 'Produced',
    show: 'What to show', cost: 'Cost', money: 'Benefit', price: 'Price', average: 'Average price', perDay: 'Per day on average', earned: 'Earned by export', own: 'Used at home', toGrid: 'To the grid', saved: 'Saved', benefit: 'Benefit in all', noExport: 'No main meter shows what goes to the grid, so all of it counts as used at home.',
    byYear: 'Year by year', byMonth: 'Month by month', open: 'Open {name}', by: 'What used it', devices: 'Devices', rooms: 'Rooms', prices: 'Prices now', base: 'Usual price', feedIn: 'Paid for export', change: 'Change the prices', notSet: 'not set', kept: 'Every hour keeps the price it had, so a new tariff does not change the past.',
    since: 'Counted since {day}. Older totals are never deleted.', csv: 'Download CSV', csvText: '{name}, {period}. The table opens in Excel, Numbers and Google Sheets. One row for each:', stepHour: 'Hour', stepDay: 'Day', stepMonth: 'Month', none: 'Nothing counts this yet', noneText: 'Connect a meter, and its statistics appear here by themselves.',
  },
  ru: {
    electricity: 'Электричество', solar: 'Солнечная энергия', water: 'Вода', gas: 'Газ', day: 'День', month: 'Месяц', year: 'Год', years: '5 лет', period: 'Период', earlier: 'Раньше', later: 'Позже', used: 'Израсходовано', produced: 'Выработано',
    show: 'Что показать', cost: 'Стоимость', money: 'Выгода', price: 'Цена', average: 'Средняя цена', perDay: 'В среднем за день', earned: 'Заработано на отдаче', own: 'Потрачено дома', toGrid: 'Отдано в сеть', saved: 'Сэкономлено', benefit: 'Выгода всего', noExport: 'Вводного счётчика нет, поэтому вся выработка считается потраченной дома.',
    byYear: 'По годам', byMonth: 'По месяцам', open: 'Открыть: {name}', by: 'На что потрачено', devices: 'Устройства', rooms: 'Комнаты', prices: 'Цены сейчас', base: 'Обычная цена', feedIn: 'За отдачу в сеть', change: 'Изменить цены', notSet: 'не указана', kept: 'Каждый час хранит свою цену, поэтому новый тариф не меняет прошлое.',
    since: 'Учёт идёт с {day}. Старые итоги не удаляются.', csv: 'Скачать CSV', csvText: '{name}, {period}. Таблица откроется в Excel, Numbers и Google Таблицах. Одна строка на каждый:', stepHour: 'Час', stepDay: 'День', stepMonth: 'Месяц', none: 'Это пока никто не считает', noneText: 'Подключите счётчик, и статистика появится здесь сама.',
  },
})
const STEPS = { hour: 'stepHour', day: 'stepDay', month: 'stepMonth' } as const
const STEPS_OF: Record<Span, (keyof typeof STEPS)[]> = { day: ['hour'], month: ['hour', 'day'], year: ['hour', 'day', 'month'], years: ['hour', 'day', 'month'] }
const SLOT: Record<Span, [Intl.DateTimeFormatOptions, Intl.DateTimeFormatOptions]> = {
  day: [{ hour: '2-digit' }, { hour: '2-digit', minute: '2-digit' }], month: [{ day: 'numeric' }, { weekday: 'long', day: 'numeric', month: 'long' }],
  year: [{ month: 'short' }, { month: 'long', year: 'numeric' }], years: [{ year: 'numeric' }, { month: 'long', year: 'numeric' }],
}
type What = 'amount' | 'cost' | 'price'
const add = (list: number[]) => list.reduce((a, v) => a + v, 0)
const pad = (n: number) => String(n).padStart(2, '0')

/** One thing the home counts: any day, month, year or five years of it, in units and in money. */
export default function StatsPage({ of }: { of: Stat }) {
  const { devices, home, settings } = useStore()
  const [{ span, at }, set] = useState(() => readPeriod(location.search))
  const [what, setWhat] = useState<What>('amount')
  const [by, setBy] = useState<'devices' | 'rooms'>('devices')
  const [data, setData] = useState<{ e: Energy; span: Span; at: string } | null>(null)
  const [saving, setSaving] = useState(false)
  const currency = settings?.currency ?? 'EUR', cash = (v: number) => money(v, currency)
  // Until the hub has told its date, ours will do.
  const now = new Date(), today = data?.e.today ?? `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`
  const date = at ?? today, current = begin(span, date, 1) > today
  const search = `?span=${span}${at ? `&at=${at}` : ''}`
  const open = (next: { span: Span; at: string | null }) => set({ ...next, at: next.at && begin(next.span, next.at, 1) > today ? null : next.at })
  useEffect(() => go(location.pathname + search, true), [search])

  useEffect(() => {
    let live = true
    const load = async () => {
      const e = await attempt(get<Energy>(`/energy?range=${span}&at=${date}`))
      if (live && e) setData({ e, span, at: date })
    }
    void load()
    // The past does not change any more.
    const i = current ? setInterval(load, 60_000) : 0
    return () => { live = false; clearInterval(i) }
  }, [span, date, current, settings?.tariff])

  const view = useMemo(() => {
    if (!data) return null
    const { e } = data, mine = e.volumes.filter((v) => v.cap === of), slots = e.buckets
    const meters = slots.map((_, i) => [add(mine.map((v) => v.buckets[i] ?? 0)), add(mine.map((v) => v.costs[i] ?? 0))] as const)
    // What was paid for: from the grid when a meter tells it from the sun, otherwise all of it.
    const rows = slots.map((b, i) => of === 'electricity' ? { amount: b.consumption, paid: e.hasMeter ? b.import : b.consumption, cost: b.cost } : of === 'solar' ? { amount: b.solar, paid: 0, cost: b.saved + b.income } : { amount: meters[i]![0], paid: meters[i]![0], cost: meters[i]![1] })
    const texts = (o: Intl.DateTimeFormatOptions) => slots.map((b) => new Date(b.local).toLocaleString(locale(), o).replace(' г.', ''))
    const one = (name: string, color: string, values: number[], down?: boolean): BarSeries => ({ name, color: `var(--${color})`, values, down })
    const all = rows.map((r) => r.amount)
    const amount: BarSeries[] = of === 'electricity' ? sources(e)
      : of === 'solar' ? [one(t('own'), 'c3', slots.map((b) => b.own)), one(t('toGrid'), 'c4', slots.map((b) => b.solar - b.own))]
      // There are five colours that can be told apart: more meters than that are shown together.
      : mine.length > 1 && mine.length <= 5 ? mine.map((v, i) => one(devices[v.deviceId]?.name ?? '', `c${i + 1}`, v.buckets)) : [one(t(of), 'c1', all)]
    const series: Record<What, BarSeries[]> = {
      amount,
      cost: of === 'solar' ? [one(t('saved'), 'c3', slots.map((b) => b.saved)), one(t('earned'), 'c4', slots.map((b) => b.income))] : [one(t('cost'), 'c1', rows.map((r) => r.cost)), ...(of === 'electricity' ? [one(t('earned'), 'c4', slots.map((b) => b.income), true)] : [])],
      price: [one(t('average'), 'c1', rows.map((r) => (r.paid > 0 ? r.cost / r.paid : 0)))],
    }
    // Five years are summed up by year and a year by month; each line opens its period.
    const parts = new Map<string, { amount: number; cost: number }>()
    if (data.span === 'year' || data.span === 'years') slots.forEach((b, i) => {
      const key = data.span === 'years' ? b.local.slice(0, 4) + '-01-01' : b.local.slice(0, 10), p = parts.get(key) ?? { amount: 0, cost: 0 }
      parts.set(key, { amount: p.amount + rows[i]!.amount, cost: p.cost + rows[i]!.cost })
    })
    return {
      labels: texts(SLOT[data.span][0]), titles: texts(SLOT[data.span][1]), series, mine, parts: [...parts].filter(([, p]) => p.amount > 0).reverse(),
      total: add(all), paid: add(rows.map((r) => r.paid)), cost: add(rows.map((r) => r.cost)),
      before: of === 'electricity' ? e.before.consumption : of === 'solar' ? e.before.solar : add(mine.map((v) => v.before)),
      yearAgo: of === 'electricity' ? e.yearAgo.consumption : of === 'solar' ? e.yearAgo.solar : add(mine.map((v) => v.yearAgo)),
    }
  }, [data, of, devices, locale()])

  const heading = <header className="page-head"><h1>{t(of)}</h1><Button icon={<Download size={18} />} onClick={() => setSaving(true)}>{t('csv')}</Button></header>
  if (!statsOf(Object.values(devices)).includes(of)) return <div className="page-in"><h1>{t(of)}</h1><EnergyTabs at={of} /><Empty icon={<UtilityPole size={32} strokeWidth={1.25} />} title={t('none')}><p>{t('noneText')}</p></Empty></div>

  const metered = of === 'water' || of === 'gas'
  const text = (v: number) => (metered ? volume(v, of) : kwh(v)), per = metered ? unit('m³') : unit('kWh')
  const format = (v: number) => (what === 'amount' ? (metered ? volume(v, of) : number(v, v < 10 ? 2 : 0)) : cash(v))
  const e = data?.e, since = e?.since[of] ?? null, stale = !!data && (data.span !== span || data.at !== date), name = periodName(span, date)
  const shown = of === 'solar' && what === 'price' ? 'cost' : what
  const row = (label: string, value: string) => <div key={label}><dt>{label}</dt><dd>{value}</dd></div>
  const most = Math.max(0.001, ...(view?.parts.map(([, p]) => p.amount) ?? []))
  return (
    <div className="page-in">
      {heading}
      <EnergyTabs at={of} search={search} />
      <div className="stat-period">
        <Segmented label={t('period')} value={span} onChange={(v) => open({ span: v, at })} options={(['day', 'month', 'year', 'years'] as const).map((s) => [s, t(s)] as const)} />
        <div className="stat-step">
          <IconButton label={t('earlier')} disabled={!since || begin(span, date) <= since} onClick={() => open({ span, at: move(span, date, -1) })}><ChevronLeft size={20} /></IconButton>
          <b aria-live="polite">{name}</b>
          <IconButton label={t('later')} disabled={current} onClick={() => open({ span, at: move(span, date, 1) })}><ChevronRight size={20} /></IconButton>
        </div>
      </div>
      {e && view && <>
        <div className="energy-main" style={{ opacity: stale ? 0.55 : 1 }}>
          <Card className="figures">
            <Hero label={t(of === 'solar' ? 'produced' : 'used')} text={text(view.total)}>
              <Compared now={view.total} before={view.before} from={metered ? 0.05 : 0.5} /><Compared now={view.total} before={view.yearAgo} from={metered ? 0.05 : 0.5} year />
            </Hero>
            <dl className="figure-list">
              {of === 'solar' ? <>
                {row(t('own'), kwh(e.total.own))}{row(t('toGrid'), kwh(e.total.solar - e.total.own))}
                {row(t('saved'), cash(e.total.saved))}{e.total.income > 0 && <>{row(t('earned'), cash(e.total.income))}{row(t('benefit'), cash(view.cost))}</>}
              </> : <>
                {row(t('cost'), view.cost > 0 ? cash(view.cost) : '—')}
                {view.cost > 0 && view.paid > 0 && row(t('average'), `${cash(view.cost / view.paid)} / ${per}`)}
                {of === 'electricity' && e.total.income > 0 && row(t('earned'), cash(e.total.income))}
                {view.mine.length > 1 && view.mine.map((v) => row(devices[v.deviceId]?.name ?? '', text(v.total)))}
              </>}
              {data.span !== 'day' && view.total > 0 && row(t('perDay'), text(view.total / daysIn(data.span, data.at, e.today, since)))}
            </dl>
            {of === 'solar' && !e.hasMeter && <p className="hint">{t('noExport')}</p>}
          </Card>
          <Card className="grow" title={`${t(what === 'amount' ? (of === 'solar' ? 'produced' : 'used') : shown === 'price' ? 'price' : of === 'solar' ? 'money' : 'cost')}, ${what === 'amount' ? per : shown === 'price' ? `${currency} / ${per}` : currency}`}
            actions={<Segmented label={t('show')} value={shown} onChange={setWhat} options={[['amount', per], ['cost', t(of === 'solar' ? 'money' : 'cost')], ...(of === 'solar' ? [] : [['price', t('price')] as const])]} />}>
            <BarChart label={`${t(of)}, ${name}`} labels={view.labels} titles={view.titles} series={view.series[shown]} format={format} tick={(v) => number(v, 2)} every={data.span === 'years' ? 12 : undefined} />
          </Card>
        </div>
        <div className="columns" style={{ opacity: stale ? 0.55 : 1 }}>
          {view.parts.length > 0 && <Card title={t(data.span === 'years' ? 'byYear' : 'byMonth')}>
            <ul className="users parts">{view.parts.map(([key, p]) => {
              const next: Span = data.span === 'years' ? 'year' : 'month', title = periodName(next, key)
              return <li key={key}><button type="button" className="user-name" aria-label={t('open', { name: title })} onClick={() => open({ span: next, at: key })}>{title}<ChevronRight size={16} aria-hidden /></button><span className="num">{text(p.amount)}{p.cost > 0 && <small>{cash(p.cost)}</small>}</span><i style={{ width: `${(p.amount / most) * 100}%`, ...(of === 'solar' && { background: 'var(--c3)' }) }} /></li>
            })}</ul>
          </Card>}
          {of === 'electricity' && e.devices.length > 0 && <Card title={t('by')} actions={<Segmented label={t('by')} value={by} onChange={setBy} options={[['devices', t('devices')], ['rooms', t('rooms')]]} />}><Users e={e} by={by} currency={currency} home={home} /></Card>}
          <Card title={t('prices')}>
            <dl className="figure-list">
              {metered ? view.mine.map((v) => { const price = devices[v.deviceId]?.price; return row(devices[v.deviceId]?.name ?? '', price ? `${cash(price)} / ${per}` : t('notSet')) }) : <>
                {row(t('base'), `${cash(settings?.tariff.price ?? 0)} / ${per}`)}
                {settings?.tariff.zones.map((z) => row(`${z.name}, ${z.from}–${z.to}`, `${cash(z.price)} / ${per}`))}
                {(of === 'solar' || e.total.income > 0) && row(t('feedIn'), `${cash(settings?.tariff.feedIn ?? 0)} / ${per}`)}
              </>}
            </dl>
            <p className="hint">{t('kept')}</p>
            <a className="to-stats" {...link(metered ? `/devices?kind=${of}_meter` : '/settings/prices')}>{t('change')}<ChevronRight size={16} aria-hidden /></a>
          </Card>
        </div>
        {since && <p className="hint">{t('since', { day: periodName('day', since) })}</p>}
      </>}
      {saving && <Dialog title={t('csv')} onClose={() => setSaving(false)}>
        <p>{t('csvText', { name: t(of), period: name })}</p>
        <div className="actions stat-files">{STEPS_OF[span].map((s) => <a key={s} className="btn" href={`/api/energy.csv?of=${of}&range=${span}&at=${date}&step=${s}&lang=${getLang()}`} download><Download size={18} aria-hidden />{t(STEPS[s])}</a>)}</div>
      </Dialog>}
    </div>
  )
}
