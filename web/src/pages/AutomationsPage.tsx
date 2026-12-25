import { ArrowDown, ArrowUp, Bell, Clock, Hourglass, Play, Plus, Sunset, Trash2, Users, Workflow, Zap } from 'lucide-react'
import { AnimatePresence, motion } from 'motion/react'
import { useEffect, useMemo, useState, type ReactNode } from 'react'
import { locale, pick, strings } from '../i18n'
import { localize } from '../i18n/server'
import { del, get, post, type Action, type Automation, type Condition, type Op, type StateTest, type Target, type Trigger } from '../lib/api'
import { kindOf } from '../lib/catalog'
import { KindIcon, reads } from '../lib/device-ui'
import { actionText as buttonText, capInline, capName, day, deviceWords, locate, matches, optionText, time, unit, valueText } from '../lib/format'
import { attempt, saveSettings, toast, useStore } from '../lib/store'
import type { Capability, Device, DeviceKind, Home, Value } from '../lib/types'
import { Button, Card, Confirm, Dialog, Empty, IconButton, MANY, NumberField, SearchField, Segmented, SelectField, Switch, TextField, spring, type Option } from '../ui'
import { LocationField } from './settings-fields'

const t = strings({
  en: {
    title: 'Automations', add: 'New automation', none: 'Let the house act by itself', noneText: 'Start from an example or build your own: when something happens, only if conditions hold, do this.', run: 'Run now', done: 'Done: {name}', on: '{name}: enabled', history: 'Recent runs', noRuns: 'Nothing has run yet',
    when: 'When', whenHint: 'Any of these starts it. Leave empty for a scene that you run by hand.', iff: 'Only if', then: 'Do', name: 'Name', save: 'Save', remove: 'Delete', removeText: '“{name}” will be deleted.', addTrigger: 'Add a trigger', addCondition: 'Add a condition', addAction: 'Add an action', all: 'all are true', any: 'any is true',
    state: 'Device', time: 'Time', sun: 'Sun', presence: 'People', dark: 'Daylight', command: 'Control', delay: 'Wait', notify: 'Notify', device: 'Which', reading: 'Reading', is: 'is', value: 'Value', forMin: 'for, min', at: 'At', condition: 'Condition', from: 'From', to: 'To', days: 'Days', rise: 'Sunrise', set: 'Sunset', offset: 'Shift, min', needPlace: 'To know when the sun rises and sets, the hub needs to know where the home is', find: 'Find an automation', nothing: 'Nothing found', event: 'Event', person: 'Who', anyone: 'Anyone', arrives: 'comes home', leaves: 'leaves', first_arrives: 'First one comes home', last_leaves: 'Last one leaves', someone: 'Someone is home', nobody: 'Nobody is home', isDark: 'It is dark outside', isLight: 'It is light outside', target: 'What', oneDevice: 'One device', wholeHome: 'All in the house', setTo: 'Set', to2: 'to', minutes: 'Minutes', text: 'Text', alarm: 'Urgent', up: 'Earlier', down: 'Later', drop: 'Remove this step', noDevices: 'Add a device first', examples: 'Examples',
    x1: 'Light on movement', x2: 'Everything off when all leave', x3: 'Warn about an open door at night', x4: 'Charge the car from the sun', x1t: 'Turns a lamp on in the dark and off after a while', x2t: 'Lights and sockets go off with the last person', x3t: 'Notifies if a door stays open late', x4t: 'Starts when the panels give more than the house needs',
    scene: 'Scene', on1: 'on', off1: 'off',
  },
  ru: {
    title: 'Сценарии', add: 'Новый сценарий', none: 'Пусть дом действует сам', noneText: 'Начните с примера или соберите своё: когда что-то случилось, только если верны условия, сделать это.', run: 'Запустить', done: 'Выполнено: {name}', on: '{name}: включён', history: 'Последние запуски', noRuns: 'Пока ничего не запускалось',
    when: 'Когда', whenHint: 'Сработает от любого из событий. Оставьте пустым, если это сцена, которую вы запускаете сами.', iff: 'Только если', then: 'Сделать', name: 'Название', save: 'Сохранить', remove: 'Удалить', removeText: 'Сценарий «{name}» будет удалён.', addTrigger: 'Добавить событие', addCondition: 'Добавить условие', addAction: 'Добавить действие', all: 'верны все', any: 'верно любое',
    state: 'Устройство', time: 'Время', sun: 'Солнце', presence: 'Люди', dark: 'Светло или темно', command: 'Управление', delay: 'Пауза', notify: 'Уведомление', device: 'Какое', reading: 'Показание', is: 'условие', value: 'Значение', forMin: 'дольше, мин', at: 'В', condition: 'Условие', from: 'С', to: 'До', days: 'Дни', rise: 'Восход', set: 'Закат', offset: 'Сдвиг, мин', needPlace: 'Чтобы знать время восхода и заката, хабу нужно знать, где находится дом', find: 'Найти сценарий', nothing: 'Ничего не найдено', event: 'Событие', person: 'Кто', anyone: 'Кто угодно', arrives: 'приходит домой', leaves: 'уходит', first_arrives: 'Пришёл первый', last_leaves: 'Ушёл последний', someone: 'Кто-то дома', nobody: 'Никого нет дома', isDark: 'На улице темно', isLight: 'На улице светло', target: 'Что', oneDevice: 'Одно устройство', wholeHome: 'Все в доме', setTo: 'Установить', to2: 'в', minutes: 'Минуты', text: 'Текст', alarm: 'Срочно', up: 'Раньше', down: 'Позже', drop: 'Убрать этот шаг', noDevices: 'Сначала добавьте устройство', examples: 'Примеры',
    x1: 'Свет при движении', x2: 'Выключить всё, когда все ушли', x3: 'Предупредить об открытой двери ночью', x4: 'Заряжать авто от солнца', x1t: 'Включает лампу в темноте и гасит её через время', x2t: 'Свет и розетки выключаются вместе с последним ушедшим', x3t: 'Сообщит, если дверь осталась открытой поздно вечером', x4t: 'Начнёт, когда панели дают больше, чем нужно дому',
    scene: 'Сцена', on1: 'включить', off1: 'выключить',
  },
})

