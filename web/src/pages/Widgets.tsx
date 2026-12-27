import { Check, ChevronRight, GripVertical, LayoutGrid, Pencil, Play, Plus, X, Zap } from 'lucide-react'
import { AnimatePresence, motion, useDragControls } from 'motion/react'
import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { strings } from '../i18n'
import { localize } from '../i18n/server'
import { get, post, type Energy } from '../lib/api'
import { DEVICE_KINDS } from '../lib/catalog'
import { actionIcon, GUARDS, KindIcon, base, canSwitch, co2Of, dangerOf, doing, headline, isAjar, isAlarm, isOn, isOpen, isSeeing, known, mainAction, STUFFY, switches, type Danger, dialEnds, isCamera, within } from '../lib/device-ui'
import { insideNow } from '../lib/climate'
import { actionText, buttonName, clock, deviceWords, kwh, locate, matches, money, number, optionText, titleOf, valueText, volume, watts } from '../lib/format'
import { powerNow, powerOf, ownSwitch, unpriced } from '../lib/power'
import { go } from '../lib/router'
import { attempt, command, saveWidgets, toast, turn, useStore } from '../lib/store'
import type { Device, DeviceKind, Home, Id } from '../lib/types'
import { conditionIcon, useWeather } from '../lib/weather'
import { available, breathes, defaults, moveTo, SHOWS, type Group, type Section } from '../lib/widgets'
import { portrait } from '../scene/portrait'
import { Button, Dialog, Figure, IconButton, SearchField, Switch, spring } from '../ui'
import { Dial } from '../ui/Dial'
import { SourceLink } from '../ui/SourceLink'
import { Snapshots } from './CameraView'
import { Avatar } from './people'
import './widgets.css'

const t = strings({
  en: {
    widgets: 'Widgets', change: 'Change', done: 'Done', add: 'Add a widget', find: 'Find a widget', nothing: 'Nothing like that, or it is already added', remove: 'Remove {name}', move: 'Move {name}: drag, or use the arrow keys', everything: 'Everything there is is already here', none: 'Connect a device and its card appears here', first: 'Add your first device', firstText: 'A lamp, a socket, a camera or a sensor. Show its place on the house and its card appears here.',
    today: 'today', now: 'now', energy: 'Energy today', usage: 'Used in 7 days', weather: 'Outside', people: 'At home', nobody: 'Nobody home', unsure: 'No signal yet', water: 'Water today', gas: 'Gas today', humidity: 'humidity', on: '{n} on', open: '{n} open', all: 'all on', allOff: 'all off', closed: 'all closed', locked: 'all locked', calm: 'quiet', avg: '{v} on average', devices: 'devices',
    toggle: '{name}: on or off', turnAll: '{name}: all on or off', run: 'Run now', scene: 'Automation', ran: 'Done: {name}', more: '{n}% more', less: '{n}% less', off: 'Not responding',
    house: 'The house', groups: 'All of one kind', rooms: 'Rooms', single: 'Single devices', scenes: 'Automations',
    light: 'Lamps', plug: 'Sockets', switch: 'Switches', cover: 'Blinds', gate: 'Gates', thermostat: 'Thermostats', climate_sensor: 'Climate', contact: 'Doors and windows', motion: 'Motion', lock: 'Locks', camera: 'Cameras', heater: 'Heaters', ac: 'Air conditioners', tv: 'TVs', media: 'Speakers', appliance: 'Appliances', leak: 'Leaks', smoke: 'Smoke', gas_leak: 'Gas leaks',
    air: 'CO₂ in the air', fresh: 'fresh', stale: 'air the room soon', stuffy: 'air the room now',
  },
  ru: {
    widgets: 'Виджеты', change: 'Изменить', done: 'Готово', add: 'Добавить виджет', find: 'Найти виджет', nothing: 'Такого нет, или он уже добавлен', remove: 'Убрать «{name}»', move: 'Переместить «{name}»: перетащите или нажимайте стрелки', everything: 'Всё, что есть, уже добавлено', none: 'Подключите устройство, и здесь появится его карточка', first: 'Добавьте первое устройство', firstText: 'Лампу, розетку, камеру или датчик. Покажите место на доме, и здесь появится карточка.',
    today: 'сегодня', now: 'сейчас', energy: 'Энергия сегодня', usage: 'Расход за 7 дней', weather: 'Снаружи', people: 'Дома', nobody: 'Никого нет', unsure: 'Сигнала ещё не было', water: 'Вода сегодня', gas: 'Газ сегодня', humidity: 'влажность', on: 'включено {n}', open: 'открыто {n}', all: 'все включены', allOff: 'всё выключено', closed: 'всё закрыто', locked: 'всё заперто', calm: 'спокойно', avg: 'в среднем {v}', devices: 'устройств',
    toggle: '{name}: включить или выключить', turnAll: '{name}: включить или выключить все', run: 'Запустить', scene: 'Сценарий', ran: 'Готово: {name}', more: 'на {n}% больше', less: 'на {n}% меньше', off: 'Не отвечает',
    house: 'Дом', groups: 'Все одного вида', rooms: 'Комнаты', single: 'Отдельные устройства', scenes: 'Сценарии',
    light: 'Лампы', plug: 'Розетки', switch: 'Выключатели', cover: 'Шторы', gate: 'Ворота', thermostat: 'Термостаты', climate_sensor: 'Климат', contact: 'Двери и окна', motion: 'Движение', lock: 'Замки', camera: 'Камеры', heater: 'Обогреватели', ac: 'Кондиционеры', tv: 'Телевизоры', media: 'Колонки', appliance: 'Техника', leak: 'Протечки', smoke: 'Дым', gas_leak: 'Утечки газа',
    air: 'CO₂ в воздухе', fresh: 'свежо', stale: 'скоро проветрить', stuffy: 'пора проветрить',
  },
})
const SECTION: Record<Section, Parameters<typeof t>[0]> = { house: 'house', groups: 'groups', rooms: 'rooms', devices: 'single', scenes: 'scenes' }
const live = (d: Device) => d.online

