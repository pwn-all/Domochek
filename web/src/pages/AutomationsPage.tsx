import { ArrowDown, ArrowUp, Bell, Clock, Hourglass, Play, Plus, Sunset, Trash2, Users, Workflow, Zap } from 'lucide-react'
import { AnimatePresence, motion } from 'motion/react'
import { useEffect, useMemo, useState, type ReactNode } from 'react'
import { pick, strings } from '../i18n'
import { localize } from '../i18n/server'
import { del, get, post, type Action, type Automation, type Condition, type History, type Op, type StateTest, type Target, type Trigger } from '../lib/api'
import { kindOf } from '../lib/catalog'
import { base, inWholeF, KindIcon, ONE_F, reads } from '../lib/device-ui'
import { actionText as buttonText, buttonName, capInline, capName, day, deviceWords, isBare, locate, matches, optionText, time, titleOf, lasting, valueText } from '../lib/format'
import { wholePower } from '../lib/power'
import { attempt, saveSettings, toast, useStore } from '../lib/store'
import type { Capability, Device, DeviceKind, Home, Value } from '../lib/types'
import { Button, Card, Confirm, Dialog, Empty, IconButton, MANY, NumberField, SearchField, Segmented, SelectField, Switch, TextField, onGrid, spring, type Option } from '../ui'
import { Days, LocationField, onDays } from './settings-fields'