const blank = (): Automation => ({ id: '', name: '', enabled: true, triggers: [], conditions: [], all: true, actions: [] })

export default function AutomationsPage() {
  const { automations, devices, home, user } = useStore()
  const [edit, setEdit] = useState<Automation | null>(null)
  const [query, setQuery] = useState('')
  const examples = useExamples()
  const found = automations.filter((a) => matches(query, `${a.name} ${summary(a, devices, home)}`))
  const run = (a: Automation) => void attempt(post<{ errors: string[] }>(`/automations/${a.id}/run`)).then((r) => r && toast((r.errors[0] && localize(r.errors[0])) || t('done', { name: a.name }), r.errors.length ? 'error' : 'info'))
  return (
    <div className="page-in">
      <header className="page-head"><h1>{t('title')}</h1>{user?.admin && automations.length > 0 && <Button tone="primary" icon={<Plus size={18} />} onClick={() => setEdit(blank())}>{t('add')}</Button>}</header>
      {automations.length === 0 && <Empty icon={<Workflow size={32} strokeWidth={1.25} />} title={t('none')}><p>{t('noneText')}</p>{user?.admin && <Button tone="primary" onClick={() => setEdit(blank())}>{t('add')}</Button>}</Empty>}
      {(automations.length > MANY || query) && <SearchField label={t('find')} value={query} onChange={setQuery} />}
      {automations.length > 0 && !found.length && <p className="hint" role="status">{t('nothing')}</p>}
      <ul className="rules">
        {found.map((a) => (
          <motion.li key={a.id} layout transition={spring} data-off={!a.enabled}>
            <button type="button" className="rule" disabled={!user?.admin} onClick={() => setEdit(a)}><b>{a.name}</b><small>{summary(a, devices, home)}</small></button>
            <IconButton label={t('run')} onClick={() => run(a)}><Play size={18} /></IconButton>
            {a.triggers.length > 0 && <Switch label={t('on', { name: a.name })} checked={a.enabled} disabled={!user?.admin} onChange={(enabled) => void attempt(post('/automations', { ...a, enabled, base: a }))} />}
          </motion.li>
        ))}
      </ul>
      {user?.admin && examples.length > 0 && automations.length < 4 && (
        <section className="stack"><h2>{t('examples')}</h2><div className="choice-grid">{examples.map((x) => <button key={x.name} type="button" className="choice" onClick={() => setEdit(x.make())}><b>{x.name}</b><p>{x.text}</p></button>)}</div></section>
      )}
      {automations.length > 0 && <RunLog />}
      {edit && <Editor initial={edit} onClose={() => setEdit(null)} />}
    </div>
  )
}

