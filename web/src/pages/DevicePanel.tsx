import { Link2, Power, Replace, RotateCcw, RotateCw, Settings2, Trash2, Unlink } from 'lucide-react'
import { AnimatePresence, motion } from 'motion/react'
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { locale, pick, strings } from '../i18n'
import { del, get, request, type Energy, type History } from '../lib/api'
import { canTurn, DEVICE_KINDS } from '../lib/catalog'
import { measuresPower, powerOf, unpriced } from '../lib/power'
import { actionIcon, KindIcon, base, counts, doing, isOn, readable, switches, useful, dialEnds, inWholeF, ONE_F, within } from '../lib/device-ui'
import { actionText, ago, buttonName, capInline, capName, kindName, kwh, locate, money, number, optionText, time, valueText, volume } from '../lib/format'
import { go, link } from '../lib/router'
import { attempt, changeHome, command, updatePlacements, useStore } from '../lib/store'
import type { Capability, Device, DeviceKind, Need, Placement } from '../lib/types'
import { Button, Confirm, Dialog, IconButton, NumberField, Panel, Segmented, SelectField, Slider, TextField, spring } from '../ui'
import { HALF_HOUR, LineChart } from '../ui/charts'
import { Dial } from '../ui/Dial'
import { AddDevice, NeedFields, started } from './AddDevice'
import { CameraView } from './CameraView'
import { FootageStrip } from './footage'
import { useEnergy } from './Widgets'

const t = strings({
  en: { turn: 'Direction', turnLeft: 'Turn left', turnRight: 'Turn right', offline: 'Not responding', seen: 'last heard {ago}', never: 'no data yet', day: '24 hours', week: '7 days', two: '14 days', on: 'On', off: 'Off', turnOn: 'Turn on', turnOff: 'Turn off', lock: 'Lock', unlock: 'Unlock', locking: 'Locking…', unlocking: 'Unlocking…', readings: 'Readings', today: 'Today', month: '30 days', edit: 'Device settings', fine: 'Fine tuning', link: 'Connection', shared: 'This device is reached through {via}: its address is in', settings: 'Settings', price: 'Price per m³, {currency}', priceHint: 'What was counted before there was a price gets its cost too.', name: 'Name', type: 'Type', save: 'Save', remove: 'Remove device', removeText: '“{name}” and its history will be deleted from the hub.', unplace: 'Take off the plan', place: 'Put on the plan', replace: 'Replace device', grow: 'Grow light', log: 'Recent changes', none: 'Nothing has changed in this period' },
  ru: { turn: 'Направление', turnLeft: 'Повернуть влево', turnRight: 'Повернуть вправо', offline: 'Не отвечает', seen: 'на связи {ago}', never: 'данных ещё нет', day: '24 часа', week: '7 дней', two: '14 дней', on: 'Включено', off: 'Выключено', turnOn: 'Включить', turnOff: 'Выключить', lock: 'Запереть', unlock: 'Отпереть', locking: 'Запирается…', unlocking: 'Отпирается…', readings: 'Показания', today: 'Сегодня', month: '30 дней', edit: 'Настройки устройства', fine: 'Тонкая настройка', link: 'Подключение', shared: 'Это устройство подключено через {via}, адрес задаётся здесь:', settings: 'Настройки', price: 'Цена за м³, {currency}', priceHint: 'Расход, насчитанный без цены, тоже получит стоимость.', name: 'Название', type: 'Тип', save: 'Сохранить', remove: 'Удалить устройство', removeText: '«{name}» и его история будут удалены с хаба.', unplace: 'Убрать с плана', place: 'Поставить на план', replace: 'Заменить устройство', grow: 'Фитолампа', log: 'Последние изменения', none: 'За это время ничего не менялось' },
})
const DAY = 86_400_000

