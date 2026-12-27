import { ChevronRight, CloudSun, MapPin, Plus, ShieldCheck, Thermometer, TriangleAlert, Zap } from 'lucide-react'
import { strings } from '../i18n'
import { insideNow, placeOf, roomSensors } from '../lib/climate'
import { GUARDS, isAlarm, isCamera, isOpen, isSeeing, known } from '../lib/device-ui'
import { locate, number, optionText, watts } from '../lib/format'
import { measuresPower, powerCap, powerNow, powerOf } from '../lib/power'
import { go, link } from '../lib/router'
import { useStore } from '../lib/store'
import { conditionIcon, useWeather } from '../lib/weather'
import type { Device, Home } from '../lib/types'
import type { SceneMode } from '../scene/api'
import { MODE_KINDS } from '../scene/scales'
import { Button } from '../ui'

const t = strings({
  en: {
    add: 'Add', climate: 'Inside {v}', mean: 'Inside {v} on average', outside: 'Outside', noPlace: 'say where the home is, and the weather appears', setPlace: 'Set the place', later: 'the weather has not arrived yet', range: 'warmest: {a}, coolest: {b}', energy: '{v} now', made: '{v} from the sun', counted: 'The meter counts', top: 'most of it: {a}', calm: 'Everything is closed and quiet', moves: 'Movement: {a}', open: 'Open: {n}', alarm: 'Needs attention: {a}', cameras: 'cameras: {n}', silent: 'The devices do not answer', mute: 'Not responding: {n}',
    no_climate: 'Inside', why_climate: 'add the first temperature sensor', no_energy: 'Nothing is measured yet', why_energy: 'a smart socket or a meter shows where the power goes', no_security: 'No cameras or door sensors', why_security: 'with them you see what is being watched',
  },
  ru: {
    add: 'Добавить', climate: 'Внутри {v}', mean: 'Внутри в среднем {v}', outside: 'Снаружи', noPlace: 'укажите место дома, и появится погода', setPlace: 'Указать место', later: 'погода ещё не пришла', range: 'теплее всего: {a}, прохладнее: {b}', energy: 'Сейчас {v}', made: '{v} от солнца', counted: 'Счётчик считает', top: 'больше всего: {a}', calm: 'Всё закрыто и спокойно', moves: 'Движение: {a}', open: 'Открыто: {n}', alarm: 'Требует внимания: {a}', cameras: 'камер: {n}', silent: 'Устройства не отвечают', mute: 'Не отвечают: {n}',
    no_climate: 'Внутри', why_climate: 'добавьте первый датчик температуры', no_energy: 'Пока ничего не измеряется', why_energy: 'умная розетка или счётчик покажут расход', no_security: 'Нет камер и датчиков дверей', why_security: 'с ними видно, что под присмотром',
  },
})

type Mode = Exclude<SceneMode, 'normal'>