// ── In words ────────────────────────────────────────────────────────────────

const OPS: Record<Op, string> = { '==': '=', '!=': '≠', '>': '>', '<': '<' }
const capOf = (d: Device | undefined, id: string): Capability => d?.capabilities.find((c) => c.id === id) ?? { id, type: 'text' }

function testText(x: StateTest, devices: Record<string, Device>) {
  const d = devices[x.deviceId], c = capOf(d, x.cap)
  return `${d?.name ?? '?'}: ${c.type === 'bool' && x.op === '==' ? valueText(c, x.value, d?.kind).toLowerCase() : `${capInline(c)} ${OPS[x.op]} ${valueText(c, x.value)}`}`
}
function targetText(x: Target, devices: Record<string, Device>, home: Home | null) {
  if (x.scope === 'device') return devices[x.id]?.name ?? '?'
  const kind = pick(kindOf(x.kind as DeviceKind))
  if (x.scope === 'home') return `${kind} (${t('wholeHome').toLowerCase()})`
  const place = x.scope === 'level' ? home?.levels.find((l) => l.id === x.id)?.name : home?.levels.flatMap((l) => l.rooms).find((r) => r.id === x.id)?.name
  return `${kind} (${place ?? '?'})`
}
const triggerText = (x: Trigger, devices: Record<string, Device>) =>
  x.type === 'state' ? testText(x, devices) + (x.forSec ? ` ${Math.round(x.forSec / 60)} ${unit('min')}` : '')
    : x.type === 'time' ? `${x.at}${x.days.length ? ` (${x.days.map(weekday).join(', ')})` : ''}`
    : x.type === 'sun' ? `${t(x.rise ? 'rise' : 'set')}${x.offsetMin ? ` ${x.offsetMin > 0 ? '+' : '−'}${Math.abs(x.offsetMin)}` : ''}`
    : x.event === 'arrives' || x.event === 'leaves' ? `${useStore.getState().people.find((p) => p.id === x.personId)?.name ?? t('anyone')} ${t(x.event)}` : t(x.event)
const actionText = (x: Action, devices: Record<string, Device>, home: Home | null) =>
  x.type === 'delay' ? `${t('delay').toLowerCase()} ${Math.round(x.sec / 60) || 1} ${unit('min')}` : x.type === 'notify' ? `${t('notify').toLowerCase()}: ${x.text}`
    : `${targetText(x.target, devices, home)}: ${setText(x, devices)}`
/** “target 21°”, but only “locked” for what is either one or the other. */
function setText(x: Extract<Action, { type: 'command' }>, devices: Record<string, Device>) {
  const { target } = x, d = Object.values(devices).find((d) => (target.scope === 'device' ? d.id === target.id : d.kind === target.kind) && d.capabilities.some((c) => c.id === x.cap))
  if (x.cap === 'on' && d?.kind !== 'valve') return t(x.value ? 'on1' : 'off1')
  const c = capOf(d, x.cap)
  if (c.type === 'action') return buttonText(String(x.value)).toLowerCase()
  return typeof x.value === 'boolean' ? valueText(c, x.value, d?.kind).toLowerCase() : `${capInline(c)} ${valueText(c, x.value)}`
}
function summary(a: Automation, devices: Record<string, Device>, home: Home | null) {
  const when = a.triggers.length ? a.triggers.map((x) => triggerText(x, devices)).join(' / ') : t('scene')
  return `${when} → ${a.actions.map((x) => actionText(x, devices, home)).join(', ')}`
}
const weekday = (n: number) => new Date(2024, 0, n).toLocaleDateString(locale(), { weekday: 'short' })