export interface Open { onDevice: (id: Id) => void; onRoom: (id: Id) => void; /** Shows what goes on inside the house. */ onInside: () => void; /** Missing for people who may not add devices. */ onAdd?: () => void }

/** The person's own set of cards beside the house. What is shown can be added, removed and moved. */
export function Widgets(open: Open) {
  const { devices, home, automations, people, settings, widgets } = useStore()
  const house = { devices, home, automations, people, forecast: !!(settings?.forecast && settings.location) }
  const can = available(house), known = new Set(Object.values(can).flat())
  const [arranging, setArranging] = useState(false)
  const [adding, setAdding] = useState(false)
  const [query, setQuery] = useState('')
  // What only rests, like an automation that is switched off, keeps its place among the others.
  const kept = (widgets ?? defaults(house)).filter((w) => known.has(w) || !w.includes(':') || automations.some((a) => 'run:' + a.id === w)), list = kept.filter((w) => known.has(w))
  // Water, gas and smoke come first even when nobody has chosen a card for them.
  const alarms = arranging ? [] : Object.values(devices).filter((d) => live(d) && isAlarm(d) && !list.includes('device:' + d.id) && !list.includes('group:' + d.kind))
  const free = (Object.keys(can) as Section[]).map((s) => [s, can[s].filter((w) => !list.includes(w))] as const).filter(([, l]) => l.length)
  const found = free.map(([s, l]) => [s, l.filter((w) => matches(query, `${t(SECTION[s])} ${wordsOf(w)}`))] as const).filter(([, l]) => l.length)

  const show = (next: string[]) => useStore.setState({ widgets: next })
  const save = (next = useStore.getState().widgets) => next && void saveWidgets(next)
  const grid = useRef<HTMLDivElement>(null)
  const turned = useRef<{ x: number; y: number } | null>(null)
  /** While a card is carried, the one under the pointer makes room. */
  const over = (id: string, at: { x: number; y: number }) => {
    // After a swap another one may end up under a resting pointer: wait for it to move on, or the two trade places for ever.
    const last = turned.current, el = grid.current
    if (!el || (last && Math.hypot(at.x - last.x, at.y - last.y) < 32)) return
    // Where the cards belong, and not where they are while they slide there.
    const all = [...el.querySelectorAll<HTMLElement>('[data-widget]')], r = el.getBoundingClientRect(), inside = all[0]?.offsetParent === el
    const x = at.x - r.left + (inside ? 0 : el.offsetLeft), y = at.y - r.top + (inside ? 0 : el.offsetTop)
    const target = all.find((c) => c.dataset.widget !== id && x > c.offsetLeft && x < c.offsetLeft + c.offsetWidth && y > c.offsetTop && y < c.offsetTop + c.offsetHeight)?.dataset.widget
    if (target) (turned.current = at), show(moveTo(kept, id, target))
  }
  return (
    <section className="widgets" aria-label={t('widgets')}>
      <header>
        <h2>{t('widgets')}</h2>
        {arranging ? <Button tone="primary" icon={<Check size={18} />} onClick={() => setArranging(false)}>{t('done')}</Button> : list.length > 0 && <Button icon={<Pencil size={16} />} onClick={() => setArranging(true)}>{t('change')}</Button>}
      </header>
      <div className={`widget-grid ${arranging ? 'arranging' : ''}`} ref={grid}>
        {!Object.keys(devices).length && open.onAdd && (
          <button type="button" className="w deep widget-first" onClick={open.onAdd}><Portrait kind="light" on /><span><b>{t('first')}</b><small>{t('firstText')}</small></span><i aria-hidden><Plus size={22} /></i></button>
        )}
        <AnimatePresence mode="popLayout" initial={false}>
          {alarms.map((d) => <motion.div key={'alarm:' + d.id} layout="position" transition={spring} className="widget-slot" initial={{ opacity: 0, scale: 0.9 }} animate={{ opacity: 1, scale: 1 }} exit={{ opacity: 0, scale: 0.9 }}><DeviceWidget id={d.id} onOpen={() => open.onDevice(d.id)} /></motion.div>)}
          {list.map((id) => (
            <Slot key={id} id={id} name={nameOf(id)} wide={isWide(id, devices)} arranging={arranging} onOver={(at) => over(id, at)} onDrop={() => ((turned.current = null), save())} onRemove={() => save(kept.filter((w) => w !== id))}
              onStep={(by) => { const next = list[list.indexOf(id) + by]; if (next) save(moveTo(kept, id, next)) }}>
              <Widget id={id} open={open} />
            </Slot>
          ))}
        </AnimatePresence>
        <motion.button layout="position" transition={spring} type="button" className="widget-add" onClick={() => (setQuery(''), setAdding(true))}><Plus size={22} aria-hidden /><span>{t('add')}</span></motion.button>
      </div>
      {adding && (
        <Dialog title={t('add')} onClose={() => setAdding(false)} wide>
          {free.length > 0 && <SearchField auto label={t('find')} value={query} onChange={setQuery} />}
          {found.length ? found.map(([s, l]) => (
            <section key={s} className="widget-shelf">
              <h3>{t(SECTION[s])}</h3>
              <ul className="pick-list">{l.map((w) => <li key={w}><button type="button" onClick={() => save([...kept, w])}><i className="kind"><WidgetIcon id={w} /></i><b>{nameOf(w)}</b><Plus size={20} aria-hidden /></button></li>)}</ul>
            </section>
          )) : <p className="hint" role="status">{t(free.length ? 'nothing' : known.size ? 'everything' : 'none')}</p>}
        </Dialog>
      )}
    </section>
  )
}