const t = strings({
  en: {
    title: 'Automations', add: 'New automation', none: 'Let the house act by itself', noneText: 'Start from an example or build your own: when something happens, only if conditions hold, do this.', run: 'Run now', done: 'Done: {name}', on: '{name}: enabled', history: 'Recent runs', noRuns: 'Nothing has run yet',
    when: 'When', whenHint: 'Any of these starts it. Leave empty for a scene that you run by hand.', iff: 'Only if', then: 'Do', name: 'Name', save: 'Save', remove: 'Delete', removeText: '“{name}” will be deleted.', addTrigger: 'Add a trigger', addCondition: 'Add a condition', addAction: 'Add an action', all: 'all are true', any: 'any is true', otherWord: 'Another word…', itsWord: 'Exactly as the device says it, in its own language.',
    state: 'Device', time: 'Time', sun: 'Sun', presence: 'People', dark: 'Daylight', command: 'Control', delay: 'Wait', notify: 'Notify', device: 'Which', reading: 'Reading', is: 'is', value: 'Value', forMin: 'for, min', at: 'At', condition: 'Condition', from: 'From', to: 'To', rise: 'Sunrise', set: 'Sunset', offset: 'Shift, min', needPlace: 'To know when the sun rises and sets, the hub needs to know where the home is', find: 'Find an automation', nothing: 'Nothing found', event: 'Event', person: 'Who', anyone: 'Anyone', arrives: 'comes home', leaves: 'leaves', first_arrives: 'First one comes home', last_leaves: 'Last one leaves', someone: 'Someone is home', nobody: 'Nobody is home', isDark: 'It is dark outside', isLight: 'It is light outside', target: 'What', oneDevice: 'One device', wholeHome: 'All in the house', setTo: 'Set', to2: 'to', minutes: 'Minutes', text: 'Text', alarm: 'Urgent', up: 'Earlier', down: 'Later', drop: 'Remove this step', noDevices: 'Add a device first', examples: 'Examples',
    x1: 'Light on movement', x2: 'Lights off when all leave', x3: 'Warn about an open door at night', x4: 'Charge the car from the sun', x1t: 'Turns a lamp on in the dark and off after a while', x2t: 'Every lamp goes off with the last person', x3t: 'Notifies if a door stays open late', x4t: 'Starts when the panels give more than the house needs', x4sun: 'Starts when the panels give more than 2 kW',
    scene: 'Scene', on1: 'on', off1: 'off',
  },
  ru: {
    title: 'Сценарии', add: 'Новый сценарий', none: 'Пусть дом действует сам', noneText: 'Начните с примера или соберите своё: когда что-то случилось, только если верны условия, сделать это.', run: 'Запустить', done: 'Выполнено: {name}', on: '{name}: включён', history: 'Последние запуски', noRuns: 'Пока ничего не запускалось',
    when: 'Когда', whenHint: 'Сработает от любого из событий. Оставьте пустым, если это сцена, которую вы запускаете сами.', iff: 'Только если', then: 'Сделать', name: 'Название', save: 'Сохранить', remove: 'Удалить', removeText: 'Сценарий «{name}» будет удалён.', addTrigger: 'Добавить событие', addCondition: 'Добавить условие', addAction: 'Добавить действие', all: 'верны все', any: 'верно любое', otherWord: 'Другое слово…', itsWord: 'Точно так, как говорит само устройство, на его языке.',
    state: 'Устройство', time: 'Время', sun: 'Солнце', presence: 'Люди', dark: 'Светло или темно', command: 'Управление', delay: 'Пауза', notify: 'Уведомление', device: 'Какое', reading: 'Показание', is: 'условие', value: 'Значение', forMin: 'дольше, мин', at: 'В', condition: 'Условие', from: 'С', to: 'До', rise: 'Восход', set: 'Закат', offset: 'Сдвиг, мин', needPlace: 'Чтобы знать время восхода и заката, хабу нужно знать, где находится дом', find: 'Найти сценарий', nothing: 'Ничего не найдено', event: 'Событие', person: 'Кто', anyone: 'Кто угодно', arrives: 'приходит домой', leaves: 'уходит', first_arrives: 'Пришёл первый', last_leaves: 'Ушёл последний', someone: 'Кто-то дома', nobody: 'Никого нет дома', isDark: 'На улице темно', isLight: 'На улице светло', target: 'Что', oneDevice: 'Одно устройство', wholeHome: 'Все в доме', setTo: 'Установить', to2: 'в', minutes: 'Минуты', text: 'Текст', alarm: 'Срочно', up: 'Раньше', down: 'Позже', drop: 'Убрать этот шаг', noDevices: 'Сначала добавьте устройство', examples: 'Примеры',
    x1: 'Свет при движении', x2: 'Выключить свет, когда все ушли', x3: 'Предупредить об открытой двери ночью', x4: 'Заряжать авто от солнца', x1t: 'Включает лампу в темноте и гасит её через время', x2t: 'Все лампы гаснут вместе с последним ушедшим', x3t: 'Сообщит, если дверь осталась открытой поздно вечером', x4t: 'Начнёт, когда панели дают больше, чем нужно дому', x4sun: 'Начнёт, когда панели дают больше 2 кВт',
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
            <IconButton label={t('run')} disabled={!a.enabled && !user?.admin} onClick={() => run(a)}><Play size={18} /></IconButton>
            {/* What is only started by hand needs none, unless it was switched off before. */}
            {(a.triggers.length > 0 || !a.enabled) && <Switch label={t('on', { name: a.name })} checked={a.enabled} disabled={!user?.admin} onChange={(enabled) => void attempt(post('/automations', { ...a, enabled, base: a }))} />}
          </motion.li>
        ))}
      </ul>
      {user?.admin && examples.length > 0 && automations.length < 4 && (
        <section className="stack"><h2>{t('examples')}</h2><div className="choice-grid">{examples.map((x) => <button key={x.name} type="button" className="choice" onClick={() => setEdit(x.make())}><b>{x.name}</b><p>{x.text}</p></button>)}</div></section>
      )}
      {automations.length > 0 && <RunLog />}
      {/* What is saved late does not close the next one. */}
      {edit && <Editor initial={edit} onClose={() => setEdit((now) => (now === edit ? null : now))} />}
    </div>
  )
}

// ── In words ────────────────────────────────────────────────────────────────

const OPS: Record<Op, string> = { '==': '=', '!=': '≠', '>': '>', '<': '<' }
const capOf = (d: Device | undefined, id: string): Capability => d?.capabilities.find((c) => c.id === id) ?? { id, type: 'text' }

