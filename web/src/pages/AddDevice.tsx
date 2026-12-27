import { ArrowLeft, Bluetooth, Boxes, CircleDashed, Cloud, House, MapPin, Plus, Puzzle, Radio, Replace, Router, Sparkles, Wifi } from 'lucide-react'
import { AnimatePresence, motion } from 'motion/react'
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { getLang, pick, strings } from '../i18n'
import { localize } from '../i18n/server'
import { addDevice, ApiError, replaceDevice } from '../lib/api'
import { DEVICE_KINDS, FITS, kindOf, type Spot } from '../lib/catalog'
import { KindIcon } from '../lib/device-ui'
import { capInline, matches } from '../lib/format'
import { withdraw } from '../lib/demo'
import { findBrands, useMakers, type Maker, type Way } from '../lib/makers'
import { usePlugins } from '../lib/plugins'
import { go } from '../lib/router'
import { attempt, search, toast, useStore } from '../lib/store'
import type { Candidate, Device, DeviceKind, Need, Transport } from '../lib/types'
import { Button, IconButton, MANY, Panel, SearchField, TextField, spring } from '../ui'
import { Connect, MakerStep, Tips } from './makers'

const t = strings({
  en: {
    instead: 'In place of “{name}”', replace: 'Replace', replaced: '{name}: the new device is connected', keeps: 'The name, the place, the automations and the history stay.', keepsNot: 'The name, the place and the automations stay. The history of the virtual device was made up and will be deleted.', lacks: 'The new device does not report yet: {list}. The charts will not show it, and automations that wait for it will not run.',
    addedLater: '{name} is connected and waits under Devices', kind: 'What is it?', find: 'Search types', roof: 'For the roof', ground: 'For the yard', fence: 'For the fence', facade: 'For the outer wall', wall: 'For the wall', floor: 'For the room', rest: 'Everything else', yardLight: 'Outdoor light', nothing: 'No such type. Choose “Other device”: its readings are shown whatever they are.', how: 'How does it connect?', back: 'Back', move: 'Another place', later: 'Connect later',
    brand: 'Find a brand: Bosch, LG, Hue…', noBrand: 'This brand is not on the list. If the box shows the Matter logo, choose Matter; otherwise try the home network or Home Assistant.', needsPlugin: 'There is a plugin for {name}. Install it in the settings first.', closed: 'No way to connect {name} was found: the maker publishes none. A smart plug that measures power shows when it runs and when it is done.', internet: 'Internet', internetText: 'Accounts of Bosch, LG, Samsung and others', which: 'Whose account?', byHand: 'Enter the address', another: 'Another account',
    network: 'Home network', networkText: 'Wi-Fi or cable: cameras, lamps, TVs, inverters', mqtt: 'Zigbee, Z-Wave, MQTT', mqttText: 'Through Zigbee2MQTT, Z-Wave JS UI, ESPHome, Tasmota', bluetooth: 'Bluetooth', bluetoothText: 'Sensors near the hub: BTHome, Ruuvi, SwitchBot, Airthings, Govee', homeassistant: 'Home Assistant', homeassistantText: 'Anything your Home Assistant already knows, Matter included', demo: 'Virtual device', demoText: 'To try things out without hardware', plugin: 'Plugin',
    searching: 'Searching…', found: 'Found', none: 'Nothing found', noneText: 'Check that the device is switched on and in pairing mode, then search again.', again: 'Search again', settings: 'Open settings', added: 'Already added', all: 'Show other types too', connect: 'Connect', name: 'Name on the hub', optional: 'optional', gives: 'Provides',
  },
  ru: {
    instead: 'Вместо «{name}»', replace: 'Заменить', replaced: '«{name}»: новое устройство подключено', keeps: 'Название, место, сценарии и история останутся.', keepsNot: 'Название, место и сценарии останутся. История виртуального устройства придумана и будет стёрта.', lacks: 'Новое устройство пока не сообщает: {list}. На графиках этого не будет, а сценарии с такими показаниями не сработают.',
    addedLater: '«{name}»: подключено, ждёт в разделе «Устройства»', kind: 'Что это за устройство?', find: 'Поиск типа', roof: 'На крышу', ground: 'Во двор', fence: 'На забор', facade: 'На наружную стену', wall: 'На стену', floor: 'В комнату', rest: 'Всё остальное', yardLight: 'Уличный свет', nothing: 'Такого типа нет. Выберите «Другое устройство»: его показания появятся, какими бы они ни были.', how: 'Как оно подключается?', back: 'Назад', move: 'Другое место', later: 'Подключить позже',
    brand: 'Найти марку: Bosch, LG, Hue…', noBrand: 'Этой марки в списке нет. Если на коробке есть знак Matter, выберите Matter; иначе попробуйте домашнюю сеть или Home Assistant.', needsPlugin: 'Для {name} есть плагин. Сначала установите его в настройках.', closed: 'Способа подключить {name} не нашлось: производитель его не публикует. Умная розетка с измерением мощности покажет, что прибор работает и что он закончил.', internet: 'Интернет', internetText: 'Аккаунты Bosch, LG, Samsung и других', which: 'Чей аккаунт?', byHand: 'Ввести адрес', another: 'Другой аккаунт',
    network: 'Домашняя сеть', networkText: 'Wi-Fi или кабель: камеры, лампы, телевизоры, инверторы', mqtt: 'Zigbee, Z-Wave, MQTT', mqttText: 'Через Zigbee2MQTT, Z-Wave JS UI, ESPHome, Tasmota', bluetooth: 'Bluetooth', bluetoothText: 'Датчики рядом с хабом: BTHome, Ruuvi, SwitchBot, Airthings, Govee', homeassistant: 'Home Assistant', homeassistantText: 'Всё, что уже есть в вашем Home Assistant, включая Matter', demo: 'Виртуальное устройство', demoText: 'Чтобы попробовать без оборудования', plugin: 'Плагин',
    searching: 'Ищем…', found: 'Найдено', none: 'Ничего не найдено', noneText: 'Проверьте, что устройство включено и находится в режиме сопряжения, и повторите поиск.', again: 'Искать снова', settings: 'Открыть настройки', added: 'Уже добавлено', all: 'Показать и другие типы', connect: 'Подключить', name: 'Название на хабе', optional: 'необязательно', gives: 'Передаёт',
  },
})