// ── Examples built from the devices that are really here ────────────────────

function useExamples() {
  const { devices, settings } = useStore()
  return useMemo(() => {
    const first = (kind: DeviceKind) => Object.values(devices).find((d) => d.kind === kind)
    const place = !!settings?.location
    const motionS = first('motion'), light = first('light'), door = first('contact'), sun = first('solar'), car = first('ev_charger')
    const make = (name: string, x: Partial<Automation>) => () => ({ ...blank(), name, ...x })
    return [
      motionS && light && { name: t('x1'), text: t('x1t'), make: make(t('x1'), { triggers: [{ type: 'state', deviceId: motionS.id, cap: 'motion', op: '==', value: true, forSec: 0 }], conditions: place ? [{ type: 'dark', dark: true }] : [], actions: [{ type: 'command', target: { scope: 'device', id: light.id }, cap: 'on', value: true }, { type: 'delay', sec: 300 }, { type: 'command', target: { scope: 'device', id: light.id }, cap: 'on', value: false }] }) },
      light && { name: t('x2'), text: t('x2t'), make: make(t('x2'), { triggers: [{ type: 'presence', event: 'last_leaves', personId: null }], actions: [{ type: 'command', target: { scope: 'home', kind: 'light' }, cap: 'on', value: false }] }) },
      door && { name: t('x3'), text: t('x3t'), make: make(t('x3'), { triggers: [{ type: 'state', deviceId: door.id, cap: 'contact', op: '==', value: true, forSec: 300 }], conditions: [{ type: 'time', from: '22:00', to: '07:00', days: [] }], actions: [{ type: 'notify', text: door.name, alarm: true }] }) },
      sun && car && { name: t('x4'), text: t('x4t'), make: make(t('x4'), { triggers: [{ type: 'state', deviceId: sun.id, cap: 'power', op: '>', value: 2000, forSec: 300 }], actions: [{ type: 'command', target: { scope: 'device', id: car.id }, cap: 'on', value: true }] }) },
    ].filter((x): x is { name: string; text: string; make: () => Automation } => !!x)
  }, [devices, settings?.location])
}

// ── Editor ──────────────────────────────────────────────────────────────────