function Slot({ id, name, wide, arranging, onOver, onDrop, onRemove, onStep, children }: {
  id: string; name: string; wide: boolean; arranging: boolean; onOver: (at: { x: number; y: number }) => void; onDrop: () => void; onRemove: () => void; onStep: (by: 1 | -1) => void; children: ReactNode
}) {
  const drag = useDragControls()
  return (
    <motion.div
      layout="position" transition={spring} className={`widget-slot ${id === 'energy' ? 'line' : wide ? 'wide' : ''}`} data-widget={id} data-arranging={arranging || undefined}
      initial={{ opacity: 0, scale: 0.9 }} animate={{ opacity: 1, scale: 1 }} exit={{ opacity: 0, scale: 0.9 }}
      drag={arranging} dragListener={false} dragControls={drag} dragSnapToOrigin dragMomentum={false} whileDrag={{ zIndex: 5, scale: 1.04 }}
      onDrag={(_, i) => onOver({ x: i.point.x - scrollX, y: i.point.y - scrollY })} onDragEnd={onDrop}>
      <div inert={arranging}>{children}</div>
      {arranging && (
        <span className="widget-tools">
          <button type="button" className="grab" aria-label={t('move', { name })} onPointerDown={(e) => drag.start(e)} onKeyDown={(e) => {
            const by = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key] as 1 | -1 | undefined
            if (by) e.preventDefault(), onStep(by)
          }}><GripVertical size={18} /></button>
          <button type="button" aria-label={t('remove', { name })} onClick={onRemove}><X size={18} /></button>
        </span>
      )}
    </motion.div>
  )
}