type Step = 'kind' | 'how' | 'maker' | 'connect' | 'search' | 'pair'

export function AddDevice({ kind, place, spot = 'floor', replaces, onMove, onKind, onLater, onDone, onClose }: { kind: DeviceKind; /** Where the dot is, in words. */ place?: string; spot?: Spot; /** The device whose place the new one takes. */ replaces?: Device; onMove?: () => void; onKind?: (k: DeviceKind) => void; onLater?: () => void; onDone: (d: Device) => void; onClose: () => void }) {
  const [makers, reload] = useMakers()
  // What was gone through to get here, so that “Back” leads the way one came.
  const [trail, setTrail] = useState<Step[]>(kind === 'other' && onKind ? ['kind'] : onMove ? ['kind', 'how'] : ['how'])
  const [way, setWay] = useState<Way>('network')
  const [at, setAt] = useState<{ host?: string; name?: string }>({})
  const [candidate, setCandidate] = useState<Candidate | null>(null)
  /** Just connected: a single device behind it needs no choosing. */
  const [fresh, setFresh] = useState(false)
  const step = trail.at(-1)!, maker = makers.find((m) => m.id === way)
  const next = (s: Step) => setTrail([...trail, s])
  /** Where was searched before one of the things found led to its maker. */
  const [before, setBefore] = useState<Way>('network')
  const back = trail.length > 1 ? () => (step === 'connect' && setWay(before), setTrail(trail.slice(0, -1))) : null
  const connect = (id: Way, host?: string, name?: string) => (setBefore(way), setWay(id), setAt({ host, name }), next('connect'))
  const choose = (id: Way) => {
    const m = makers.find((x) => x.id === id)
    if (m?.cloud && !m.links.length) return connect(id)
    setWay(id), setFresh(false), next(id === 'internet' ? 'maker' : 'search')
  }
  const title = { kind: t('kind'), how: t('how'), maker: t('which'), connect: maker?.name ?? '', search: t('searching'), pair: candidate ? localize(candidate.name) : '' }[step]
  const done = useStore((s) => s.discovery?.done)
  return (
    <Panel tall onClose={onClose} title={<span className="device-title">{back && <IconButton label={t('back')} onClick={back} onPointerDown={(e) => e.stopPropagation()}><ArrowLeft size={20} /></IconButton>}<span>{step === 'search' && done ? t('found') : title}</span></span>}>
      <AnimatePresence mode="wait" initial={false}>
        <motion.div key={step} className="stack" initial={{ opacity: 0, x: 16 }} animate={{ opacity: 1, x: 0 }} exit={{ opacity: 0, x: -16 }} transition={{ duration: 0.14 }}>
          {step !== 'pair' && <div className="place-row">{replaces ? <Replace size={18} aria-hidden /> : <MapPin size={18} aria-hidden />}<span>{replaces ? t('instead', { name: replaces.name }) : place}</span>{onMove && <Button tone="quiet" onClick={onMove}>{t('move')}</Button>}</div>}
          {step === 'kind' && <KindStep spot={spot} onPick={(k) => (onKind?.(k), next('how'))} />}
          {step === 'how' && <HowStep makers={makers} real={!!replaces && replaces.adapter !== 'demo'} onPick={choose} />}
          {step === 'maker' && <MakerStep makers={makers.filter((m) => m.cloud)} onPick={choose} />}
          {step === 'connect' && maker && <Connect maker={maker} {...at} onDone={() => (reload(), setFresh(true), /* What an earlier search has found is not behind this account. */ useStore.setState({ discovery: null }), setTrail([...trail.filter((s) => s !== 'connect' && s !== 'search'), 'search']))} />}
          {step === 'search' && <SearchStep transport={way as Transport} kind={kind} maker={maker} only={fresh} onAccount={() => connect(way)} onPick={(c) => (isAddress(c) ? connect(c.adapter, c.detail, c.name) : (setCandidate(c), setFresh(false), next('pair')))} />}
          {step === 'pair' && candidate && <PairStep candidate={candidate} kind={kind} replaces={replaces} onDone={onDone} />}
          {onLater && step !== 'kind' && step !== 'pair' && <Button tone="quiet" onClick={onLater}>{t('later')}</Button>}
        </motion.div>
      </AnimatePresence>
    </Panel>
  )
}