function Editor({ initial, onClose }: { initial: Automation; onClose: () => void }) {
  const [a, set] = useState(initial)
  const [removing, setRemoving] = useState(false)
  const devices = useStore((s) => s.devices)
  const some = Object.values(devices).find((d) => d.capabilities.some(reads))
  const test = (): StateTest => {
    const c = some!.capabilities.find(reads)!
    return { deviceId: some!.id, cap: c.id, op: c.type === 'number' ? '>' : '==', value: defaultValue(c, some!) }
  }
  const save = () => void attempt(post('/automations', { ...a, ...(initial.id && { base: initial }) })).then((ok) => ok && onClose())
  const list = <K extends 'triggers' | 'conditions' | 'actions'>(key: K) => ({
    add: (x: Automation[K][number]) => set({ ...a, [key]: [...a[key], x] }),
    edit: (i: number) => (x: Automation[K][number]) => set({ ...a, [key]: a[key].map((y, k) => (k === i ? x : y)) }),
    drop: (i: number) => () => set({ ...a, [key]: a[key].filter((_, k) => k !== i) }),
    move: (i: number, by: 1 | -1) => () => {
      const next = [...a[key]] as Automation[K][number][]
      ;[next[i], next[i + by]] = [next[i + by]!, next[i]!]
      set({ ...a, [key]: next })
    },
  })
  const T = list('triggers'), C = list('conditions'), A = list('actions')
  if (removing) return <Confirm title={t('remove')} text={t('removeText', { name: a.name })} action={t('remove')} onClose={() => setRemoving(false)} onYes={() => (void attempt(del(`/automations/${a.id}`)), onClose())} />
  return (
    <Dialog wide title={a.id ? a.name : t('add')} onClose={onClose} footer={<>{a.id && <Button tone="danger" icon={<Trash2 size={18} />} onClick={() => setRemoving(true)}>{t('remove')}</Button>}<Button tone="primary" disabled={!a.name.trim() || !a.actions.length} onClick={save}>{t('save')}</Button></>}>
      <div className="stack flow">
        <TextField label={t('name')} value={a.name} onChange={(name) => set({ ...a, name })} maxLength={80} />
        <Section title={t('when')} hint={t('whenHint')}>
          {a.triggers.map((x, i) => <Step key={i} icon={ICON[x.type]} title={t(x.type)} onDrop={T.drop(i)}><TriggerFields x={x} onChange={T.edit(i)} /></Step>)}
          <Adder options={[...(some ? [['state', () => T.add({ type: 'state', forSec: 0, ...test() })] as const] : []), ['time', () => T.add({ type: 'time', at: '07:30', days: [] })], ['sun', () => T.add({ type: 'sun', rise: false, offsetMin: 0 })], ['presence', () => T.add({ type: 'presence', event: 'last_leaves', personId: null })]]} />
        </Section>
        <Section title={t('iff')} extra={a.conditions.length > 1 && <Segmented label={t('iff')} value={a.all ? 'all' : 'any'} options={[['all', t('all')], ['any', t('any')]]} onChange={(v) => set({ ...a, all: v === 'all' })} />}>
          {a.conditions.map((x, i) => <Step key={i} icon={ICON[x.type]} title={t(x.type)} onDrop={C.drop(i)}><ConditionFields x={x} onChange={C.edit(i)} /></Step>)}
          <Adder options={[...(some ? [['state', () => C.add({ type: 'state', ...test() })] as const] : []), ['time', () => C.add({ type: 'time', from: '22:00', to: '07:00', days: [] })], ['presence', () => C.add({ type: 'presence', anyone: true })], ['dark', () => C.add({ type: 'dark', dark: true })]]} />
        </Section>
        <Section title={t('then')}>
          {a.actions.map((x, i) => <Step key={i} icon={ICON[x.type]} title={t(x.type)} onDrop={A.drop(i)} {...(i > 0 && { onUp: A.move(i, -1) })} {...(i < a.actions.length - 1 && { onDown: A.move(i, 1) })}><ActionFields x={x} onChange={A.edit(i)} /></Step>)}
          <Adder options={[['command', () => A.add({ type: 'command', target: { scope: 'home', kind: 'light' }, cap: 'on', value: false })], ['delay', () => A.add({ type: 'delay', sec: 300 })], ['notify', () => A.add({ type: 'notify', text: '', alarm: false })]]} />
        </Section>
      </div>
    </Dialog>
  )
}
const ICON = { state: <Zap size={18} />, time: <Clock size={18} />, sun: <Sunset size={18} />, dark: <Sunset size={18} />, presence: <Users size={18} />, command: <Zap size={18} />, delay: <Hourglass size={18} />, notify: <Bell size={18} /> }