const split = (id: string) => /^([^:]+):?(.*)$/s.exec(id)!.slice(1) as [string, string]
/** An oven has a temperature to set too, but what matters is what it is doing. */
const dialOf = (d: Device) => (d.capabilities.some((c) => c.id === 'status') ? undefined : d.capabilities.find((c) => c.id === 'target_temperature' && c.type === 'number' && c.writable))
export function isWide(id: string, devices: Record<Id, Device>) {
  const [type, ref] = split(id), d = devices[ref]
  return type === 'usage' || (type === 'device' && !!d && (!!dialOf(d) || isCamera(d)))
}
const roomOf = (id: Id): string | undefined => { const { home } = useStore.getState(); return home?.levels.flatMap((l) => l.rooms.filter((r) => r.id === id).map((r) => titleOf(home, l, r)))[0] }
function nameOf(id: string): string {
  const [type, ref] = split(id), s = useStore.getState()
  if (type === 'group') return t(ref as Group)
  if (type === 'device') return s.devices[ref]?.name ?? ''
  if (type === 'room') return roomOf(ref) ?? ''
  if (type === 'run') return s.automations.find((a) => a.id === ref)?.name ?? ''
  return t(type as 'energy')
}
/** Everything somebody may type to find it: its name, its room, and what such a thing is called in either language. */
function wordsOf(id: string): string {
  const [type, ref] = split(id), { devices, home } = useStore.getState(), d = devices[ref]
  if (d) return deviceWords(d, home)
  const kind = DEVICE_KINDS[(type === 'group' ? ref : type === 'water' || type === 'gas' ? `${type}_meter` : '') as DeviceKind]
  return `${nameOf(id)} ${kind ? `${kind.en} ${kind.ru} ${kind.search}` : ''}`
}
function WidgetIcon({ id }: { id: string }) {
  const [type, ref] = split(id), device = useStore((s) => s.devices[ref])
  if (type === 'group') return <KindIcon kind={ref as DeviceKind} />
  if (type === 'device') return <KindIcon kind={device?.kind ?? 'other'} />
  if (type === 'weather') return <KindIcon kind="weather" />
  if (type === 'water' || type === 'gas') return <KindIcon kind={`${type}_meter`} />
  if (type === 'people') return <KindIcon kind="motion" />
  if (type === 'air') return <KindIcon kind="gas_leak" />
  if (type === 'run') return <Play size={20} aria-hidden />
  return type === 'room' ? <LayoutGrid size={20} aria-hidden /> : <Zap size={20} aria-hidden />
}

function Widget({ id, open }: { id: string; open: Open }) {
  const [type, ref] = split(id)
  switch (type) {
    case 'energy': return <EnergyWidget />
    case 'usage': return <UsageWidget />
    case 'weather': return <WeatherWidget />
    case 'water': case 'gas': return <CountedWidget of={type} />
    case 'people': return <PeopleWidget />
    case 'air': return <AirWidget open={open} />
    case 'group': return <GroupWidget kind={ref as Group} open={open} />
    case 'room': return <RoomWidget id={ref} open={open} />
    case 'run': return <RunWidget id={ref} onInside={open.onInside} />
    default: return <DeviceWidget id={ref} onOpen={() => open.onDevice(ref)} />
  }
}

/** The whole card opens what it stands for; a switch on it is a button of its own on top. */
const Card = ({ label, onOpen, className = '', on, danger, children }: { label: string; onOpen: () => void; className?: string; on?: boolean; danger?: Danger | null; children: ReactNode }) => (
  <div className={`w ${className}`} data-on={on || undefined} data-danger={danger || undefined}><button type="button" className="w-open" aria-label={label} onClick={onOpen} />{children}</div>
)