/** `onPlace`: the house is on this very page, so there is nowhere to go for it. */
export function DevicePanel({ id, onClose, onUnplace, onPlace }: { id: string; onClose: () => void; onUnplace?: () => void; onPlace?: () => void }) {
  const device = useStore((s) => s.devices[id])
  const admin = useStore((s) => s.user?.admin)
  const home = useStore((s) => s.home)
  const [dialog, setDialog] = useState<'edit' | 'remove' | 'replace' | null>(null)
  if (!device) return null
  if (dialog === 'replace') return <AddDevice kind={device.kind} replaces={device} onDone={() => setDialog(null)} onClose={() => setDialog(null)} />
  const spot = locate(home, id), room = spot?.title
  return (
    <Panel onClose={onClose} title={<span className="device-title"><i className="kind" data-on={isOn(device)}><KindIcon kind={device.kind} /></i><span>{device.name}<small>{[room, device.online ? undefined : t('offline')].filter(Boolean).join(' · ') || pick(kindName(device))}</small></span></span>}
      actions={admin && <IconButton label={t('edit')} onClick={() => setDialog('edit')} onPointerDown={(e) => e.stopPropagation()}><Settings2 size={18} /></IconButton>}>
      <div className="stack">
        {!device.online && <p className="notice">{t('offline')}, {device.lastSeen ? t('seen', { ago: ago(device.lastSeen) }) : t('never')}</p>}
        <Controls device={device} />
        <EnergyLine device={device} />
        <Readings device={device} />
        <FineTuning device={device} />
        {admin && spot && <Turn p={spot.placement} onTurn={(rot) => updatePlacements(id, { rot })} />}
        {admin && (
          <div className="actions">
            {onUnplace ? <Button tone="quiet" icon={<Unlink size={18} />} onClick={onUnplace}>{t('unplace')}</Button> : !locate(home, id) && <Button tone="quiet" icon={<Link2 size={18} />} onClick={onPlace ?? (() => go(`/?place=${id}`))}>{t('place')}</Button>}
            <Button tone="quiet" icon={<Replace size={18} />} onClick={() => setDialog('replace')}>{t('replace')}</Button>
          </div>
        )}
      </div>
      {dialog === 'edit' && <EditDevice device={device} onClose={() => setDialog(null)} onRemove={() => setDialog('remove')} />}
      {dialog === 'remove' && <Confirm title={t('remove')} text={t('removeText', { name: device.name })} action={t('remove')} onClose={() => setDialog(null)} onYes={() => { onClose(); void attempt(del(`/devices/${id}`)).then((ok) => ok && attempt(unplace(id))) }} />}
    </Panel>
  )
}

/** Its place on the plan goes with it, and the gate that was drawn for it. */
async function unplace(id: string) {
  const { withoutDevice } = await import('../scene/walls'), { home } = useStore.getState(), spot = locate(home, id)
  if (home && spot) changeHome({ ...home, levels: home.levels.map((l) => withoutDevice(l, spot.placement.id)) })
}

/** Turns a camera or panels where they stand. */
export function Turn({ p, onTurn }: { p: Placement; onTurn: (rot: number) => void }) {
  const by = (deg: number) => onTurn((p.rot + deg + 360) % 360)
  return canTurn(p) && (
    <div className="turn" role="group" aria-label={t('turn')}>
      <span>{t('turn')}</span>
      <IconButton label={t('turnLeft')} onClick={() => by(-15)}><RotateCcw size={20} /></IconButton>
      <output className="num">{p.rot > 180 ? p.rot - 360 : p.rot}°</output>
      <IconButton label={t('turnRight')} onClick={() => by(15)}><RotateCw size={20} /></IconButton>
    </div>
  )
}