/** Matches from the start of any word, in either language. */
export function matchKinds(query: string): DeviceKind[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean)
  const has = (text: string) => words.every((w) => ` ${text}`.toLowerCase().includes(' ' + w))
  const named = (k: DeviceKind) => has(`${DEVICE_KINDS[k].en} ${DEVICE_KINDS[k].ru}`)
  // What is called that goes before what is only related to it.
  return (Object.keys(DEVICE_KINDS) as DeviceKind[]).filter((k) => named(k) || has(`${DEVICE_KINDS[k].en} ${DEVICE_KINDS[k].ru} ${DEVICE_KINDS[k].search}`)).sort((a, b) => Number(named(b)) - Number(named(a)))
}

function KindStep({ spot, onPick }: { spot: Spot; onPick: (k: DeviceKind) => void }) {
  const [q, setQ] = useState('')
  const found = matchKinds(q), first = FITS[spot].filter((k) => found.includes(k)), rest = found.filter((k) => !first.includes(k)), list = [...first, ...rest]
  const kinds = (some: DeviceKind[]) => <ul className="pick-list">{some.map((k) => <motion.li layout="position" key={k}><button type="button" onClick={() => onPick(k)}><KindIcon kind={k} /><b>{k === 'light' && ['ground', 'fence', 'facade'].includes(spot) ? t('yardLight') : pick(DEVICE_KINDS[k])}</b></button></motion.li>)}</ul>
  return (
    <>
      <SearchField auto label={t('find')} value={q} onChange={setQ} onEnter={() => list[0] && onPick(list[0])} />
      {first.length > 0 && <section><h3 className="pick-list-title">{t(spot)}</h3>{kinds(first)}</section>}
      {rest.length > 0 && <section>{first.length > 0 && <h3 className="pick-list-title">{t('rest')}</h3>}{kinds(rest)}</section>}
      {!list.length && <p className="hint">{t('nothing')}</p>}
    </>
  )
}