/** Taken after the first paint: the first picture has to set up its little studio. */
function Portrait({ kind, on }: { kind: DeviceKind; on?: boolean }) {
  const [src, setSrc] = useState<string | null>()
  useEffect(() => {
    const id = setTimeout(() => setSrc(portrait(kind)), 60)
    return () => clearTimeout(id)
  }, [kind])
  if (src === null) return <span className="w-icon"><KindIcon kind={kind} size={44} /></span>
  return src ? <motion.img className="w-picture" data-kind={kind} data-on={on || undefined} src={src} alt="" draggable={false} initial={{ opacity: 0 }} animate={{ opacity: 1 }} /> : null
}

const shades = (n: number | null) => (n === null ? '—' : watts(n))
export function useEnergy(range: 'day' | 'week' | 'month', /** What it depends on besides. */ again?: unknown) {
  const [e, setData] = useState<Energy | null>(null)
  const ready = useStore((s) => s.link === 'live'), [, look] = useState(0)
  useEffect(() => {
    if (!ready) return
    let live = true
    const load = () => void get<Energy>(`/energy?range=${range}`).then((e) => live && setData(e), () => {})
    load()
    const i = setInterval(load, 60_000)
    return () => { live = false; clearInterval(i) }
  }, [range, ready, again])
  // Also while the hub is away yesterday is not today.
  useEffect(() => { const i = setInterval(() => look((n) => n + 1), 60_000); return () => clearInterval(i) }, [])
  return e && Date.now() < e.until ? e : null
}

function EnergyWidget() {
  const e = useEnergy('day'), devices = useStore((s) => s.devices), currency = useStore((s) => s.settings?.currency ?? 'EUR')
  const load = powerNow(Object.values(devices)).house
  return (
    <Card label={t('energy')} onOpen={() => go('/energy')} className="deep pill">
      <i className="w-round"><Zap size={24} fill="currentColor" strokeWidth={1} aria-hidden /></i>
      <span className="w-text"><b className="num">{e ? <Figure text={kwh(e.total.consumption)} /> : '—'}</b><small>{t('today')}{e && ` · ${money(e.total.cost, currency)}`}</small></span>
      <span className="w-text end"><b className="num"><Figure text={shades(load)} /></b><small>{t('now')}</small></span>
      <ChevronRight size={22} aria-hidden />
    </Card>
  )
}

function UsageWidget() {
  const e = useEnergy('week')
  const [day, setDay] = useState<number | null>(null)
  const list = e?.buckets ?? [], top = Math.max(0.001, ...list.map((b) => b.consumption))
  const change = e && e.before.consumption > 0.5 ? Math.round((e.total.consumption / e.before.consumption - 1) * 100) : 0
  const chosen = day === null ? null : list[day]
  const name = (local: string, weekday: 'short' | 'long') => clock(local, { weekday, ...(weekday === 'long' && { day: 'numeric', month: 'long' }) })
  return (
    <Card label={t('usage')} onOpen={() => go('/energy')} className="usage">
      <div className="w-head"><span className="w-text"><b className="num big">{e ? <Figure text={kwh(chosen?.consumption ?? e.total.consumption)} /> : '—'}</b><small>{chosen ? name(chosen.local, 'long') : t('usage')}</small></span>{!chosen && Math.abs(change) >= 1 && <span className="w-tag">{t(change > 0 ? 'more' : 'less', { n: Math.abs(change) })}</span>}</div>
      <div className="bars" onPointerLeave={() => setDay(null)}>
        {list.map((b, i) => (
          <button key={b.local} type="button" data-now={i === list.length - 1 || undefined} data-dim={(day !== null && day !== i) || undefined} aria-label={`${name(b.local, 'long')}: ${kwh(b.consumption)}`} onPointerEnter={() => setDay(i)} onFocus={() => setDay(i)} onBlur={() => setDay(null)} onClick={() => setDay(i)}>
            <motion.i initial={{ height: 0 }} animate={{ height: `${(b.consumption / top) * 100}%` }} transition={{ ...spring, delay: i * 0.03 }} /><span>{name(b.local, 'short')}</span>
          </button>
        ))}
      </div>
    </Card>
  )
}