/** What a mode has to say right now. `main` is null when the home has nothing for it. */
export function modeFacts(mode: Mode, home: Home | null, all: Device[]) {
  const list = all.filter((d) => d.online)
  const where = (d: Device) => locate(home, d.id)?.title || d.name
  const w = (v: number) => watts(v).replace(' ', '\u00a0')
  const most = <T,>(of: T[], by: (x: T) => number) => of.reduce<T | null>((a, b) => (a === null || by(b) > by(a) ? b : a), null)

  let main: string | null = null, more = '', bad = false
  if (mode === 'climate') {
    const deg = (v: number) => `${number(v)}°`, place = (d: Device) => placeOf(home, d, roomSensors(home, all)), { count, temp, hot, cold } = insideNow(home, all)
    if (temp !== null) main = t(hot ? 'mean' : 'climate', { v: deg(temp) })
    else if (count) main = t('silent')
    if (hot && cold) more = t('range', { a: `${place(hot.d)} ${deg(hot.v)}`, b: `${place(cold.d)} ${deg(cold.v)}` })
  } else if (mode === 'energy') {
    // Those that do not answer are asked for as well: without them nobody knows what the house takes.
    const { house, sun, grid, mute } = powerNow(all)
    const top = most(list.filter((d) => !['meter', 'solar', 'battery'].includes(d.kind) && (powerOf(d) ?? 0) >= 1), (d) => powerOf(d)!)
    if (house !== null) main = t('energy', { v: w(house) })
    else if (sun !== null) main = t('made', { v: w(sun) })
    else if (list.some(measuresPower)) main = t((grid === null || mute) && !all.some((d) => d.kind === 'meter' && powerCap(d) && powerOf(d) === null) ? 'counted' : 'silent')
    if (top) more = t('top', { a: `${top.name} ${w(powerOf(top)!)}` })
  } else {
    const guards = all.filter((d) => GUARDS.includes(d.kind)), cameras = list.filter((d) => d.kind === 'camera' || isCamera(d)).length
    const alarm = list.find(isAlarm), moves = list.find(isSeeing), open = guards.filter((d) => d.online && isOpen(d)), mute = guards.filter((d) => !known(d)).length
    bad = !!alarm
    if (guards.length || alarm) main = alarm ? t('alarm', { a: where(alarm) }) : open.length ? t('open', { n: open.length }) : mute ? t('mute', { n: mute }) : moves ? t('moves', { a: where(moves) }) : t('calm')
    if (cameras) main ? (more = t('cameras', { n: cameras })) : (main = t('cameras', { n: cameras }))
  }

  // A sensor that is there but does not answer is not a missing one.
  if (main === null && mode !== 'climate' && all.some((d) => !d.online && (MODE_KINDS[mode].includes(d.kind) || (mode === 'security' && isCamera(d))))) main = t('silent')
  return { main, more, bad }
}

/** The weather beside the warmth of the rooms, or the way to get it. */
function OutsideNote({ onPlace }: { onPlace?: () => void }) {
  const now = useWeather(), set = useStore((s) => !!(s.settings?.location && s.settings.forecast)), sky = now?.condition
  if (now?.temp == null) return <div className="mode-note"><MapPin size={18} aria-hidden /><span><b>{t('outside')}</b><small>{t(set ? 'later' : 'noPlace')}</small></span>{!set && onPlace && <Button tone="primary" onClick={onPlace}>{t('setPlace')}</Button>}</div>
  const Icon = sky ? conditionIcon(sky, now.strength, now.night) : CloudSun
  return <a className="mode-note" {...link('/climate')}><Icon size={18} aria-hidden /><span><b className="num">{t('outside')} {number(now.temp)}°</b>{sky && <small>{optionText(sky)}</small>}</span><ChevronRight size={18} aria-hidden /></a>
}

/** Says in one line what the colours and marks of a mode mean right now, or what is missing for there to be any. */
export function ModeNote(p: { mode: Mode; onAdd?: () => void }) {
  return p.mode === 'climate' ? <div className="mode-notes"><OutsideNote onPlace={p.onAdd && (() => go('/climate'))} /><Note {...p} /></div> : <Note {...p} />
}

function Note({ mode, onAdd }: { mode: Mode; onAdd?: () => void }) {
  const { devices, home } = useStore()
  const { main, more, bad } = modeFacts(mode, home, Object.values(devices))
  const Icon = bad ? TriangleAlert : { climate: Thermometer, energy: Zap, security: ShieldCheck }[mode]
  if (main === null) return <div className="mode-note"><Icon size={18} aria-hidden /><span><b>{t(`no_${mode}`)}</b><small>{t(`why_${mode}`)}</small></span>{onAdd && <Button tone="primary" icon={<Plus size={18} />} onClick={onAdd}>{t('add')}</Button>}</div>
  return <a className="mode-note" data-bad={bad || undefined} {...link('/' + mode)}><Icon size={18} aria-hidden /><span><b className="num">{main}</b>{more && <small>{more}</small>}</span><ChevronRight size={18} aria-hidden /></a>
}