function HowStep({ makers, real, onPick }: { makers: Maker[]; /** Nothing virtual will do. */ real: boolean; onPick: (w: Way) => void }) {
  const [q, setQ] = useState('')
  const plugins = usePlugins().filter((p) => p.status === 'running')
  const options: [Way, ReactNode, string, string][] = [
    ['network', <Wifi size={20} />, t('network'), t('networkText')], ['internet', <Cloud size={20} />, t('internet'), t('internetText')], ['mqtt', <Radio size={20} />, t('mqtt'), t('mqttText')], ['bluetooth', <Bluetooth size={20} />, t('bluetooth'), t('bluetoothText')],
    ['homeassistant', <House size={20} />, t('homeassistant'), t('homeassistantText')],
    ...plugins.map((p): [Way, ReactNode, string, string] => [`plugin:${p.id}`, <Puzzle size={20} />, p.name, p.description ?? t('plugin')]),
    ...(real ? [] : [['demo', <Sparkles size={20} />, t('demo'), t('demoText')] as [Way, ReactNode, string, string]]),
  ]
  const known = findBrands(q, makers)
  // A plugin has to be installed first.
  const brands = known.flatMap(([name, ...ways]) => ways.filter((way) => !way.startsWith('plugin:') || options.some(([id]) => id === way)).map((way): [Way, ReactNode, string, string] => {
    const m = makers.find((x) => x.id === way), o = options.find(([id]) => id === way)
    return [way, m ? (m.cloud ? <Cloud size={20} /> : <Router size={20} />) : o?.[1], name, m ? `${m.name === name ? '' : `${m.name} · `}${t(m.cloud ? 'internet' : 'network').toLowerCase()}` : (o?.[2] ?? way)]
  }))
  const list = q.trim() ? brands : options
  return (
    <>
      <SearchField label={t('brand')} value={q} onChange={setQ} onEnter={() => brands[0] && onPick(brands[0][0])} />
      {list.length ? <ul className="pick-list tall">{list.map(([id, icon, name, text]) => <li key={name + id}><button type="button" onClick={() => onPick(id)}>{icon}<span className="two-line"><b>{name}</b><small>{text}</small></span></button></li>)}</ul> : <p className="hint" role="status">{known[0] ? t(known[0].length > 1 ? 'needsPlugin' : 'closed', { name: known[0][0] }) : t('noBrand')}</p>}
    </>
  )
}

/** “Add by address” entries: always offered, never discovered, so real finds go first. */
const isManual = (c: Candidate) => c.key.endsWith(':manual')
/** What it calls itself. */
const listed = (c: Candidate) => (c.adapter === 'demo' ? pick(kindOf(c.kind)) : localize(c.name))
/** The name it begins with here; “Add by address” is no name for a device. */
const called = (c: Candidate) => (isManual(c) ? pick(kindOf(c.kind)) : listed(c))
/** Something answers there, but it has to be connected before its devices can be seen. */
const isAddress = (c: Candidate) => c.key.startsWith(c.adapter + ':host:')

function SearchStep({ transport, kind, maker, only, onAccount, onPick }: { transport: Transport; kind: DeviceKind; /** The search is among the devices of one maker. */ maker?: Maker; /** A single device is picked at once. */ only: boolean; onAccount: () => void; onPick: (c: Candidate) => void }) {
  const d = useStore((s) => s.discovery)
  const devices = useStore((s) => s.devices)
  const [all, setAll] = useState(kind === 'other')
  const taken = (c: Candidate) => !!c.deviceId && !!devices[c.deviceId]
  const run = () => void search(transport, transport === 'demo' && kind !== 'other' ? kind : undefined)
  useEffect(run, [transport])
  // What can be picked goes first: new finds, then “by hand”, then what is on the hub already.
  const found = [...(d?.found ?? [])].sort((a, b) => Number(taken(a)) - Number(taken(b)) || Number(isManual(a)) - Number(isManual(b)) || Number(b.kind === kind) - Number(a.kind === kind))
  // Manual entries carry the kind they are for; a device of an unclear kind is never hidden.
  const fits = found.filter((c) => c.kind === kind || c.kind === 'other')
  const [q, setQ] = useState('')
  const shown = all || (!fits.length && d?.done) ? found : fits
  const single = only && d?.done && fits.length === 1 && shown.length === 1 && !fits[0]!.deviceId && !isAddress(fits[0]!) && !isManual(fits[0]!) ? fits[0]! : null
  useEffect(() => { if (single) onPick(single) }, [single])
  const list = shown.filter((c) => matches(q, `${listed(c)} ${c.model ?? ''} ${c.detail ?? ''} ${pick(kindOf(c.kind))}`))
  return (
    <>
      {!d?.done && <div className="radar" aria-hidden><i /><i /><i /><Boxes size={26} /></div>}
      {(shown.length > MANY || q) && <SearchField value={q} onChange={setQ} />}
      <ul className="pick-list tall" aria-live="polite">
        <AnimatePresence initial={false}>
          {list.map((c) => (
            <motion.li key={c.key} layout initial={{ opacity: 0, y: 10 }} animate={{ opacity: 1, y: 0 }} transition={spring}>
              <button type="button" disabled={taken(c)} onClick={() => onPick(c)}><KindIcon kind={c.kind} /><span className="two-line"><b>{listed(c)}</b><small>{taken(c) ? t('added') : [...new Set([c.model && localize(c.model), c.detail])].filter(Boolean).join(' · ')}</small></span></button>
            </motion.li>
          ))}
        </AnimatePresence>
      </ul>
      {!all && fits.length > 0 && fits.length < found.length && <Button tone="quiet" onClick={() => setAll(true)}>{t('all')}</Button>}
      {d?.done && (
        <>
          {!found.length && !d.errors.length && <div className="empty"><CircleDashed size={28} /><h3>{t('none')}</h3><p>{t('noneText')}</p></div>}
          {transport === 'bluetooth' && <Tips of="bluetooth" />}
          {d.errors.map((e) => <p key={e} className="notice">{localize(e)}</p>)}
          <div className="actions">{d.errors.length > 0 && <Button onClick={() => go('/settings/connections')}>{t('settings')}</Button>}<Button onClick={run}>{t('again')}</Button>{maker && <Button icon={<Plus size={18} />} onClick={onAccount}>{t(maker.cloud ? 'another' : 'byHand')}</Button>}</div>
        </>
      )}
    </>
  )
}