function WeatherWidget() {
  const now = useWeather(), sky = now?.condition
  const Icon = sky ? conditionIcon(sky, now.strength, now.night) : null
  const temp = now?.temp != null ? `${number(now.temp)}°` : '—'
  return (
    <Card label={`${t('weather')}: ${temp}${sky ? `, ${optionText(sky)}` : ''}`} onOpen={() => go('/climate')}>
      <span className="w-text"><b className="num big">{temp}</b><span>{sky ? optionText(sky) : t('weather')}</span>{now?.humidity != null && <small>{t('humidity')} {number(now.humidity, 0)}%</small>}{now?.area && <SourceLink />}</span>
      <span className="w-icon w-sky" data-sky={sky ?? undefined}>{Icon ? <Icon size={56} strokeWidth={1.1} aria-hidden /> : <KindIcon kind="weather" size={56} />}</span>
    </Card>
  )
}

function CountedWidget({ of }: { of: 'water' | 'gas' }) {
  const e = useEnergy('day'), currency = useStore((s) => s.settings?.currency ?? 'EUR'), devices = useStore((s) => s.devices)
  // What only some of the meters cost is not what all of it did.
  const list = e?.volumes.filter((v) => v.cap === of) ?? [], cost = list.some((v) => unpriced(v, devices)) ? 0 : list.reduce((a, v) => a + v.cost, 0)
  const used = e ? volume(list.reduce((a, v) => a + v.total, 0), of) : '—'
  return (
    <Card label={`${t(of)}: ${used}`} onOpen={() => go('/energy/' + of)}>
      <span className="w-text"><b className="num big"><Figure text={used} /></b><span>{t(of)}</span>{cost !== 0 && <small>{money(cost, currency)}</small>}</span>
      <Portrait kind={`${of}_meter`} />
    </Card>
  )
}

/** The room with the worst air. */
function AirWidget({ open }: { open: Open }) {
  const worst = useStore((s) => Object.values(s.devices).filter((d) => breathes(d) && live(d)).sort((a, b) => (co2Of(b) ?? 0) - (co2Of(a) ?? 0))[0])
  const room = useStore((s) => worst && locate(s.home, worst.id)?.title)
  const ppm = worst ? co2Of(worst) : null, danger = ppm !== null && ppm >= STUFFY
  const note = ppm === null ? '' : t(danger ? 'stuffy' : ppm >= 900 ? 'stale' : 'fresh')
  return (
    <Card label={`${t('air')}: ${ppm ?? '—'} ppm, ${note}`} onOpen={() => (worst ? open.onDevice(worst.id) : go('/climate'))} danger={danger ? 'co2' : null}>
      <span className="w-text"><b className="num big"><Figure text={ppm === null ? '—' : `${number(ppm, 0)} ppm`} /></b><span>{t('air')}</span><small>{[room, note].filter(Boolean).join(' · ')}</small></span>
      <span className="w-icon"><KindIcon kind="gas_leak" size={44} /></span>
    </Card>
  )
}

function PeopleWidget() {
  const people = useStore((s) => s.people), home = people.filter((p) => p.home)
  // Whoever has never sent a signal may be sitting on the sofa.
  const unsure = !home.length && people.some((p) => p.home === null), none = t(unsure ? 'unsure' : 'nobody')
  return (
    <Card label={`${t('people')}: ${home.map((p) => p.name).join(', ') || none}`} onOpen={() => go('/security')}>
      <span className="w-text"><b className="num big">{unsure ? '—' : home.length}</b><span>{home.length ? t('people') : none}</span></span>
      <span className="w-people">{people.slice(0, 5).map((p) => <Avatar key={p.id} person={p} size={42} />)}</span>
    </Card>
  )
}