/** Which of several switches, doors or probes of one device; and what is told with a mere “yes”. */
const which = (d: Device | undefined, c: Capability) => (isBare(c) || (d?.capabilities.filter((o) => o.type === c.type && base(o.id) === base(c.id)).length ?? 0) > 1 ? `${capInline(c)} ` : '')
/** With its room, where another one is called so too. */
function called(id: string) {
  const { devices, home } = useStore.getState(), d = devices[id], room = d && Object.values(devices).some((o) => o !== d && o.name === d.name) && locate(home, id)?.title
  return !d ? '?' : room ? `${d.name} (${room})` : d.name
}
function testText(x: StateTest, devices: Record<string, Device>) {
  const d = devices[x.deviceId], c = capOf(d, x.cap)
  // A limit of 0.4 W is not one of 0 W, nor 1.234 kWh one of 1.23. What was °F is no finer than it is entered.
  const digits = String(rounded(Number(x.value), c.unit)).split('.')[1]?.length ?? 0
  const exact: Capability = c.type === 'number' ? { ...c, writable: true, step: Number(`1e-${digits}`) } : c
  // “Finished” is only what we call it: the hub compares what the device says.
  if (freely(c, d?.kind)) return `${called(x.deviceId)}: ${capInline(c, d?.kind)} ${OPS[x.op]} ${wordText(String(x.value))}`
  return `${called(x.deviceId)}: ${c.type === 'bool' && x.op === '==' ? which(d, c) + valueText(c, x.value, d?.kind).toLowerCase() : `${capInline(c, d?.kind)} ${OPS[x.op]} ${valueText(exact, x.value)}`}`
}
function targetText(x: Target, home: Home | null) {
  if (x.scope === 'device') return called(x.id)
  const kind = pick(kindOf(x.kind as DeviceKind))
  if (x.scope === 'home') return `${kind} (${t('wholeHome').toLowerCase()})`
  const floor = home?.levels.find((l) => (x.scope === 'level' ? l.id === x.id : l.rooms.some((r) => r.id === x.id)))
  const place = x.scope === 'level' ? floor?.name : floor && titleOf(home, floor, floor.rooms.find((r) => r.id === x.id))
  return `${kind} (${place ?? '?'})`
}
const triggerText = (x: Trigger, devices: Record<string, Device>) =>
  x.type === 'state' ? testText(x, devices) + (x.forSec ? ` ${lasting(x.forSec)}` : '')
    : x.type === 'time' ? `${x.at}${onDays(x.days)}`
    : x.type === 'sun' ? `${t(x.rise ? 'rise' : 'set')}${x.offsetMin ? ` ${x.offsetMin > 0 ? '+' : '−'}${Math.abs(x.offsetMin)}` : ''}`
    : x.event === 'arrives' || x.event === 'leaves' ? `${x.personId ? (useStore.getState().people.find((p) => p.id === x.personId)?.name ?? '?') : t('anyone')} ${t(x.event)}` : t(x.event)
const actionText = (x: Action, devices: Record<string, Device>, home: Home | null) =>
  x.type === 'delay' ? `${t('delay').toLowerCase()} ${lasting(x.sec)}` : x.type === 'notify' ? `${t('notify').toLowerCase()}: ${x.text}`
    : `${targetText(x.target, home)}: ${setText(x, devices, home)}`
/** “target 21°”, but only “locked” for what is either one or the other. */
function setText(x: Extract<Action, { type: 'command' }>, devices: Record<string, Device>, home: Home | null) {
  const { target } = x, there = membersOf(target, Object.values(devices), home), d = there.find((d) => d.capabilities.some((c) => c.id === x.cap)) ?? there[0]
  const c = (target.scope !== 'device' && together(there, true).find((c) => c.id === x.cap)) || capOf(d, x.cap), one = target.scope === 'device' || c.id !== base(c.id) || isBare(c) ? which(d, c) : ''
  if (base(x.cap) === 'on' && c.type === 'bool' && d?.kind !== 'valve') return one + t(x.value ? 'on1' : 'off1')
  // A button that can only be pressed is told by its name.
  if (c.type === 'action') return x.value === 'press' ? buttonName(c).toLowerCase() : one + buttonText(String(x.value)).toLowerCase()
  return typeof x.value === 'boolean' ? one + valueText(c, x.value, d?.kind).toLowerCase() : `${capInline(c)} ${valueText(c, x.value)}`
}
function summary(a: Automation, devices: Record<string, Device>, home: Home | null) {
  const when = a.triggers.length ? a.triggers.map((x) => triggerText(x, devices)).join(' / ') : t('scene')
  return `${when} → ${a.actions.map((x) => actionText(x, devices, home)).join(', ')}`
}

// ── Examples built from the devices that are really here ────────────────────