const Section = ({ title, hint, extra, children }: { title: string; hint?: string; extra?: ReactNode; children: ReactNode }) => (
  <section className="flow-part"><header><h3>{title}</h3>{extra}</header>{hint && <p className="hint">{hint}</p>}<AnimatePresence initial={false}>{children}</AnimatePresence></section>
)
const Step = ({ icon, title, children, onDrop, onUp, onDown }: { icon: ReactNode; title: string; children: ReactNode; onDrop: () => void; onUp?: () => void; onDown?: () => void }) => (
  <motion.div layout="position" className="step" initial={{ opacity: 0, y: 8 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0 }} transition={spring}>
    <header>{icon}<b>{title}</b>{onUp && <IconButton label={t('up')} onClick={onUp}><ArrowUp size={16} /></IconButton>}{onDown && <IconButton label={t('down')} onClick={onDown}><ArrowDown size={16} /></IconButton>}<IconButton label={t('drop')} onClick={onDrop}><Trash2 size={16} /></IconButton></header>
    <div className="step-fields">{children}</div>
  </motion.div>
)
/** Sunrise and dusk depend on where the home is; asked right here, because leaving for the settings would lose the draft. */
function NeedPlace() {
  const settings = useStore((s) => s.settings)
  // What was open when the place became known stays, to show that it worked.
  const [missing] = useState(!settings?.location)
  return missing && settings && <div className="step-place stack"><p className="hint">{t('needPlace')}</p><LocationField value={settings} onChange={(next) => void saveSettings({ location: next.location, forecast: next.forecast })} /></div>
}
const Adder = ({ options }: { options: readonly (readonly [Parameters<typeof t>[0], () => void])[] }) => <div className="adder"><Plus size={18} aria-hidden />{options.map(([key, add]) => <Button key={key} onClick={add}>{t(key)}</Button>)}</div>

const defaultValue = (c: Capability, d?: Device): Value => (c.type === 'bool' ? true : c.type === 'number' ? Math.round(Number(d?.state[c.id] ?? c.min ?? 0)) : (c.options?.[0] ?? ''))

function ValueField({ cap, kind, value, onChange, label = t('value') }: { cap: Capability; kind?: DeviceKind; value: Value; onChange: (v: Value) => void; label?: string }) {
  if (cap.type === 'bool') return <SelectField label={label} value={value ? '1' : '0'} options={[['1', valueText(cap, true, kind)], ['0', valueText(cap, false, kind)]]} onChange={(v) => onChange(v === '1')} />
  if (cap.type === 'number') return <NumberField label={cap.unit ? `${label}, ${cap.unit}` : label} value={Number(value ?? 0)} onChange={onChange} />
  if (cap.options?.length) return <SelectField label={label} value={String(value)} options={cap.options.map((o) => [o, cap.type === 'action' ? buttonText(o) : optionText(o)] as const)} onChange={onChange} />
  return <TextField label={label} value={String(value ?? '')} onChange={onChange} />
}

const deviceOption = (d: Device, home: Home | null): Option<string> => {
  const note = locate(home, d.id)?.room?.name
  return [d.id, d.name, { icon: <KindIcon kind={d.kind} />, words: deviceWords(d, home), ...(note && !d.name.includes(note) && { note }) }]
}
function TestFields<T extends StateTest>({ x, onChange }: { x: T; onChange: (x: T) => void }) {
  const { devices, home } = useStore()
  const list = Object.values(devices).filter((d) => d.capabilities.some(reads)).sort((a, b) => a.name.localeCompare(b.name))
  const d = devices[x.deviceId], caps = d?.capabilities.filter(reads) ?? [], cap = capOf(d, x.cap)
  const choose = (d: Device, c: Capability) => onChange({ ...x, deviceId: d.id, cap: c.id, op: c.type === 'number' ? '>' : '==', value: defaultValue(c, d) })
  return (
    <>
      <SelectField wide label={t('device')} value={x.deviceId} options={list.map((d) => deviceOption(d, home))} onChange={(id) => { const n = devices[id]!; choose(n, n.capabilities.find((c) => c.id === x.cap) ?? n.capabilities.find(reads)!) }} />
      {caps.length > 1 && <SelectField wide label={t('reading')} value={x.cap} options={caps.map((c) => [c.id, capName(c)] as const)} onChange={(id) => choose(d!, capOf(d, id))} />}
      {cap.type !== 'bool' && <SelectField label={t('is')} value={x.op} options={(cap.type === 'number' ? (['>', '<', '==', '!='] as Op[]) : (['==', '!='] as Op[])).map((o) => [o, OPS[o]] as const)} onChange={(op) => onChange({ ...x, op })} />}
      <ValueField cap={cap} kind={d?.kind} value={x.value} onChange={(value) => onChange({ ...x, value })} />
    </>
  )
}
const Days = ({ value, onChange }: { value: number[]; onChange: (v: number[]) => void }) => (
  <div className="days" role="group" aria-label={t('days')}>{[1, 2, 3, 4, 5, 6, 7].map((n) => <button key={n} type="button" aria-pressed={!value.length || value.includes(n)} onClick={() => { const now = value.length ? value : [1, 2, 3, 4, 5, 6, 7]; const next = now.includes(n) ? now.filter((d) => d !== n) : [...now, n].sort(); onChange(next.length === 7 || !next.length ? [] : next) }}>{weekday(n)}</button>)}</div>
)