/** They are there to tell something: the lamp of a camera does not switch it. */
const watches = (kind: Group) => kind === 'camera' || kind === 'climate_sensor' || GUARDS.includes(kind as DeviceKind)
export function groupNote(kind: Group, list: Device[], home: Home | null): string {
  const n = (f: (d: Device) => boolean) => list.filter((d) => live(d) && f(d)).length
  const wrong = list.find(dangerOf)
  if (wrong) return wrong.name
  // Many a loudspeaker or television has no switch and only says what it does.
  const mute = (d: Device) => !canSwitch(d) && !d.capabilities.some((c) => c.id === 'on' && c.type === 'bool')
  if (kind === 'ac' || (kind === 'media' && !list.every(canSwitch)) || (kind === 'tv' && (!list.some(canSwitch) || list.some(mute)))) { // A song that was paused is not switched off.
    const on = n((d) => isOn(d) || ['work', 'pause'].includes(doing(d) ?? '')); return on ? t('on', { n: on }) : t(list.every((d) => live(d) && doing(d)) ? 'allOff' : 'off') }
  if (kind === 'contact' || kind === 'gate' || kind === 'lock' || kind === 'cover') {
    const open = n(kind === 'cover' ? isAjar : isOpen)
    // Nobody should go to bed because of a lock that has not said anything.
    return open ? t('open', { n: open }) : t(!list.every(known) ? 'off' : kind === 'lock' ? 'locked' : 'closed')
  }
  if (kind === 'climate_sensor' || kind === 'thermostat') {
    const { temp } = insideNow(home, list)
    return temp === null ? '' : t('avg', { v: `${number(temp)}°` })
  }
  // Some dimmers only tell how bright they are.
  const dims = (d: Device) => kind === 'light' && d.capabilities.some((c) => base(c.id) === 'brightness')
  if (!watches(kind) && list.some((d) => canSwitch(d) || dims(d))) {
    // Both outlets of a strip count, and one that has not said anything is not off. Nor is one left out that only tells it.
    const all = list.flatMap((d) => (canSwitch(d) ? switches(d).map((c) => (live(d) ? d.state[c.id] : null)) : d.capabilities.some((c) => c.id === 'on' && c.type === 'bool' && !c.setting) ? [live(d) ? ownSwitch(d) : null] : dims(d) ? [live(d) && Object.entries(d.state).some(([k, v]) => base(k) === 'brightness' && typeof v === 'number') ? isOn(d) : null] : [])), on = n(isOn)
    return all.every((v) => v === true) ? t('all') : on ? t('on', { n: on }) : t(all.every((v) => v === false) ? 'allOff' : 'off')
  }
  const loud = kind === 'motion' || kind === 'camera' ? list.find((d) => live(d) && isSeeing(d)) : undefined
  return loud ? loud.name : t(list.every(GUARDS.includes(kind as DeviceKind) ? known : live) ? 'calm' : 'off')
}
function GroupWidget({ kind, open }: { kind: Group; open: Open }) {
  const { devices, home } = useStore()
  const list = useMemo(() => Object.values(devices).filter((d) => d.kind === kind), [devices, kind]), note = groupNote(kind, list, home)
  const able = watches(kind) ? [] : list.filter((d) => canSwitch(d) && live(d)), on = able.some(isOn)
  return (
    <Card label={`${t(kind)}: ${list.length}, ${note}`} on={on} danger={list.map(dangerOf).find(Boolean)} onOpen={() => (list.length === 1 ? open.onDevice(list[0]!.id) : go(`/devices?kind=${kind}`))}>
      <Portrait kind={kind} on={on} />
      <span className="w-text"><b className="num big">{list.length}</b><span>{t(kind)}</span><small>{note}</small></span>
      {able.length > 0 && <Switch label={t('turnAll', { name: t(kind) })} checked={on} onChange={(v) => able.forEach((d) => turn(d, v))} />}
    </Card>
  )
}

