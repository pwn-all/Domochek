import { ChevronLeft, ChevronRight, Download, UtilityPole } from 'lucide-react'
import { useEffect, useMemo, useState } from 'react'
import { getLang, locale, strings } from '../i18n'
import { get, type Energy } from '../lib/api'
import { clocks, kwh, money, number, price, unit, volume } from '../lib/format'
import { unpriced } from '../lib/power'
import { begin, daysIn, move, periodName, readPeriod, type Span, type Stat } from '../lib/period'
import { go, link } from '../lib/router'
import { attempt, useStore } from '../lib/store'
import { Button, Card, Dialog, Empty, IconButton, Segmented } from '../ui'
import { BarChart, type BarSeries } from '../ui/charts'
import { Compared, EnergyTabs, Hero, Silent, Users, origins, statsOf } from './EnergyPage'
import { onDays } from './settings-fields'

const t = strings({
  en: {
    electricity: 'Electricity', solar: 'Solar power', water: 'Water', gas: 'Gas', day: 'Day', month: 'Month', year: 'Year', years: '5 years', period: 'Period', earlier: 'Earlier', later: 'Later', used: 'Used', produced: 'Produced',
    show: 'What to show', cost: 'Cost', money: 'Benefit', price: 'Price', average: 'Average price', unpriced: 'Without {list}: no price is entered there.', perDay: 'Per day on average', earned: 'Earned by export', own: 'Used at home', toGrid: 'To the grid', lost: 'Use not known', saved: 'Saved', benefit: 'Benefit in all', noExport: 'No main meter shows what goes to the grid, so all of it counts as used at home.',
    byYear: 'Year by year', byMonth: 'Month by month', open: 'Open {name}', by: 'What used it', devices: 'Devices', rooms: 'Rooms', prices: 'Prices now', base: 'Usual price', feedIn: 'Paid for export', change: 'Change the prices', notSet: 'not set', kept: 'Every hour keeps the price it had, so a new tariff does not change the past.',
    since: 'Counted since {day}. Older totals are never deleted.', csv: 'Download CSV', csvText: '{name}, {period}. The table opens in Excel, Numbers and Google Sheets. One row for each:', stepHour: 'Hour', stepDay: 'Day', stepMonth: 'Month', none: 'Nothing counts this yet', noneText: 'Connect a meter, and its statistics appear here by themselves.',
  },
  ru: {
    electricity: 'Электричество', solar: 'Солнечная энергия', water: 'Вода', gas: 'Газ', day: 'День', month: 'Месяц', year: 'Год', years: '5 лет', period: 'Период', earlier: 'Раньше', later: 'Позже', used: 'Израсходовано', produced: 'Выработано',
    show: 'Что показать', cost: 'Стоимость', money: 'Выгода', price: 'Цена', average: 'Средняя цена', unpriced: 'Без учёта: {list}. Там не указана цена.', perDay: 'В среднем за день', earned: 'Заработано на отдаче', own: 'Потрачено дома', toGrid: 'Отдано в сеть', lost: 'Куда ушло, неизвестно', saved: 'Сэкономлено', benefit: 'Выгода всего', noExport: 'Вводного счётчика нет, поэтому вся выработка считается потраченной дома.',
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
  const { devices, home, settings, user } = useStore()
  const [{ span, at }, set] = useState(() => readPeriod(location.search))
  const [what, setWhat] = useState<What>('amount')
  const [by, setBy] = useState<'devices' | 'rooms'>('devices')
  const [data, setData] = useState<{ e: Energy; span: Span; at: string } | null>(null)
  const [saving, setSaving] = useState(false)
  // The question that was not answered, and how often somebody has asked again.
  const [failed, setFailed] = useState(''), [turn, setTurn] = useState(0)
  const currency = settings?.currency ?? 'EUR', cash = (v: number) => money(v, currency), each = (v: number) => price(v, currency)
  // Until the hub has told its date, ours will do.
  const [today, setToday] = useState(() => { const now = new Date(); return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}` })
  const date = at ?? today, current = begin(span, date, 1) > today
  const search = `?span=${span}${at ? `&at=${at}` : ''}`
  const open = (next: { span: Span; at: string | null }) => set({ ...next, at: next.at && begin(next.span, next.at, 1) > today ? null : next.at })
  useEffect(() => go(location.pathname + search, true), [search])

  const ready = useStore((s) => s.link === 'live')
  // The first price of a meter counts for the past as well.
  const prices = Object.values(devices).map((d) => d.price).join()
  useEffect(() => {
    if (!ready) return
    let live = true
    const load = async () => {
      const e = await attempt(get<Energy>(`/energy?range=${span}&at=${date}`))
      if (!live) return
      setFailed(e ? '' : span + date)
      if (!e) return
      setToday(e.today)
      // It is another day at the hub than here: that one comes next.
      if ((at ?? e.today) === date) setData({ e, span, at: date })
    }
    void load()
    // The past does not change any more, but the first number of a counter today may tell what ran yesterday evening.
    const i = begin(span, date, 1) >= begin('day', today, -1) ? setInterval(load, 60_000) : 0
    return () => { live = false; clearInterval(i) }
  }, [span, at, date, today, settings?.tariff, prices, ready, turn])

  const metered = of === 'water' || of === 'gas'
  const view = useMemo(() => {
    if (!data) return null
    const { e } = data, mine = e.volumes.filter((v) => v.cap === of), slots = e.buckets
    const priced = mine.filter((v) => !unpriced(v, devices))
    const meters = slots.map((_, i) => [add(mine.map((v) => v.buckets[i] ?? 0)), add(priced.map((v) => v.costs[i] ?? 0)), add(priced.map((v) => (v.costs[i] || devices[v.deviceId]?.price ? (v.buckets[i] ?? 0) : 0)))] as const)
    // What was paid for: from the grid when a meter tells it from the sun, otherwise all of it.
    const rows = slots.map((b, i) => of === 'electricity' ? { amount: b.consumption, paid: b.paid, cost: b.cost } : of === 'solar' ? { amount: b.solar, paid: 0, cost: b.saved + b.sold } : { amount: meters[i]![0], paid: meters[i]![2], cost: meters[i]![1] })
    const texts = (o: Intl.DateTimeFormatOptions) => clocks(slots.map((b) => b.local), o).map((x) => x.replace(' г.', ''))
    const one = (name: string, color: string, values: number[], down?: boolean): BarSeries => ({ name, color: `var(--${color})`, values, down })
    const all = rows.map((r) => r.amount)
    // While the main meter was silent nobody knows where it went.
    const lost = slots.map((b) => { const x = b.solar - b.own - b.sent; return x > 0.001 ? x : 0 })
    const amount: BarSeries[] = of === 'electricity' ? origins(e)
      : of === 'solar' ? [one(t('own'), 'c3', slots.map((b) => b.own)), one(t('toGrid'), 'c4', slots.map((b) => b.sent)), ...(lost.some(Boolean) ? [one(t('lost'), 'ink-2', lost)] : [])]
      // There are five colours that can be told apart: more meters than that are shown together.
      : mine.length > 1 && mine.length <= 5 ? mine.map((v, i) => one(devices[v.deviceId]?.name ?? '', `c${i + 1}`, v.buckets)) : [one(t(of), 'c1', all)]
    const series: Record<What, BarSeries[]> = {
      amount,
      cost: of === 'solar' ? [one(t('saved'), 'c3', slots.map((b) => b.saved)), one(t('earned'), 'c4', slots.map((b) => b.sold))] : [one(t('cost'), 'c1', rows.map((r) => (metered && r.amount > 0 && !r.paid ? NaN : r.cost))), ...(of === 'electricity' ? [one(t('earned'), 'c4', slots.map((b) => b.income), true)] : [])],
      price: [one(t('average'), 'c1', rows.map((r) => (r.paid > 0 ? r.cost / r.paid : NaN)))],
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
  if (!statsOf(Object.values(devices)).includes(of) && !data?.e.since[of]) return <div className="page-in"><h1>{t(of)}</h1><EnergyTabs at={of} /><Empty icon={<UtilityPole size={32} strokeWidth={1.25} />} title={t('none')}><p>{t('noneText')}</p></Empty></div>

  const text = (v: number) => (metered ? volume(v, of) : kwh(v)), per = metered ? unit('m³') : unit('kWh')
  const format = (v: number) => (what === 'amount' ? (metered ? volume(v, of) : number(v, v < 10 ? 2 : 0)) : what === 'price' && of !== 'solar' ? each(v) : cash(v))
  const e = data?.e, since = e?.since[of] ?? null, stale = !!data && (data.span !== span || data.at !== date), name = periodName(span, date)
  const shown = of === 'solar' && what === 'price' ? 'cost' : what
  // It may have cost nothing, at a free hour or from the roof: that is known as soon as there is a price at all, of what was used.
  const priced = metered ? !!view?.mine.some((v) => devices[v.deviceId]?.price && (v.total > 0 || !view.total)) : !!settings
  // The figures of another period do not stand under the name of this one, but for the moment it takes to get its own.
  const missing = (stale || !data) && (!ready || failed === span + date)
  const without = view?.mine.filter((v) => unpriced(v, devices)) ?? []
  // A valve may count the water too.
  const kinds = [...new Set(view?.mine.map((v) => devices[v.deviceId]?.kind))]
  const row = (label: string, value: string) => <div key={label}><dt>{label}</dt><dd>{value}</dd></div>
  const most = Math.max(0.001, ...(view?.parts.map(([, p]) => p.amount) ?? []))
  return (
    <div className="page-in">
      {heading}
      <EnergyTabs at={of} search={search} since={data?.e.since} />
      <div className="stat-period">
        <Segmented label={t('period')} value={span} onChange={(v) => open({ span: v, at })} options={(['day', 'month', 'year', 'years'] as const).map((s) => [s, t(s)] as const)} />
        <div className="stat-step">
          <IconButton label={t('earlier')} disabled={!since || begin(span, date) <= since} onClick={() => open({ span, at: move(span, date, -1) })}><ChevronLeft size={20} /></IconButton>
          <b aria-live="polite">{name}</b>
          <IconButton label={t('later')} disabled={current} onClick={() => open({ span, at: move(span, date, 1) })}><ChevronRight size={20} /></IconButton>
        </div>
      </div>
      {missing && <Silent onAgain={ready && (() => (setFailed(''), setTurn(turn + 1)))} />}
      {e && view && !missing && <>
        <div className="energy-main" style={{ opacity: stale ? 0.55 : 1 }}>
          <Card className="figures">
            <Hero label={t(of === 'solar' ? 'produced' : 'used')} text={text(view.total)}>
              <Compared now={view.total} before={view.before} from={metered ? 0.05 : 0.5} /><Compared now={view.total} before={view.yearAgo} from={metered ? 0.05 : 0.5} year />
            </Hero>
            <dl className="figure-list">
              {of === 'solar' ? <>
                {row(t('own'), kwh(e.total.own))}{row(t('toGrid'), kwh(e.total.sent))}
                {row(t('saved'), cash(e.total.saved))}{e.total.sold !== 0 && <>{row(t('earned'), cash(e.total.sold))}{row(t('benefit'), cash(view.cost))}</>}
              </> : <>
                {row(t('cost'), view.cost || (view.total > 0 && priced) ? cash(view.cost) : '—')}
                {(view.cost !== 0 || priced) && view.paid > 0 && row(t('average'), `${each(view.cost / view.paid)} / ${per}`)}
                {of === 'electricity' && e.total.income !== 0 && row(t('earned'), cash(e.total.income))}
                {view.mine.length > 1 && view.mine.map((v) => row(devices[v.deviceId]?.name ?? '', text(v.total)))}
              </>}
              {data.span !== 'day' && view.total > 0 && row(t('perDay'), text(view.total / daysIn(data.span, data.at, e.today, since)))}
            </dl>
            {of === 'solar' && !e.hasMeter && <p className="hint">{t('noExport')}</p>}
            {metered && view.paid > 0 && without.length > 0 && <p className="hint">{t('unpriced', { list: without.map((v) => devices[v.deviceId]?.name ?? '').join(', ') })}</p>}
          </Card>
          <Card className="grow" title={`${t(what === 'amount' ? (of === 'solar' ? 'produced' : 'used') : shown === 'price' ? 'price' : of === 'solar' ? 'money' : 'cost')}, ${what === 'amount' ? per : shown === 'price' ? `${currency} / ${per}` : currency}`}
            actions={<Segmented label={t('show')} value={shown} onChange={setWhat} options={[['amount', per], ['cost', t(of === 'solar' ? 'money' : 'cost')], ...(of === 'solar' ? [] : [['price', t('price')] as const])]} />}>
            <BarChart label={`${t(of)}, ${name}`} labels={view.labels} titles={view.titles} series={view.series[shown]} measured={view.total > 0} format={format} tick={(v) => number(v, Math.abs(v) < 0.1 ? 4 : 2)} every={data.span === 'years' ? 12 : undefined} />
          </Card>
        </div>
        <div className="columns" style={{ opacity: stale ? 0.55 : 1 }}>
          {view.parts.length > 0 && <Card title={t(data.span === 'years' ? 'byYear' : 'byMonth')}>
            <ul className="users parts">{view.parts.map(([key, p]) => {
              const next: Span = data.span === 'years' ? 'year' : 'month', title = periodName(next, key)
              return <li key={key}><button type="button" className="user-name" aria-label={t('open', { name: title })} onClick={() => open({ span: next, at: key })}>{title}<ChevronRight size={16} aria-hidden /></button><span className="num">{text(p.amount)}{p.cost !== 0 && <small>{cash(p.cost)}</small>}</span><i style={{ width: `${(p.amount / most) * 100}%`, ...(of === 'solar' && { background: 'var(--c3)' }) }} /></li>
            })}</ul>
          </Card>}
          {of === 'electricity' && e.devices.length > 0 && <Card title={t('by')} actions={<Segmented label={t('by')} value={by} onChange={setBy} options={[['devices', t('devices')], ['rooms', t('rooms')]]} />}><Users e={e} by={by} currency={currency} home={home} /></Card>}
          <Card title={t('prices')}>
            <dl className="figure-list">
              {metered ? view.mine.map((v) => { const p = devices[v.deviceId]?.price; return row(devices[v.deviceId]?.name ?? '', p ? `${each(p)} / ${per}` : t('notSet')) }) : <>
                {row(t('base'), `${each(settings?.tariff.price ?? 0)} / ${per}`)}
                {settings?.tariff.zones.map((z) => row(`${z.name}, ${z.from}–${z.to}${onDays(z.days)}`, `${each(z.price)} / ${per}`))}
                {(of === 'solar' || e.total.income !== 0) && row(t('feedIn'), `${each(settings?.tariff.feedIn ?? 0)} / ${per}`)}
              </>}
            </dl>
            <p className="hint">{t('kept')}</p>
            {user?.admin && <a className="to-stats" {...link(metered ? `/devices${kinds.length === 1 ? `?kind=${kinds[0]}` : ''}` : '/settings/prices')}>{t('change')}<ChevronRight size={16} aria-hidden /></a>}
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