/** What the fields hold before anyone types. */
export const started = (needs: Need[] = []) => Object.fromEntries(needs.map((n) => [n.id, n.value ?? '']))
/** The questions a connection needs answered: when a device is added, and again when its address or password changes. */
export function NeedFields({ needs, answers, onChange }: { needs: Need[]; answers: Record<string, string>; onChange: (a: Record<string, string>) => void }) {
  return needs.map((n) => <TextField key={n.id} label={n.optional ? `${localize(n.label)} (${t('optional')})` : localize(n.label)} type={n.secret ? 'password' : 'text'} required={!n.optional} autoComplete={n.secret ? 'new-password' : 'off'} autoCapitalize="none" spellCheck={false} value={answers[n.id] ?? ''} onChange={(v) => onChange({ ...answers, [n.id]: v })} />)
}

/** What a device reports now and the one that takes its place does not. Some tell what they can only once they are connected. */
export const lacks = (old: Pick<Device, 'capabilities'>, c: Pick<Candidate, 'capabilities'>) => (c.capabilities.length ? old.capabilities.filter((x) => !c.capabilities.some((y) => y.id === x.id)) : [])

function PairStep({ candidate: c, kind, replaces, onDone }: { candidate: Candidate; kind: DeviceKind; replaces?: Device; onDone: (d: Device) => void }) {
  const session = useStore((s) => s.discovery?.session ?? '')
  const [name, setName] = useState(called(c))
  const [answers, setAnswers] = useState(() => started(c.needs))
  const [busy, setBusy] = useState(false)
  const open = useRef(false)
  useEffect(() => { open.current = true; return () => { open.current = false } }, [])
  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setBusy(true)
    // First of all: no show may find a real oven where a virtual one has been, also if this page is closed before the answer comes.
    const real = replaces?.adapter === 'demo' && c.adapter !== 'demo', undo = real ? await attempt(withdraw(replaces.id)) : null
    if (undo === undefined) return setBusy(false)
    const job = replaces ? replaceDevice(replaces.id, { session, key: c.key, answers }) : addDevice({ session, key: c.key, name, kind: kind === 'other' ? undefined : kind, answers })
    // Only when the hub has said no. Without an answer nobody knows which of them is there now.
    const d = await attempt(job.catch(async (e: unknown) => { if (e instanceof ApiError && e.status) await undo?.().catch(() => {}); throw e }))
    setBusy(false)
    if (!d) return
    if (replaces) toast(t('replaced', { name: d.name }))
    // Closed meanwhile: the device is on the hub, but the spot may already belong to another one.
    if (open.current) onDone(d)
    else if (!replaces) toast(t('addedLater', { name: d.name }))
  }
  const lost = replaces ? lacks(replaces, c).map((x) => capInline(x, replaces.kind)).join(', ') : ''
  return (
    <form className="stack" inert={busy} onSubmit={submit} lang={getLang()}>
      {c.capabilities.length > 0 && <p className="hint">{t('gives')}: {c.capabilities.map((x) => capInline(x, c.kind)).join(', ')}</p>}
      {replaces ? <p className="hint">{t(replaces.adapter === 'demo' && c.adapter !== 'demo' ? 'keepsNot' : 'keeps')}</p> : <TextField label={t('name')} value={name} onChange={setName} maxLength={80} required />}
      {lost && <p className="notice">{t('lacks', { list: lost })}</p>}
      <NeedFields needs={c.needs ?? []} answers={answers} onChange={setAnswers} />
      {!!c.needs?.length && (c.adapter === 'camera' || c.adapter === 'bluetooth') && <Tips of={c.adapter} />}
      <Button type="submit" tone="primary" busy={busy}>{t(replaces ? 'replace' : 'connect')}</Button>
    </form>
  )
}