/** Everything that can be set, built from what the device says it can do. */
export function Controls({ device }: { device: Device }) {
  const set = (cap: string) => (v: number | boolean | string) => void command(device.id, cap, v)
  const has = (id: string) => device.capabilities.find((c) => c.id === id && c.writable && c.type === 'number')
  const s = device.state
  const on = switches(device).find((c) => c.id === 'on'), watts = powerOf(device), target = has('target_temperature'), locks = device.capabilities.filter((c) => c.writable && c.type === 'bool' && base(c.id) === 'lock')
  // A button that somebody has called “On” is still a button.
  const special = new Set([on, target, ...locks].map((c) => c?.id))
  const now = (['temperature', 'water_temperature', 'oven_temperature'] as const).find((k) => typeof s[k] === 'number')
  const status = device.kind !== 'tv' && device.kind !== 'media' && device.capabilities.find((c) => c.id === 'status'), left = device.capabilities.find((c) => c.id === 'remaining')
  const work = doing(device), part = work === 'done' ? 100 : typeof s.progress === 'number' ? s.progress : null
  const rest = device.capabilities.filter((c) => c.writable && !c.setting && !special.has(c.id))
  return (
    <>
      {device.capabilities.some((c) => c.type === 'stream') && <><CameraView device={device} /><FootageStrip device={device.id} /></>}
      {status && (
        <div className="doing" data-doing={work}>
          <b>{valueText(status, s.status)}</b>{left && (work === 'work' || work === 'pause') && Number(s.remaining) > 0 && <span>{capInline(left)} {valueText(left, s.remaining)}</span>}
          {part !== null && <progress max={100} value={part} aria-label={capName({ id: 'progress' })} />}
        </div>
      )}
      {on && (
        <button type="button" className="power" aria-pressed={s.on === true} onClick={() => set('on')(s.on !== true)}>
          <motion.i animate={{ scale: s.on ? 1 : 0.94 }} transition={spring}><Power size={26} /></motion.i>
          <span><b>{device.kind === 'planter' && `${t('grow')}: `}{device.kind === 'planter' ? t(s.on ? 'on' : 'off').toLowerCase() : valueText(on, s.on, device.kind)}</b><small>{device.kind === 'valve' ? actionText(s.on ? 'close' : 'open') : s.on ? t('turnOff') : t('turnOn')}</small></span>
          {watts !== null && <output>{valueText({ id: 'power', type: 'number', unit: 'W' }, watts)}</output>}
        </button>
      )}
      {target && (
        <Dial label={capName(target)} value={typeof s.target_temperature === 'number' ? s.target_temperature : null} {...dialEnds(device, target)} text={(v) => `${number(v)}°`}
          note={now && `${capName({ id: now })} ${number(s[now] as number)}°`} onChange={(v) => set('target_temperature')(within(target, v))} />
      )}
      {locks.map((c) => <LockButton key={c.id} device={device} cap={c} many={locks.length > 1} />)}
      {rest.map((c) => <Control key={c.id} device={device} cap={c} value={s[c.id]} onChange={set(c.id)} />)}
    </>
  )
}

/** Until the lock has said that it has turned, the button says that it is still turning. */
function LockButton({ device, cap, many }: { device: Device; cap: Capability; many: boolean }) {
  // Many say on the way that they are neither locked nor unlocked.
  const told = device.state[cap.id], shut = told === true, [asked, ask] = useState<boolean | null>(null)
  useEffect(() => ask((a) => (a === told ? null : a)), [told])
  useEffect(() => {
    if (asked === null) return
    const i = setTimeout(() => ask(null), 30_000)
    return () => clearTimeout(i)
  }, [asked])
  const turn = () => (ask(!shut), void command(device.id, cap.id, !shut).then((ok) => ok || ask(null)))
  return <Button tone={shut ? undefined : 'primary'} disabled={asked !== null} aria-busy={asked !== null} onClick={turn}>{many && `${capName(cap)}: `}{t(asked !== null ? (asked ? 'locking' : 'unlocking') : shut ? 'unlock' : 'lock')}</Button>
}

/** What is set once and forgotten stays out of the way. */
function FineTuning({ device }: { device: Device }) {
  const own = device.capabilities.filter((c) => c.setting)
  return own.length > 0 && (
    <details className="fine"><summary>{t('fine')}</summary>
      <div className="stack">{own.map((c) => c.writable
        ? <Control key={c.id} device={device} cap={c} value={device.state[c.id]} onChange={(v) => void command(device.id, c.id, v)} />
        : <div key={c.id} className="row"><span>{capName(c, device.kind)}</span><b>{valueText(c, device.state[c.id], device.kind)}</b></div>)}</div>
    </details>
  )
}