export function DeviceWidget({ id, onOpen }: { id: Id; onOpen: () => void }) {
  const d = useStore((s) => s.devices[id])
  const room = useStore((s) => locate(s.home, id)?.title)
  if (!d) return null
  // A TV is switched on and off; a machine is started and stopped.
  const act = d.online && d.kind !== 'tv' && d.kind !== 'media' ? mainAction(d) : undefined, target = dialOf(d), w = powerOf(d)
  const on = d.capabilities.some((c) => c.id === 'status') ? doing(d) === 'work' : !!canSwitch(d) && isOn(d), now = d.state.temperature ?? d.state.water_temperature
  if (isCamera(d)) return <Card label={d.name} onOpen={onOpen} className={d.online ? 'film' : 'film away'}><Snapshots device={d} every={5000} /><span className="w-text"><span>{d.name}</span></span>{d.online && isSeeing(d) && <span className="w-tag hot">{headline(d)}</span>}</Card>
  const danger = dangerOf(d)
  if (target && d.online && !danger) return (
    <Card label={d.name} onOpen={onOpen} className="deep warm">
      <span className="w-text"><span className="w-title">{d.name}</span>{room && !d.name.includes(room) && <small>{room}</small>}</span>
      <Dial label={d.name} value={typeof d.state.target_temperature === 'number' ? d.state.target_temperature : null} {...dialEnds(d, target)} text={(v) => `${number(v)}°`} note={typeof now === 'number' && `${t('now')} ${number(now)}°`} onChange={(v) => void command(d.id, 'target_temperature', within(target, v))} />
    </Card>
  )
  const value = canSwitch(d) && w === null && !act && !danger ? valueText(canSwitch(d)!, isOn(d) || (switches(d).some((c) => typeof d.state[c.id] !== 'boolean') ? null : false), d.kind) : headline(d), Icon = act && actionIcon(act.name)
  return (
    <Card label={`${d.name}: ${d.online ? value : t('off')}`} on={on} onOpen={onOpen} danger={danger} className={d.online ? '' : 'away'}>
      <Portrait kind={d.kind} on={on} />
      <span className="w-text"><b className={`num ${value.length > 7 ? '' : 'big'}`}>{d.online ? <Figure text={value} /> : <small>{t('off')}</small>}</b><span>{d.name}</span>{room && !d.name.includes(room) && <small>{room}</small>}</span>
      {act && Icon ? <IconButton className="w-run" label={`${d.name}: ${act.name === 'press' ? buttonName(d.capabilities.find((c) => c.id === act.cap) ?? { id: act.cap }) : actionText(act.name)}`} onClick={() => void command(d.id, act.cap, act.name)}><Icon size={20} fill={/start|play|pause|stop/.test(act.name) ? 'currentColor' : 'none'} /></IconButton>
        : canSwitch(d) && <Switch label={t('toggle', { name: d.name })} checked={isOn(d)} disabled={!d.online} onChange={(v) => turn(d, v)} />}
    </Card>
  )
}

/** What stands in a room, with the few numbers that describe it. */
export function useRoom(id: Id | null) {
  const { home, devices } = useStore()
  return useMemo(() => {
    const level = home?.levels.find((l) => l.rooms.some((r) => r.id === id)), room = level?.rooms.find((r) => r.id === id)
    if (!level || !room) return null
    const list = level.placements.flatMap((p) => (p.roomId === id && p.deviceId && devices[p.deviceId] ? [devices[p.deviceId]!] : []))
    const power = list.filter((d) => !['meter', 'solar', 'battery'].includes(d.kind)).map(powerOf).filter((w) => w !== null)
    const lights = list.filter((d) => d.kind === 'light' && canSwitch(d) && live(d))
    return { level, room, title: titleOf(home, level, room), list, lights, lit: lights.some(isOn), temp: insideNow(home, list).temp, power: power.length ? power.reduce((a, w) => a + w, 0) : null }
  }, [home, devices, id])
}
export const setLights = (list: Device[], on: boolean) => list.forEach((d) => turn(d, on))

function RoomWidget({ id, open }: { id: Id; open: Open }) {
  const r = useRoom(id)
  if (!r) return null
  return (
    <Card label={r.title ?? ''} on={r.lit} onOpen={() => open.onRoom(id)}>
      <span className="w-text"><b className="num big">{r.temp !== null ? `${number(r.temp)}°` : r.list.length}</b><span>{r.title}</span><small className="num">{r.power !== null ? watts(r.power) : r.temp === null ? t('devices') : ''}</small></span>
      {r.lights.length > 0 && <Switch label={t('turnAll', { name: r.title ?? '' })} checked={r.lit} onChange={(v) => setLights(r.lights, v)} />}
    </Card>
  )
}

function RunWidget({ id, onInside }: { id: Id; onInside: () => void }) {
  const a = useStore((s) => s.automations.find((x) => x.id === id))
  if (!a) return null
  // The house may be scrolled out of sight on a phone.
  const run = () => (SHOWS.includes(a.id) && document.querySelector('.home')?.scrollTo({ top: 0, behavior: 'smooth' }), a.id === SHOWS[2] && onInside(), void attempt(post<{ errors: string[] }>(`/automations/${a.id}/run`)).then((r) => r && toast(r.errors[0] ? localize(r.errors[0]) : t('ran', { name: a.name }), r.errors.length ? 'error' : 'info')))
  return <Card label={a.name} onOpen={() => go('/automations')}><span className="w-text"><span className="w-title">{a.name}</span><small>{t('scene')}</small></span><IconButton className="w-run" label={`${t('run')}: ${a.name}`} onClick={run}><Play size={20} fill="currentColor" /></IconButton></Card>
}