function useExamples() {
  const { devices, settings } = useStore()
  return useMemo(() => {
    const first = (kind: DeviceKind, cap?: string, set = false) => Object.values(devices).find((d) => d.kind === kind && (!cap || d.capabilities.some((c) => c.id === cap && (c.writable || !set))))
    // Without a place nobody knows when it gets dark there.
    const place = !!settings?.location
    const motionS = first('motion'), sees = motionS?.capabilities.find((c) => c.type === 'bool' && (c.id === 'motion' || c.id === 'occupancy'))?.id, light = first('light', 'on', true), door = first('contact', 'contact'), of = (kind: DeviceKind) => Object.values(devices).filter((d) => d.kind === kind), told = (kind: DeviceKind) => of(kind).filter(wholePower), grid = told('meter')[0], bank = of('battery').length === 1 ? told('battery')[0] : undefined
    // What goes out into the grid is from the sun, unless a battery may give it: then the inverter and the battery have to say so. Of several nobody can ask the sum.
    const sun = !grid ? told('solar')[0] : told('meter').length > 1 ? undefined : !of('battery').length ? first('solar') : bank && of('solar').length === 1 ? told('solar')[0] : undefined, car = first('ev_charger', 'on', true)
    const make = (name: string, x: Partial<Automation>) => () => ({ ...blank(), name, ...x })
    return [
      motionS && sees && light && { name: t('x1'), text: t('x1t'), make: make(t('x1'), { triggers: [{ type: 'state', deviceId: motionS.id, cap: sees, op: '==', value: true, forSec: 0 }], conditions: [place ? { type: 'dark', dark: true } : { type: 'time', from: '20:00', to: '07:00', days: [] }], actions: [{ type: 'command', target: { scope: 'device', id: light.id }, cap: 'on', value: true }, { type: 'delay', sec: 300 }, { type: 'command', target: { scope: 'device', id: light.id }, cap: 'on', value: false }] }) },
      light && { name: t('x2'), text: t('x2t'), make: make(t('x2'), { triggers: [{ type: 'presence', event: 'last_leaves', personId: null }], actions: [{ type: 'command', target: { scope: 'home', kind: 'light' }, cap: 'on', value: false }] }) },
      door && { name: t('x3'), text: t('x3t'), make: make(t('x3'), { triggers: [{ type: 'state', deviceId: door.id, cap: 'contact', op: '==', value: true, forSec: 300 }], conditions: [{ type: 'time', from: '22:00', to: '07:00', days: [] }], actions: [{ type: 'notify', text: door.name, alarm: true }] }) },
      sun && car && { name: t('x4'), text: t(grid ? 'x4t' : 'x4sun'), make: make(t('x4'), { triggers: [{ type: 'state', ...(grid ? { deviceId: grid.id, op: '<', value: -1500 } : { deviceId: sun.id, op: '>', value: 2000 }), cap: wholePower(grid ?? sun)!.id, forSec: 300 }], ...(grid && bank && { conditions: [{ type: 'state', deviceId: sun.id, cap: wholePower(sun)!.id, op: '>', value: 1500 }, { type: 'state', deviceId: bank.id, cap: wholePower(bank)!.id, op: '>', value: -100 }] }), actions: [{ type: 'command', target: { scope: 'device', id: car.id }, cap: 'on', value: true }] }) },
    ].filter((x): x is { name: string; text: string; make: () => Automation } => !!x)
  }, [devices, settings?.location])
}

// ── Editor ──────────────────────────────────────────────────────────────────