function Control({ device, cap, value, onChange }: { device: Device; cap: Capability; value: Device['state'][string] | undefined; onChange: (v: number | boolean | string) => void }) {
  const label = capName(cap), several = device.capabilities.filter((c) => c.writable && base(c.id) === base(cap.id)).length > 1
  if (cap.type === 'action') return (
    <Row label={label} named={several && cap.options?.[0] !== 'press'}>{(cap.options ?? []).map((o) => {
      const Icon = actionIcon(o)
      return <Button key={o} disabled={!device.online || !useful(device, o, cap.id)} icon={<Icon size={18} />} onClick={() => onChange(o)}>{o === 'press' ? buttonName(cap) : actionText(o)}</Button>
    })}</Row>
  )
  if (cap.type === 'bool')
    // Neither, while nobody knows.
    return <Segmented<string> label={label} value={typeof value === 'boolean' ? (value ? 'on' : 'off') : ''} options={[['off', `${label}: ${valueText(cap, false, device.kind)}`], ['on', valueText(cap, true, device.kind)]]} onChange={(v) => onChange(v === 'on')} />
  if (cap.type === 'number') {
    // Many a freezer does not say how far it goes.
    const frost = base(cap.id) === 'freezer_temperature', min = cap.min ?? (frost ? -30 : 0), max = cap.max ?? (frost ? 0 : 100)
    // Limits that were Fahrenheit once: whole degrees from there would miss every other one of them.
    const step = cap.step ?? (cap.id === 'color_temp' ? 50 : cap.unit === '°C' && (base(cap.id) === 'target_temperature' || !Number.isInteger(min)) ? 0.5 : 1)
    // The last step must not lie a hair beyond the end. Where the device has not said its steps, the last of ours is shorter and ends where the device does.
    const f = step === ONE_F && inWholeF(min, max), low = f ? f.min : min, top = f ? f.max + 0.0005 : cap.step ? max : min + Math.ceil((max - min) / step - 1e-6) * step
    const slider = <Slider label={label} className={cap.id === 'color_temp' ? 'warmth' : ''} min={low} max={top} step={step} value={typeof value === 'number' ? value : null} text={(v) => valueText(cap, Math.min(max, v))} onChange={(v) => onChange(Math.min(max, Math.max(min, v)))} />
    // A slider that does not know where it stands could not be moved to the end it shows.
    const ends = (cap.step ?? 1) >= max - min, asked = base(cap.id) === 'position' && (ends || (typeof value !== 'number' && !device.capabilities.some((c) => c.options?.includes('close'))))
    if (asked) return <>
      <Row label={label} named={several}>{([['open', max], ['close', min]] as const).map(([o, v]) => { const Icon = actionIcon(o); return <Button key={o} disabled={!device.online} icon={<Icon size={18} />} onClick={() => onChange(v)}>{actionText(o)}</Button> })}</Row>
      {!ends && slider}
    </>
    return slider
  }
  if (cap.type === 'enum') {
    const options = (cap.options ?? []).map((o) => [o, optionText(o)] as const)
    // It may be doing what nobody can tell it to, such as saving heat while the whole home is empty.
    const name = typeof value === 'string' && value && !cap.options?.includes(value) ? `${label}: ${optionText(value)}` : label
    // Side by side while they fit a phone.
    return options.length <= 4 && options.map(([, text]) => text).join('').length <= 28 ? <div className="field"><b>{name}</b><Segmented label={label} value={String(value ?? '')} options={options} onChange={onChange} /></div> : <SelectField label={name} value={String(value ?? '')} options={options} onChange={onChange} />
  }
  if (base(cap.id) === 'color') return <ColorControl label={label} value={typeof value === 'string' && /^#[0-9a-f]{6}$/i.test(value) ? value : '#ffffff'} onChange={onChange} />
  return <TextControl label={label} value={String(value ?? '')} onChange={onChange} />
}

/** The browser tells every movement of the finger; a lamp hears where it has come to rest. */
function ColorControl({ label, value, onChange }: { label: string; value: string; onChange: (v: string) => void }) {
  const [live, setLive] = useState<string | null>(null), due = useRef<{ v: string; timer: ReturnType<typeof setTimeout> } | null>(null)
  const send = () => {
    if (!due.current) return
    clearTimeout(due.current.timer)
    onChange(due.current.v)
    due.current = null
    setLive(null)
  }
  const latest = useRef(send)
  latest.current = send
  useEffect(() => () => latest.current(), [])
  return (
    <label className="row"><span>{label}</span><input type="color" value={live ?? value} onBlur={send}
      onChange={(e) => { const v = e.target.value; setLive(v); clearTimeout(due.current?.timer); due.current = { v, timer: setTimeout(() => latest.current(), 180) } }} /></label>
  )
}

/** Sent when it is written; what the device says meanwhile does not disturb the writing. */
function TextControl({ label, value, onChange }: { label: string; value: string; onChange: (v: string) => void }) {
  const [text, setText] = useState(value), written = useRef(false)
  useEffect(() => { if (!written.current) setText(value) }, [value])
  return <TextField label={label} value={text} onChange={(v) => { written.current = true; setText(v) }} onBlur={() => { if (written.current && text !== value) onChange(text); written.current = false }} />
}

/** Buttons side by side. Where a device has two of the same, the name says which. */
const Row = ({ label, named, children }: { label: string; named: boolean; children: ReactNode }) => (
  <div className="field">{named && <b>{label}</b>}<div className="run-row" role="group" aria-label={label}>{children}</div></div>
)

function EnergyLine({ device }: { device: Device }) {
  return counts(device) || (measuresPower(device) && !['meter', 'solar', 'battery'].includes(device.kind)) ? <Used device={device} /> : null
}
function Used({ device }: { device: Device }) {
  const currency = useStore((s) => s.settings?.currency ?? 'EUR'), counted = counts(device)
  const of = (e: Energy | null) => {
    const v = e?.volumes.find((x) => x.deviceId === device.id && x.cap === counted), d = e?.devices.find((x) => x.deviceId === device.id)
    // What the main meter counts already has no line of its own.
    if (counted) return v && { text: volume(v.total, counted), cost: unpriced(v, { [device.id]: device }) ? 0 : v.cost }
    return e && { text: kwh(d?.kwh ?? 0), cost: d?.cost ?? 0 }
  }
  const today = of(useEnergy('day', device.price)), month = of(useEnergy('month', device.price)), use = today && month && { today, month }
  if (!use) return null
  return (
    <dl className="tiles two">
      {(['today', 'month'] as const).map((k) => <div key={k}><dt>{t(k)}</dt><dd>{use[k].text}{(!counted || use[k].cost !== 0) && <small>{money(use[k].cost, currency)}</small>}</dd></div>)}
    </dl>
  )
}

function Readings({ device }: { device: Device }) {
  // What has its own control above is not repeated, except where the history tells who came and went.
  const caps = readable(device).filter((c) => (c.id !== 'progress' || !device.capabilities.some((c) => c.id === 'status')) && (!c.writable || ['lock', 'position', 'co2', 'leak', 'smoke', 'gas_leak', 'condition'].includes(base(c.id))))
  const [open, setOpen] = useState<string | null>(null)
  const cap = caps.find((c) => c.id === open) ?? null
  // One reading needs no choosing: show its history straight away.
  useEffect(() => setOpen(caps.length === 1 || device.kind === 'plug' ? (caps.find((c) => c.id === 'power') ?? caps[0])?.id ?? null : null), [device.id])
  if (!caps.length) return null
  return (
    <section className="stack" aria-label={t('readings')}>
      <div className="tiles">
        {caps.map((c) => (
          <button key={c.id} type="button" aria-expanded={open === c.id} onClick={() => setOpen(open === c.id ? null : c.id)}>
            <span>{capName(c, device.kind)}</span><b>{valueText(c, device.state[c.id], device.kind)}</b>
          </button>
        ))}
      </div>
      <AnimatePresence initial={false} mode="wait">
        {cap && <motion.div key={cap.id} initial={{ height: 0, opacity: 0 }} animate={{ height: 'auto', opacity: 1 }} exit={{ height: 0, opacity: 0 }} transition={spring} style={{ overflow: 'clip', overflowClipMargin: 12 }}><HistoryChart device={device} cap={cap} /></motion.div>}
      </AnimatePresence>
    </section>
  )
}

export function HistoryChart({ device, cap }: { device: Device; cap: Capability }) {
  const [days, setDays] = useState<'1' | '7' | '14'>('1')
  const [data, setData] = useState<{ h: History; from: number; to: number; days: string } | null>(null)
  // What was missed while the hub could not be reached is asked for when it is back.
  const ready = useStore((s) => s.link === 'live'), [turn, setTurn] = useState(0)
  useEffect(() => {
    if (!ready) return
    let live = true
    const to = Date.now(), from = to - Number(days) * DAY
    void attempt(get<History>(`/devices/${device.id}/history?cap=${encodeURIComponent(cap.id)}&from=${from}&to=${to}`)).then((h) => live && h && setData({ h, from, to, days }))
    return () => { live = false }
  }, [device.id, cap.id, days, ready, turn])
  // What happens while it is open belongs to it as well.
  const number = cap.type === 'number', now = number ? null : device.state[cap.id], last = useRef(now)
  useEffect(() => {
    if (last.current === now) return
    last.current = now
    const timer = setTimeout(() => setTurn((n) => n + 1), 1000)
    return () => clearTimeout(timer)
  }, [now])
  // The day goes on without anything happening, too.
  useEffect(() => {
    const timer = setInterval(() => setTurn((n) => n + 1), 60_000)
    return () => clearInterval(timer)
  }, [])
  // What a plug adds to its 123 kWh in a day is to be seen.
  const read: Capability = cap.unit === 'kWh' ? { ...cap, writable: true, step: 0.01 } : cap
  return (
    <div className="stack history" style={{ gap: 10 }}>
      <Segmented label={capName(cap, device.kind)} value={days} options={[['1', t('day')], ['7', t('week')], ['14', t('two')]]} onChange={setDays} />
      <div style={{ opacity: data && (!ready || data.days !== days) ? 0.5 : 1, minHeight: 150, transition: 'opacity .15s' }}>
        {data && (cap.type === 'number' ? (
          <LineChart every={HALF_HOUR} label={`${device.name}: ${capName(cap, device.kind)}`} from={data.from} to={data.to} zero={cap.unit === 'W' || cap.unit === '%'} format={(v) => valueText(read, v)}
            series={[{ name: capName(cap, device.kind), color: 'var(--c1)', points: data.h.points.map((p) => ({ t: p.t, v: p.avg, min: p.min, max: p.max })) }]} />
        ) : data.h.changes.length ? (
          <ol className="log">{data.h.changes.filter((c, i, all) => c.value !== null || !all[i + 1] || all[i + 1]!.t - c.t > 60_000).slice(-60).reverse().map((c) => <li key={c.t}><time>{data.days === '1' ? time(c.t) : new Date(c.t).toLocaleString(locale(), { day: '2-digit', month: '2-digit', hour: '2-digit', minute: '2-digit' })}</time><span>{valueText(cap, c.value, device.kind)}</span></li>)}</ol>
        ) : <p className="hint">{t('none')}</p>)}
      </div>
    </div>
  )
}

function EditDevice({ device, onClose, onRemove }: { device: Device; onClose: () => void; onRemove: () => void }) {
  const [name, setName] = useState(device.name)
  const [kind, setKind] = useState(device.kind)
  const [price, setPrice] = useState(device.price ?? 0)
  const [before] = useState(device)
  const [needs, setNeeds] = useState<Need[]>([])
  const [answers, setAnswers] = useState<Record<string, string>>({})
  const [busy, setBusy] = useState(false)
  const open = useRef(false)
  useEffect(() => { open.current = true; return () => { open.current = false } }, [])
  const currency = useStore((s) => s.settings?.currency ?? 'EUR')
  useEffect(() => void attempt(get<Need[]>(`/devices/${device.id}/connection`)).then((n) => n && (setNeeds(n), setAnswers(started(n)))), [device.id])
  const via = { mqtt: 'MQTT', homeassistant: 'Home Assistant' }[device.adapter]
  async function save(e: React.FormEvent) {
    e.preventDefault()
    setBusy(true)
    // Only what was changed here: someone else may be renaming the device right now.
    const ok = await attempt(request('PATCH', `/devices/${device.id}`, {
      ...(name !== before.name && { name }), ...(kind !== before.kind && { kind }), ...(price !== (before.price ?? 0) && { price }),
      ...(needs.some((n) => answers[n.id] !== (n.value ?? '')) && { answers }),
    }))
    setBusy(false)
    if (!ok) return
    if (kind !== before.kind) updatePlacements(device.id, { kind })
    // Closed meanwhile, and perhaps opened anew.
    if (open.current) onClose()
  }
  return (
    <Dialog title={device.name} onClose={onClose} footer={<><Button tone="danger" icon={<Trash2 size={18} />} onClick={onRemove}>{t('remove')}</Button><Button tone="primary" type="submit" form="device" busy={busy}>{t('save')}</Button></>}>
      <form id="device" className="stack" inert={busy} onSubmit={save}>
        <TextField label={t('name')} value={name} onChange={setName} maxLength={80} />
        <SelectField label={t('type')} value={kind} options={(Object.keys(DEVICE_KINDS) as DeviceKind[]).map((k) => [k, pick(DEVICE_KINDS[k]), { icon: <KindIcon kind={k} />, words: `${DEVICE_KINDS[k].en} ${DEVICE_KINDS[k].ru} ${DEVICE_KINDS[k].search}` }] as const)} onChange={setKind} />
        {counts(device) && <NumberField label={t('price', { currency })} hint={t('priceHint')} value={price} onChange={(p) => setPrice(Math.max(0, p))} />}
        {needs.length > 0 && <h3>{t('link')}</h3>}
        <NeedFields needs={needs} answers={answers} onChange={setAnswers} />
        {via && <p className="hint">{t('shared', { via })} <a {...link('/settings/connections')}>{t('settings')}</a></p>}
        {device.model && <p className="hint">{device.model} · {device.adapter}</p>}
      </form>
    </Dialog>
  )
}