function TriggerFields({ x, onChange }: { x: Trigger; onChange: (x: Trigger) => void }) {
  const people = useStore((s) => s.people)
  switch (x.type) {
    case 'state': return <><TestFields x={x} onChange={onChange} /><NumberField label={t('forMin')} value={x.forSec / 60} onChange={(m) => onChange({ ...x, forSec: Math.max(0, Math.round(m * 60)) })} /></>
    case 'time': return <><TextField label={t('at')} type="time" value={x.at} onChange={(at) => onChange({ ...x, at })} /><Days value={x.days} onChange={(days) => onChange({ ...x, days })} /></>
    case 'sun': return <><SelectField label={t('event')} value={x.rise ? 'rise' : 'set'} options={[['rise', t('rise')], ['set', t('set')]]} onChange={(v) => onChange({ ...x, rise: v === 'rise' })} /><NumberField label={t('offset')} value={x.offsetMin} onChange={(m) => onChange({ ...x, offsetMin: Math.round(m) })} /><NeedPlace /></>
    case 'presence': return <><SelectField label={t('event')} value={x.event} options={(['first_arrives', 'last_leaves', 'arrives', 'leaves'] as const).map((e) => [e, t(e)] as const)} onChange={(event) => onChange({ ...x, event })} />{(x.event === 'arrives' || x.event === 'leaves') && <SelectField label={t('person')} value={x.personId ?? ''} options={[['', t('anyone')], ...people.map((p) => [p.id, p.name] as const)]} onChange={(id) => onChange({ ...x, personId: id || null })} />}</>
  }
}
function ConditionFields({ x, onChange }: { x: Condition; onChange: (x: Condition) => void }) {
  switch (x.type) {
    case 'state': return <TestFields x={x} onChange={onChange} />
    case 'time': return <><TextField label={t('from')} type="time" value={x.from} onChange={(from) => onChange({ ...x, from })} /><TextField label={t('to')} type="time" value={x.to} onChange={(to) => onChange({ ...x, to })} /><Days value={x.days} onChange={(days) => onChange({ ...x, days })} /></>
    case 'presence': return <SelectField label={t('condition')} value={x.anyone ? '1' : '0'} options={[['1', t('someone')], ['0', t('nobody')]]} onChange={(v) => onChange({ ...x, anyone: v === '1' })} />
    case 'dark': return <><SelectField label={t('condition')} value={x.dark ? '1' : '0'} options={[['1', t('isDark')], ['0', t('isLight')]]} onChange={(v) => onChange({ ...x, dark: v === '1' })} /><NeedPlace /></>
  }
}
function ActionFields({ x, onChange }: { x: Action; onChange: (x: Action) => void }) {
  const { devices, home } = useStore()
  if (x.type === 'delay') return <NumberField label={t('minutes')} value={x.sec / 60} onChange={(m) => onChange({ ...x, sec: Math.max(1, Math.round(m * 60)) })} />
  if (x.type === 'notify') return <><TextField wide label={t('text')} value={x.text} onChange={(text) => onChange({ ...x, text })} maxLength={300} /><SelectField label={t('alarm')} value={x.alarm ? '1' : '0'} options={[['0', valueText({ id: 'x', type: 'bool' }, false)], ['1', valueText({ id: 'x', type: 'bool' }, true)]]} onChange={(v) => onChange({ ...x, alarm: v === '1' })} /></>
  // One flat list instead of three nested choices: a device, or every device of a kind somewhere.
  const able = Object.values(devices).filter((d) => d.capabilities.some((c) => c.writable)).sort((a, b) => a.name.localeCompare(b.name))
  const kinds = [...new Set(able.map((d) => d.kind))]
  const key = (g: Target) => JSON.stringify(g)
  const groups: Option<string>[] = kinds.flatMap((kind) => {
    const places = home?.levels.flatMap((l) => {
      const here = l.placements.filter((p) => p.kind === kind && p.deviceId)
      return [...(here.length > 1 && home.levels.length > 1 ? [{ scope: 'level', id: l.id, kind } as const] : []), ...l.rooms.filter((r) => here.filter((p) => p.roomId === r.id).length > 1).map((r) => ({ scope: 'room', id: r.id, kind }) as const)]
    }) ?? []
    // “All of them” is worth offering where there are several.
    return [...(able.filter((d) => d.kind === kind).length > 1 ? [{ scope: 'home', kind } as const] : []), ...places].map((g): Option<string> => [key(g), targetText(g, devices, home), { icon: <KindIcon kind={kind} />, words: `${kindOf(kind).en} ${kindOf(kind).ru} ${kindOf(kind).search}` }])
  })
  const options: Option<string>[] = [...groups, ...able.map((d): Option<string> => [key({ scope: 'device', id: d.id }), d.name, deviceOption(d, home)[2]])]
  if (!options.some(([k]) => k === key(x.target))) options.unshift([key(x.target), targetText(x.target, devices, home)])
  const members = (g: Target) => able.filter((d) => (g.scope === 'device' ? d.id === g.id : d.kind === g.kind))
  const caps = [...new Map(members(x.target).flatMap((d) => d.capabilities.filter((c) => c.writable)).map((c) => [c.id, c])).values()]
  const cap = caps.find((c) => c.id === x.cap) ?? { id: x.cap, type: 'bool' as const }
  return (
    <>
      <SelectField wide label={t('target')} value={key(x.target)} options={options} onChange={(k) => { const target = JSON.parse(k) as Target; const c = members(target).flatMap((d) => d.capabilities).filter((c) => c.writable); const next = c.find((y) => y.id === x.cap) ?? c[0]; onChange({ ...x, target, ...(next && next.id !== x.cap && { cap: next.id, value: defaultValue(next) }) }) }} />
      {caps.length > 1 && <SelectField label={t('setTo')} value={x.cap} options={caps.map((c) => [c.id, capName(c)] as const)} onChange={(id) => { const c = caps.find((c) => c.id === id)!; onChange({ ...x, cap: id, value: defaultValue(c) }) }} />}
      <ValueField label={t('value')} cap={cap} kind={members(x.target)[0]?.kind} value={x.value} onChange={(value) => onChange({ ...x, value })} />
    </>
  )
}

function RunLog() {
  const automations = useStore((s) => s.automations)
  const [log, setLog] = useState<{ automationId: string; t: number; ok: boolean; detail: string }[]>([])
  useEffect(() => {
    const load = () => void get<typeof log>('/automations/log?limit=20').then(setLog, () => {})
    load()
    const i = setInterval(load, 10_000)
    return () => clearInterval(i)
  }, [automations])
  return (
    <Card title={t('history')}>
      {log.length ? <ol className="log">{log.map((e, i) => <li key={i} data-level={e.ok ? 'info' : 'warning'}><time>{day(e.t)}, {time(e.t)}</time><span>{automations.find((a) => a.id === e.automationId)?.name ?? '—'}{!e.ok && <small>{localize(e.detail)}</small>}</span></li>)}</ol> : <p className="hint">{t('noRuns')}</p>}
    </Card>
  )
}