function Editor({ initial, onClose }: { initial: Automation; onClose: () => void }) {
  const [a, set] = useState(initial)
  const [removing, setRemoving] = useState(false), [busy, setBusy] = useState(false)
  const devices = useStore((s) => s.devices)
  const some = Object.values(devices).find((d) => d.capabilities.some(reads))
  const test = (): StateTest => {
    const c = some!.capabilities.find(reads)!
    return { deviceId: some!.id, cap: c.id, op: c.type === 'number' ? '>' : '==', value: defaultValue(c, some!) }
  }
  const able = Object.values(devices).filter((d) => d.capabilities.some((c) => c.writable))
  /** All lights, or where there are none the first thing that can be told something. */
  const order = (): Action => {
    if (able.some((d) => d.kind === 'light' && d.capabilities.some((c) => c.id === 'on' && c.writable))) return { type: 'command', target: { scope: 'home', kind: 'light' }, cap: 'on', value: false }
    const d = able.sort((a, b) => a.name.localeCompare(b.name))[0]!, c = d.capabilities.find((c) => c.writable)!
    return { type: 'command', target: { scope: 'device', id: d.id }, cap: c.id, value: defaultValue(c, d) }
  }
  const save = () => { setBusy(true); void attempt(post('/automations', { ...a, ...(initial.id && { base: initial }) })).then((ok) => (ok ? onClose() : setBusy(false))) }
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
    <Dialog wide title={a.id ? a.name : t('add')} onClose={onClose} footer={<>{a.id && <Button tone="danger" icon={<Trash2 size={18} />} onClick={() => setRemoving(true)}>{t('remove')}</Button>}<Button tone="primary" disabled={busy || !a.name.trim() || !a.actions.length} onClick={save}>{t('save')}</Button></>}>
      {/* What is changed while it is being saved would be lost. */}
      <div className="stack flow" inert={busy}>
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
          <Adder options={[...(able.length ? [['command', () => A.add(order())] as const] : []), ['delay', () => A.add({ type: 'delay', sec: 300 })], ['notify', () => A.add({ type: 'notify', text: '', alarm: false })]]} />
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

/** 21.11 of 70 °F, but not next to zero, where the hub compares more exactly. Of all else nothing is lost, 21.125 °C included: above 123.45 a meter that says 123.451 is already. */
const rounded = (n: number, unit?: string) => +n.toFixed(unit === '°C' && Math.abs(+n.toFixed(2)) >= 1 && Math.abs(n - +n.toFixed(6)) > 1e-9 ? 2 : 6)
/** What a player says of itself in Home Assistant, which does not tell its words. */
const PLAYER = ['playing', 'paused', 'idle', 'buffering', 'standby', 'on', 'off']
const plays = (c: Capability, kind?: DeviceKind) => c.type === 'text' && /^status(_\d+)?$/.test(c.id) && (kind === 'tv' || kind === 'media')
/** It says what it likes, and nobody has told its words. */
const freely = (c: Capability, kind?: DeviceKind) => c.type === 'text' && !c.options?.length && !plays(c, kind)
const wordText = (word: string) => { const ours = optionText(word); return ours === word || ours.toLowerCase() === word ? ours : `${ours} (${word})` }
const defaultValue = (c: Capability, d?: Device): Value => (c.type === 'bool' ? true : c.type === 'number' ? Math.min(c.max ?? Infinity, Math.max(c.min ?? -Infinity, rounded(Number(d?.state[c.id] ?? c.min ?? 0), c.unit))) : (c.options?.[0] ?? ([d?.state[c.id]].find((v) => typeof v === 'string') || (plays(c, d?.kind) ? PLAYER[0]! : ''))))

/** Some blinds only go all the way. */
const wholly = (c: Capability) => c.type === 'number' && /^position(_\d+)?$/.test(c.id) && (c.step ?? 1) >= (c.max ?? 100) - (c.min ?? 0)
/** Can this be set to what was chosen for another device? */
const takes = (c: Capability, v: Value) => (c.type === 'bool' ? typeof v === 'boolean' : c.type === 'number' ? typeof v === 'number' && v >= (c.min ?? v) && v <= (c.max ?? v) && !(wholly(c) && v !== (c.min ?? 0) && v !== (c.max ?? 100)) : typeof v === 'string' && (!c.options?.length || c.options.includes(v)))

const gridOf = (c: Capability) => ({ min: c.min, max: c.max, step: c.step, from: c.step === ONE_F ? inWholeF(c.min ?? 0, 0).min : c.min })

/** Whom an order goes to. */
function membersOf(g: Target, all: Device[], home: Home | null) {
  const there = home?.levels.flatMap((l) => l.placements.filter((p) => (g.scope === 'room' ? p.roomId === g.id : g.scope === 'level' && l.id === g.id)).map((p) => p.deviceId))
  return all.filter((d) => (g.scope === 'device' ? d.id === g.id : d.kind === g.kind && (g.scope === 'home' || !!there?.includes(d.id))))
}
/** What these devices can be told, and for several of them only what each of those that know it understands. */
function together(list: Device[], group: boolean): Capability[] {
  const all = new Map<string, Capability>(), clash = new Set<string>()
  // In a group an order is for every drive of a blind or a gate, the second one of a controller too, and one whose button does not know
  // the way takes the place at its end (resolve in src/automation.rs).
  const reached = (d: Device, c: Capability) => {
    const [, way, no = ''] = (group && (d.kind === 'cover' || d.kind === 'gate') && /^(position|action)(_\d+)?$/.exec(c.id)) || []
    if (!way) return [c]
    const ends = way === 'action' && c.options && d.capabilities.some((p) => p.writable && p.id === `position${no}`) ? ['open', 'close'] : []
    const whole = { ...c, id: way, ...(c.options && { options: [...new Set([...c.options, ...ends])] }) }
    return no ? [c, whole] : [whole]
  }
  for (const c of list.flatMap((d) => d.capabilities.filter((c) => c.writable).flatMap((c) => reached(d, c)))) {
    const o = all.get(c.id)
    // Thirty may be seconds for one of them and minutes for the other.
    if (o && (o.type !== c.type || (o.unit && c.unit && o.unit !== c.unit))) clash.add(c.id)
    // The widest steps count from the least of the one that has them, and not from that of another.
    const wide = (c.step ?? 0) > (o?.step ?? 0) ? c : o, least = Math.max(o?.min ?? -Infinity, c.min ?? -Infinity), { step = 0, min: base = least } = wide ?? {}
    const min = step && step !== ONE_F && Number.isFinite(base) ? +(base + Math.ceil((least - base) / step - 1e-6) * step).toFixed(6) : least
    all.set(c.id, !o ? c : clash.has(c.id) ? o : {
      ...o, ...(c.unit && { unit: o.unit || c.unit }), ...(o.options && c.options && { options: o.options.filter((x) => c.options!.includes(x)) }),
      ...((o.min ?? c.min) !== undefined && { min }), ...((o.max ?? c.max) !== undefined && { max: Math.min(o.max ?? Infinity, c.max ?? Infinity) }),
      ...((o.step ?? c.step) !== undefined && { step: Math.max(o.step ?? 0, c.step ?? 0) }),
    })
  }
  // One that knows only open and closed goes nowhere in between, and the others would go there alone. Some know only one of the two.
  const only = (d: Device, c: Capability) => c.writable && /^action(_\d+)?$/.test(c.id) && !!c.options?.some((o) => o === 'open' || o === 'close') && !d.capabilities.some((p) => p.writable && p.id === c.id.replace('action', 'position'))
  const place = all.get('position'), plain = list.filter((d) => d.kind === 'cover' || d.kind === 'gate').flatMap((d) => d.capabilities.filter((c) => only(d, c)))
  if (group && place && plain.length) {
    const { min = 0, max = 100 } = place, knows = (o: string) => plain.every((c) => c.options!.includes(o)), low = knows('close') ? min : max, high = knows('open') ? max : min
    if (low > high) all.delete('position')
    else all.set('position', { ...place, min: low, max: high, step: max - min })
  }
  return [...all.values()].filter((c) => !clash.has(c.id) && (c.options?.length ?? 1) > 0 && (c.min ?? -Infinity) <= (c.max ?? Infinity))
}

/** `set`: it is sent to the devices, which refuse what is beyond their limits. */
function ValueField({ cap, kind, value, onChange, set, label = t('value') }: { cap: Capability; kind?: DeviceKind; value: Value; onChange: (v: Value) => void; set?: boolean; label?: string }) {
  if (cap.type === 'bool') return <SelectField label={label} value={value ? '1' : '0'} options={[['1', valueText(cap, true, kind)], ['0', valueText(cap, false, kind)]]} onChange={(v) => onChange(v === '1')} />
  const { min = 0, max = 100 } = cap
  // A step from before such a blind was among them may ask for something in between.
  if (set && wholly(cap)) return <SelectField<string> label={label} value={value === max && max > 0 ? 'open' : value === min ? 'close' : ''} options={(['open', 'close'] as const).filter((o) => min < max || (o === 'open') === max > 0).map((o) => [o, buttonText(o)] as const)} onChange={(v) => onChange(v === 'open' ? max : min)} />
  if (cap.type === 'number') return <NumberField signed={(cap.min ?? -1) < 0} {...(set && gridOf(cap))} label={cap.unit ? `${label}, ${cap.unit}` : label} value={Number(value ?? 0)} onChange={onChange} />
  if (cap.options?.length) return <SelectField label={label} value={String(value)} options={cap.options.map((o) => [o, cap.type === 'action' ? buttonText(o) : optionText(o)] as const)} onChange={onChange} />
  if (plays(cap, kind)) return <SelectField label={label} value={String(value)} options={[...new Set([...PLAYER, String(value)])].map((o) => [o, optionText(o)] as const)} onChange={onChange} />
  return <TextField label={label} value={String(value ?? '')} onChange={onChange} />
}

/** The words this device has said lately, by the names they have here, or another one as it says it. */
function WordField({ device, cap, value, onChange }: { device: Device; cap: Capability; value: string; onChange: (v: Value) => void }) {
  const [heard, setHeard] = useState<string[]>([]), [other, setOther] = useState(false)
  useEffect(() => {
    let live = true
    const to = Date.now()
    // Without them there is still the field.
    void get<History>(`/devices/${device.id}/history?cap=${encodeURIComponent(cap.id)}&from=${to - 14 * 86_400_000}&to=${to}`).then((h) => live && setHeard(h.changes.map((c) => String(c.value ?? ''))), () => {})
    return () => { live = false }
  }, [device.id, cap.id])
  // What is being typed is none of its words yet.
  const typing = other || !value, words = [...new Set([...heard, String(device.state[cap.id] ?? ''), typing ? '' : value].reverse())].filter(Boolean).slice(0, 40).reverse()
  // "open" and "Open" look the same here, and only one of them is what it says now.
  const named = (w: string) => (words.some((o) => o !== w && wordText(o) === wordText(w)) ? `${optionText(w)} (${w})` : wordText(w))
  return (
    <>
      {words.length > 0 && <SelectField label={t('value')} value={typing ? '' : value} options={[...words.map((w) => [w, named(w)] as const), ['', t('otherWord')]]} onChange={(w) => { setOther(!w); if (w) onChange(w) }} />}
      {(typing || !words.length) && <TextField label={t('value')} hint={t('itsWord')} value={value} onChange={(w) => { setOther(true); onChange(w) }} />}
    </>
  )
}

const deviceOption = (d: Device, home: Home | null): Option<string> => {
  const note = locate(home, d.id)?.title
  return [d.id, d.name, { icon: <KindIcon kind={d.kind} />, words: deviceWords(d, home), ...(note && !d.name.includes(note) && { note }) }]
}
/** What the device that was here before could do is still named, or nobody could choose anything else. */
const withLost = (caps: Capability[], id: string, kind?: DeviceKind) => [...(caps.some((c) => c.id === id) ? [] : [{ id }]), ...caps].map((c) => [c.id, capName(c, kind)] as const)

function TestFields<T extends StateTest>({ x, onChange }: { x: T; onChange: (x: T) => void }) {
  const { devices, home } = useStore()
  const list = Object.values(devices).filter((d) => d.capabilities.some(reads)).sort((a, b) => a.name.localeCompare(b.name))
  const d = devices[x.deviceId], caps = d?.capabilities.filter(reads) ?? [], cap = capOf(d, x.cap)
  const choose = (d: Device, c: Capability) => onChange({ ...x, deviceId: d.id, cap: c.id, op: c.type === 'number' ? '>' : '==', value: defaultValue(c, d) })
  return (
    <>
      <SelectField wide label={t('device')} value={x.deviceId} options={list.map((d) => deviceOption(d, home))} onChange={(id) => { const n = devices[id]!; choose(n, n.capabilities.find((c) => reads(c) && c.id === x.cap) ?? n.capabilities.find(reads)!) }} />
      {(caps.length > 1 || (caps.length > 0 && !caps.some((c) => c.id === x.cap))) && <SelectField wide label={t('reading')} value={x.cap} options={withLost(caps, x.cap, d?.kind)} onChange={(id) => choose(d!, capOf(d, id))} />}
      {cap.type !== 'bool' && <SelectField label={t('is')} value={x.op} options={(cap.type === 'number' ? (['>', '<', '==', '!='] as Op[]) : (['==', '!='] as Op[])).map((o) => [o, OPS[o]] as const)} onChange={(op) => onChange({ ...x, op })} />}
      {/* Of two answers one is chosen, and the comparison that a device before this one had is not shown. */}
      {d && freely(cap, d.kind) ? <WordField key={d.id + cap.id} device={d} cap={cap} value={String(x.value ?? '')} onChange={(value) => onChange({ ...x, value })} /> : <ValueField cap={cap} kind={d?.kind} value={x.value} onChange={(value) => onChange({ ...x, value, ...(cap.type === 'bool' && { op: '==' as Op }) })} />}
    </>
  )
}

function TriggerFields({ x, onChange }: { x: Trigger; onChange: (x: Trigger) => void }) {
  const people = useStore((s) => s.people)
  switch (x.type) {
    case 'state': return <><TestFields x={x} onChange={onChange} /><NumberField label={t('forMin')} value={x.forSec / 60} onChange={(m) => onChange({ ...x, forSec: Math.max(0, Math.round(m * 60)) })} /></>
    case 'time': return <><TextField label={t('at')} type="time" value={x.at} onChange={(at) => onChange({ ...x, at })} /><Days value={x.days} onChange={(days) => onChange({ ...x, days })} /></>
    case 'sun': return <><SelectField label={t('event')} value={x.rise ? 'rise' : 'set'} options={[['rise', t('rise')], ['set', t('set')]]} onChange={(v) => onChange({ ...x, rise: v === 'rise' })} /><NumberField signed label={t('offset')} value={x.offsetMin} onChange={(m) => onChange({ ...x, offsetMin: Math.round(m) })} /><NeedPlace /></>
    case 'presence': return <><SelectField label={t('event')} value={x.event} options={(['first_arrives', 'last_leaves', 'arrives', 'leaves'] as const).map((e) => [e, t(e)] as const)} onChange={(event) => onChange({ ...x, event })} />{(x.event === 'arrives' || x.event === 'leaves') && <SelectField label={t('person')} value={x.personId ?? ''} options={[['', t('anyone')], ...(x.personId && !people.some((p) => p.id === x.personId) ? [[x.personId, '?'] as const] : []), ...people.map((p) => [p.id, p.name] as const)]} onChange={(id) => onChange({ ...x, personId: id || null })} />}</>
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
  // In one order, whoever has written it down.
  const key = (g: Target) => JSON.stringify(g, ['scope', 'id', 'kind'])
  const groups: Option<string>[] = kinds.flatMap((kind) => {
    const places = home?.levels.flatMap((l) => {
      const here = l.placements.filter((p) => p.kind === kind && p.deviceId)
      return [...(here.length > 1 && home.levels.length > 1 ? [{ scope: 'level', id: l.id, kind } as const] : []), ...l.rooms.filter((r) => here.filter((p) => p.roomId === r.id).length > 1).map((r) => ({ scope: 'room', id: r.id, kind }) as const)]
    }) ?? []
    // “All of them” is worth offering where there are several.
    return [...(able.filter((d) => d.kind === kind).length > 1 ? [{ scope: 'home', kind } as const] : []), ...places].map((g): Option<string> => [key(g), targetText(g, home), { icon: <KindIcon kind={kind} />, words: `${kindOf(kind).en} ${kindOf(kind).ru} ${kindOf(kind).search}` }])
  })
  // Things of one kind may have nothing in common that all of them could be told.
  const members = (g: Target) => membersOf(g, able, home)
  const told = (g: Target) => together(members(g), g.scope !== 'device')
  const options: Option<string>[] = [...groups.filter(([k]) => told(JSON.parse(k) as Target).length), ...able.map((d): Option<string> => [key({ scope: 'device', id: d.id }), d.name, deviceOption(d, home)[2]])]
  if (!options.some(([k]) => k === key(x.target))) options.unshift([key(x.target), targetText(x.target, home)])
  const caps = told(x.target)
  const cap = caps.find((c) => c.id === x.cap) ?? { id: x.cap, type: 'bool' as const }, lost = !caps.includes(cap)
  return (
    <>
      <SelectField wide label={t('target')} value={key(x.target)} options={options} onChange={(k) => { const target = JSON.parse(k) as Target; const c = told(target); const next = c.find((y) => y.id === x.cap) ?? c[0]; const kept = next?.id === x.cap && takes(next, x.value); onChange({ ...x, target, ...(next && !kept && { cap: next.id, value: defaultValue(next) }), ...(kept && typeof x.value === 'number' && { value: onGrid(x.value, gridOf(next)) }) }) }} />
      {(caps.length > 1 || lost) && <SelectField label={t('setTo')} value={x.cap} options={withLost(caps, x.cap)} onChange={(id) => { const c = caps.find((c) => c.id === id)!; onChange({ ...x, cap: id, value: defaultValue(c) }) }} />}
      {!lost && <ValueField set label={t('value')} cap={cap} kind={members(x.target)[0]?.kind} value={x.value} onChange={(value) => onChange({ ...x, value })} />}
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
