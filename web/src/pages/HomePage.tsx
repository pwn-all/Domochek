import { ArrowUpRight, Bell, Box, Check, DoorOpen, Fence, House, Layers, Lightbulb, Minimize2, Move3d, PencilRuler, PenLine, Plus, RotateCcw, RotateCw, ShieldCheck, Thermometer, Zap, X } from 'lucide-react'
import { AnimatePresence, motion } from 'motion/react'
import { NextCard, Picture, useDeck, useDepth, type Page } from './deck'
import { useCallback, useEffect, useId, useMemo, useRef, useState, type ReactNode } from 'react'
import { flushSync } from 'react-dom'
import { pick, strings } from '../i18n'
import { DEVICE_KINDS, kindOf } from '../lib/catalog'
import { KindIcon } from '../lib/device-ui'
import { measured, measuresAir, warmth } from '../lib/climate'
import { useChat } from '../lib/chat'
import { deviceWords, locate, number, optionText, titleOf, valueText, watts } from '../lib/format'
import { insightText, useInsights } from '../lib/insights'
import { go, link, useSearch } from '../lib/router'
import { changeHome, toast, useStore } from '../lib/store'
import { powerNow } from '../lib/power'
import { isNight, sunAt } from '../lib/sun'
import { useDark } from '../lib/theme'
import { patchItem } from '../editor/ops'
import type { DeviceKind, Home, Id, Level, Placement } from '../lib/types'
import { conditionIcon, useWeather } from '../lib/weather'
import { turned } from '../lib/face'
import { contoursOf, pointInPolygon } from '../lib/geometry'
import { adaptAnchor, placeName } from '../scene/anchor'
import type { HouseSceneProps, SceneMode, Stacked } from '../scene/api'
import HouseScene from '../scene/HouseScene'
import { lookAt } from '../scene/look'
import { withDevice, withoutDevice } from '../scene/walls'
import { isOutdoors, itemOutdoors, spotOf } from '../scene/yard'
import { Button, IconButton, Panel, PickList, Segmented, spring, useWide } from '../ui'
import { SourceLink } from '../ui/SourceLink'
import { AddDevice } from './AddDevice'
import { DevicePanel, Turn } from './DevicePanel'
import { ModeNote } from './ModeNote'
import { FootageById, smallOf } from './footage'
import { Notices } from './Notices'
import { Avatar } from './people'
import { DeviceWidget, isWide, setLights, useRoom, Widgets } from './Widgets'
import './home.css'

const t = strings({
  en: { yard: 'Fence, gazebo, pond…', hi: 'Hi, ', calm: 'All is well at home', whoHome: 'At home: {names}', open: 'Open the 3D view', shut: 'Back to the cards', next: 'Next: {name}', places: 'House and rooms', notices: 'Notifications', nameRooms: 'Name the rooms on the plan to swipe through them', all: 'Whole house', explode: 'Lift the floors apart', levels: 'Floors', view: 'View', normal: 'House', climate: 'Climate', energy: 'Energy', security: 'Security', add: 'Add a device', arrange: 'Move things', done: 'Done', plan: 'Edit the plan', side: 'Where is it?', out: 'Outside', in: 'Inside', whereOut: 'Tap a wall, the roof or the grounds', whereIn: 'Tap a wall, the floor or furniture', cancel: 'Cancel', nobody: 'Nobody home', atHome: 'At home', outside: 'Outside', power: 'House power', notConnected: 'No device here yet', notConnectedText: 'This spot is waiting for its device.', connect: 'Connect a device', remove: 'Remove the spot', useExisting: 'Or use one that is already added', empty: 'No devices in this room', lightsOff: 'Turn the lights off', lightsOn: 'Turn the lights on', room: 'Room', placed: 'On the plan', taken: 'Somebody else has just changed this place', settings: 'settings', arrangeHint: 'Drag furniture and devices, tap to turn them. Walls are changed in the plan editor.', turnLeft: 'Turn left', turnRight: 'Turn right' },
  ru: { yard: 'Забор, беседка, пруд…', hi: 'Привет, ', calm: 'Дома всё спокойно', whoHome: 'Дома: {names}', open: 'Открыть 3D на весь экран', shut: 'Вернуться к карточкам', next: 'Дальше: {name}', places: 'Дом и комнаты', notices: 'Уведомления', nameRooms: 'Подпишите комнаты, чтобы их листать', all: 'Весь дом', explode: 'Раздвинуть этажи', levels: 'Этажи', view: 'Вид', normal: 'Дом', climate: 'Климат', energy: 'Энергия', security: 'Охрана', add: 'Добавить устройство', arrange: 'Переставить', done: 'Готово', plan: 'Изменить план', side: 'Где оно стоит?', out: 'Снаружи', in: 'Внутри', whereOut: 'Нажмите на стену, крышу или участок', whereIn: 'Нажмите на стену, пол или мебель', cancel: 'Отмена', nobody: 'Никого нет дома', atHome: 'Дома', outside: 'Снаружи', power: 'Дом потребляет', notConnected: 'Устройство ещё не подключено', notConnectedText: 'Это место ждёт своё устройство.', connect: 'Подключить устройство', remove: 'Убрать место', useExisting: 'Или выберите уже добавленное', empty: 'В этой комнате нет устройств', lightsOff: 'Выключить свет', lightsOn: 'Включить свет', room: 'Комната', placed: 'На плане', taken: 'Это место только что изменил кто-то ещё', settings: 'настройки', arrangeHint: 'Перетаскивайте мебель и устройства, нажмите, чтобы повернуть. Стены меняются в редакторе плана.', turnLeft: 'Повернуть влево', turnRight: 'Повернуть вправо' },
})

const patchLevel = (home: Home, id: Id, f: (l: Level) => Level): Home => ({ ...home, levels: home.levels.map((l) => (l.id === id ? f(l) : l)) })
const groundOf = (home: Home | null) => home?.levels.find((l) => l.elevation >= 0) ?? home?.levels[0]
const newId = () => 'p' + Math.random().toString(36).slice(2, 9)

const SHOW_MS = 20_000
/** What cameras have noticed in the last seconds: the photo floats over the camera, a tap opens the visit. */
function useCaught() {
  const seen = useStore((s) => s.seen), [shown, setShown] = useState<number | null>(null), [, tick] = useState(0)
  const fresh = seen.filter((f) => f.photo && Date.now() - f.at < SHOW_MS), ids = fresh.map((f) => f.id).join()
  useEffect(() => {
    if (!ids) return
    const timer = setInterval(() => tick((n) => n + 1), 1000)
    return () => clearInterval(timer)
  }, [ids])
  const photos = useMemo(() => Object.fromEntries([...fresh].reverse().map((f) => [f.deviceId, smallOf(f)])), [ids])
  const open = useCallback((device: Id) => setShown(useStore.getState().seen.find((f) => f.deviceId === device && f.photo)?.id ?? null), [])
  return { photos, open, shown, close: () => setShown(null) }
}

export default function HomePage() {
  const { home, devices, settings, user, people, unread } = useStore()
  const wide = useWide()
  /** The house on the left, widgets on the right. Otherwise the house is a card on top that is swiped from room to room. */
  const split = useWide('(min-width: 960px), (min-width: 700px) and (orientation: landscape)')
  /** A phone on its side: the buttons lie over the picture, or nothing of it would be left. */
  const shallow = useWide('(max-height: 520px)')
  const [mode, setMode] = useState<SceneMode>('normal')
  const [apart, setApart] = useState(false)
  /** Room in the card on small screens; null is the whole house. */
  const [opened, setPage] = useState<Id | null>(null)
  /** `look`: the card was opened by a tap on something in it, and closes again with that. */
  const [full, setFull] = useState<boolean | 'look'>(false)
  /** A device opened from a card that has no place on the plan. */
  const [unplaced, setLoose] = useState<Id | null>(null)
  // Somebody else may remove it while it is open here.
  const loose = unplaced && devices[unplaced] ? unplaced : null
  // `?place=<device>` comes from the device list; without an id the dot is for a new device.
  const read = () => {
    const asked = new URLSearchParams(location.search), id = user?.admin ? asked.get('place') : null, kind = asked.get('kind')
    const at = id && home ? locate(home, id) : undefined
    return { visit: at ? id : asked.get('visit'), placing: id === null || at || (id && !devices[id]) ? null : { deviceId: id || null, kind: kind && kind in DEVICE_KINDS ? (kind as DeviceKind) : 'other' as const }, notices: asked.has('notices') }
  }
  const [wanted] = useState(read)
  // An apartment has no outside worth choosing a place on, so it is opened at once.
  const inside = home?.kind === 'apartment' ? home.levels[0]!.id : null
  const [notices, setNotices] = useState(wanted.notices)
  const [levelId, setLevel] = useState<Id | null>(wanted.placing && (wanted.placing.kind === 'climate_sensor' ? groundOf(home)?.id ?? null : inside))
  const [selected, setSelected] = useState<HouseSceneProps['selected']>(null)
  /** What the camera has gone up to, and the room it stays in until one leaves it: also while something is being added there. */
  const [thing, setThing] = useState<HouseSceneProps['selected']>(null), [stay, setStay] = useState<Id | null>(null)
  const [editing, setEditing] = useState(false)
  const [placing, setPlacing] = useState<{ deviceId: Id | null; kind: DeviceKind } | null>(wanted.placing)
  /** `at` is where the person tapped, before the dot was fitted to a kind; `cut` when that was on a level opened from above. */
  const [begun, setAdding] = useState<{ levelId: Id; placement: Placement; at: Placement['anchor']; cut: boolean; existing: boolean; stacked?: Stacked } | null>(null)
  // Another page may have deleted the floor or the wall meanwhile, or connected something else there: what is being connected then stays without a place.
  const wall = begun?.placement.anchor.type === 'wall' ? begun.placement.anchor.wallId : null
  const adding = begun && home?.levels.some((l) => l.id === begun.levelId && (!wall || l.walls.some((w) => w.id === wall)) && (!begun.existing || l.placements.some((p) => p.id === begun.placement.id && (!p.deviceId || !devices[p.deviceId])))) ? begun : null
  useEffect(() => { if (begun && !adding) setAdding(null), close(), toast(t('taken')) }, [begun, adding])
  const sun = useSun(settings?.location ?? null), night = isNight(sun)
  // Lit windows need the dark around them, so at night the house has it on a light page too.
  const dark = useDark() || night
  const weather = useWeather()
  const insights = useInsights()
  const caught = useCaught()

  const search = useSearch(), shownBefore = useRef(false)
  useEffect(() => {
    // Asked for once more while the house is on the screen: from the chat, or by a message.
    const now = shownBefore.current ? read() : wanted
    if (now.visit) visit(now.visit)
    if (shownBefore.current && now.placing) setAdding(null), setEditing(false), placeNew(now.placing.kind, now.placing.deviceId)
    if (now.notices) setNotices(true)
    shownBefore.current = true
    if (search) go('/', true)
  }, [search])
  const asked = useStore((s) => s.visit)
  useEffect(() => {
    if (!asked || !home) return
    useStore.setState({ visit: null })
    visit(asked)
  }, [asked, !home])
  const back = () => setFull((f) => (f === 'look' ? false : f))
  const close = useCallback(() => (setSelected(null), setLoose(null), setThing(null), back()), [])
  const look = useMemo(() => home && lookAt(home, thing), [home, thing])
  const pages = useMemo(() => home?.levels.flatMap((l) => l.rooms.filter((r) => r.name).map((r) => ({ id: r.id, name: titleOf(home, l, r)!, levelId: l.id, order: l.elevation < 0 ? 99 : l.elevation }))).sort((a, b) => a.order - b.order) ?? [], [home])
  // Somebody else may have deleted the room meanwhile.
  const page = pages.some((p) => p.id === opened) ? opened : null
  const shownRoom = useRoom(page)
  // Choosing a place and moving things need the whole screen.
  const card = !split && !full && !placing && !editing
  // “Switch the light on” is about the room somebody is looking at.
  const lookedAt = selected?.type === 'room' ? selected.id : card ? page : look ? look.room : stay
  useEffect(() => {
    useStore.setState({ here: lookedAt })
    return () => useStore.setState({ here: null })
  }, [lookedAt])
  const sheet = useSheet(selected?.id ?? loose ?? (adding && 'add'))
  const at = pages.findIndex((p) => p.id === page)
  const cards = useMemo<Page[]>(() => [{ id: null, name: home?.name ?? '' }, ...pages.map((p) => { const l = home!.levels.find((l) => l.id === p.levelId)!, floor = contoursOf(l).find((c) => c.id === p.id)?.polygon; return { ...p, floor, items: floor && l.items.filter((i) => i.h > 0.1 && pointInPolygon(i, floor)) } })], [home, pages])
  const deck = useDeck(card, cards, page, setPage), middle = useDepth(deck.x, 0, deck.step)
  if (!home) return null

  const spot = selected?.type === 'placement' ? home.levels.flatMap((l) => l.placements.map((p) => ({ level: l, p }))).find((x) => x.p.id === selected.id) : undefined
  const device = spot?.p.deviceId ? devices[spot.p.deviceId] : undefined
  const room = selected?.type === 'room' ? home.levels.flatMap((l) => l.rooms.map((r) => ({ level: l, r }))).find((x) => x.r.id === selected.id) : undefined
  const panel = !!(adding || spot || room || loose)
  const ground = groundOf(home)!

  const levelOf = (room: Id | null) => (room ? home.levels.find((l) => contoursOf(l).some((c) => c.id === room))?.id : undefined)
  const view = card ? { levelId: pages[at]?.levelId ?? null, focus: page } : look ? { levelId: look.levelId, focus: look.room } : levelOf(stay) ? { levelId: levelOf(stay)!, focus: stay } : { levelId, focus: null }
  /** The room the picture shows now, so that the next step begins there instead of far away. */
  const here = () => { setStay(view.focus); setThing(null); setSelected(null); setLoose(null) }
  const goLevel = (id: Id | null) => {
    setThing(null); setStay(null); setLevel(id)
    // Its room is out of sight now, and “here” must not mean it any more.
    if (id) setSelected((s) => (s?.type === 'room' && !home?.levels.some((l) => l.id === id && l.rooms.some((r) => r.id === s.id)) ? null : s))
  }
  const openDevice = (id: Id) => { const p = locate(home, id), s = p ? { type: 'placement' as const, id: p.placement.id } : null; setLoose(p ? null : id); setSelected(s); setThing(card ? null : s) }
  /** From a message to the place it is about: up close, and in its room once that is closed. */
  function visit(id: Id) {
    const p = locate(home, id), room = p?.room?.id ?? null
    if (!devices[id]) return
    // On a phone the conversation would lie over it. What was said and typed stays.
    useChat.setState({ open: false })
    setNotices(false); setAdding(null); setPlacing(null); setEditing(false); setMode('normal')
    openDevice(id)
    if (!p) return
    setThing({ type: 'placement', id: p.placement.id })
    setStay(room)
    if (split) return
    setPage(pages.some((x) => x.id === room) ? room : null)
    setFull('look')
  }
  const openRoom = (id: Id) => { if (!split) return deck.turnTo(id); setLoose(null); setThing(null); setSelected({ type: 'room', id }); setStay(id) }
  const openHouse = (room = page) => { setLevel(inside); setStay(room); setThing(null); setFull(true) }
  function select(s: HouseSceneProps['selected']) {
    if (adding) return
    // The floor is only what things stand on.
    if (editing) return setSelected(s?.type === 'room' ? null : s)
    // On its card a room is seen from above and stands still; a tap on it goes in.
    if (card && s?.type === 'room') return openHouse(s.id)
    if (!s && (thing || !stay)) return close()
    setLoose(null)
    setSelected(s)
    setThing(s?.type === 'room' ? null : s)
    if (!s || s.type === 'room') setStay(s?.id ?? null)
    if (card && s) setFull('look')
  }

  /** An opened floor hides the yard, so whatever has just been put there is followed out of the house. */
  /** Appliances work inside: the floors come apart, and on a phone the card turns to the room with the most of them. */
  const lookInside = () => {
    if (view.levelId) return
    setThing(null)
    if (!card) return home.levels.length > 1 ? setApart(true) : setLevel(home.levels[0]!.id)
    const busy = (id: Id) => home.levels.flatMap((l) => l.placements).filter((p) => p.roomId === id && devices[p.deviceId ?? '']?.capabilities.some((c) => c.id === 'status')).length
    deck.turnTo(pages.reduce<Id | null>((best, p) => (busy(p.id) > (best ? busy(best) : 0) ? p.id : best), null))
  }
  const lookOutside = (out: boolean) => { if (out && view.levelId && home.kind === 'house') goLevel(null) }
  function place(level: Id, anchor: Placement['anchor'], tapped: Placement['anchor'], stacked?: Stacked) {
    const known = placing?.deviceId ? devices[placing.deviceId] : undefined
    // Another page may have put it somewhere meanwhile.
    if (known && locate(home, known.id)) return setPlacing(null), openDevice(known.id)
    const kind = known?.kind ?? placing?.kind ?? 'other'
    const l = home!.levels.find((l) => l.id === level) ?? ground
    const placement: Placement = { id: newId(), deviceId: known?.id ?? null, kind, rot: 0, anchor, ...(kind === 'camera' && { camera: { fov: 110, range: 8, tiltDeg: 15 } }) }
    setPlacing(null)
    if (!split) setFull((f) => f || 'look')
    lookOutside(isOutdoors(l, placement))
    if (known) {
      changeHome(patchLevel(home!, l.id, (l) => withDevice(l, placement)))
      setSelected({ type: 'placement', id: placement.id })
      setThing({ type: 'placement', id: placement.id })
    } else setAdding({ levelId: l.id, placement, at: tapped, cut: l.id === view.levelId && !view.focus, existing: false, stacked })
  }
  const startPlacing = () => placeNew('other')
  function placeNew(kind: DeviceKind, deviceId: Id | null = null) {
    here()
    setApart(false)
    // A thermometer for the rooms goes into one, so the house opens at once.
    setLevel((card ? null : view.levelId) ?? (kind === 'climate_sensor' ? ground.id : inside))
    setPlacing({ deviceId, kind })
  }
  const removeSpot = (id: Id) => { const home = useStore.getState().home!; changeHome({ ...home, levels: home.levels.map((l) => withoutDevice(l, id)) }) }
  /** What was only "another device" goes where its kind belongs once it is known. */
  const asKind = (a: NonNullable<typeof adding>, kind: Placement['kind']): Placement => {
    const { camera, ...rest } = a.placement, l = home.levels.find((l) => l.id === a.levelId)!
    return { ...rest, kind, anchor: a.stacked?.kind === kind ? a.stacked.at : adaptAnchor(l, a.at, kind, a.cut), ...(kind === 'camera' && { camera: camera ?? { fov: 110, range: 8, tiltDeg: 15 } }) }
  }
  const saved = (levelId: Id, placement: Placement) => ({ levelId, placement, at: placement.anchor, cut: false, existing: true })
  /** The dot on the plan, which another page may have moved meanwhile, or the new one. */
  const settled = (a: NonNullable<typeof adding>, kind: Placement['kind']) => {
    const now = a.existing ? useStore.getState().home?.levels.find((l) => l.id === a.levelId)?.placements.find((p) => p.id === a.placement.id) : undefined, of = now ? saved(a.levelId, now) : a
    return of.placement.kind === kind ? of.placement : asKind(of, kind)
  }
  const savePlacement = (level: Id, p: Placement) => changeHome(patchLevel(useStore.getState().home!, level, (l) => withDevice(l, p)))

  /** Furniture turns by an eighth, panels a little at a time. */
  const turnItem = (way: number) => changeHome({ ...home, levels: home.levels.map((l) => { const i = l.items.find((i) => i.id === selected?.id); return i ? patchItem(l, i.id, { rot: turned(l, i, way * (i.kind === 'solar' ? 15 : 45)) }) : l }) })

  // While a new device is being connected its dot is already part of the picture.
  const shown = adding && !adding.existing ? patchLevel(home, adding.levelId, (l) => withDevice(l, adding.placement)) : home
  // The colours and marks of the other modes are on the floors, so they open the house.
  const exploded = !card && !look && !view.levelId && !placing && (apart || mode !== 'normal')
  const low = mode === 'normal' ? 72 : 128
  const inset = card ? (page ? { top: 44, right: -8, bottom: 36, left: -8 } : { top: 18, right: -12, bottom: 36, left: -12 }) : split ? (shallow ? { top: 84, right: 8, bottom: 48, left: 8 } : { top: 132, right: 24, bottom: low, left: 56 }) : { top: 64, right: wide && panel ? 392 : 0, bottom: !wide && panel ? sheet || 320 : low, left: 34 }
  const present = people.filter((p) => p.home)
  const inRoom = page && card, sky = weather?.condition, SkyIcon = sky && !inRoom ? conditionIcon(sky, weather.strength, weather.night) : Thermometer
  const outdoor = [weather?.temp != null && `${number(weather.temp)}°`, sky && optionText(sky)].filter(Boolean).join(' · ')
  const load = powerNow(Object.values(devices)).house
  const urgent = insights.find((i) => i.level !== 'info')

  const calm = !urgent

  const chips = (
    <div className="glass-chips">
      {(inRoom ? shownRoom?.temp != null : outdoor) && <span className="glass"><SkyIcon size={15} aria-hidden /><b className="num">{inRoom ? `${number(shownRoom!.temp!)}°` : outdoor}</b></span>}
      {(inRoom ? shownRoom?.power != null : load !== null) && <span className="glass"><Zap size={15} fill="currentColor" aria-hidden /><b className="num">{watts(inRoom ? shownRoom!.power! : load!)}</b></span>}
      {weather?.area && !inRoom && <SourceLink />}
    </div>
  )
  const panels = (
    <AnimatePresence>
      {adding ? (
        <AddDevice key={`add ${adding.placement.id}`} kind={adding.placement.kind} place={placeName(home.levels.find((l) => l.id === adding.levelId)!, adding.placement.anchor)} spot={spotOf(home.levels.find((l) => l.id === adding.levelId)!, { ...adding.placement, anchor: adding.at })}
          onMove={adding.existing ? undefined : () => (setAdding(null), placeNew(adding.placement.kind))}
          onKind={(kind) => setAdding({ ...adding, placement: asKind(adding, kind) })}
          onLater={() => { savePlacement(adding.levelId, settled(adding, adding.placement.kind)); setAdding(null); back() }}
          onDone={(d) => {
            // Before the plan changes: a place that is taken otherwise looks like somebody else's doing.
            flushSync(() => setAdding(null))
            savePlacement(adding.levelId, { ...settled(adding, d.kind), deviceId: d.id })
            setSelected({ type: 'placement', id: adding.placement.id })
            if (!card) setThing({ type: 'placement', id: adding.placement.id })
            toast(`${d.name} · ${t('placed').toLowerCase()}`)
          }}
          onClose={() => (setAdding(null), close())} />
      ) : device && spot ? (
        <DevicePanel key={device.id} id={device.id} onClose={close} onUnplace={() => (close(), removeSpot(spot.p.id))} />
      ) : loose ? (
        <DevicePanel key={loose} id={loose} onClose={close} onPlace={() => placeNew(devices[loose]?.kind ?? 'other', loose)} />
      ) : spot ? (
        <Panel key="spot" title={pick(kindOf(spot.p.kind))} onClose={close}>
          <div className="stack">
            <p>{t('notConnectedText')}</p>
            {user?.admin && <Turn p={spot.p} onTurn={(rot) => savePlacement(spot.level.id, { ...spot.p, rot })} />}
            {user?.admin && <Button tone="primary" onClick={() => (setAdding(saved(spot.level.id, spot.p)), setSelected(null))}>{t('connect')}</Button>}
            {user?.admin && <Existing home={home} onPick={(id) => savePlacement(spot.level.id, { ...settled(saved(spot.level.id, spot.p), devices[id]!.kind), deviceId: id })} />}
            {user?.admin && <Button tone="danger" onClick={() => (close(), removeSpot(spot.p.id))}>{t('remove')}</Button>}
          </div>
        </Panel>
      ) : room ? (
        <Panel key={room.r.id} title={room.r.name || t('room')} onClose={close}><RoomCards id={room.r.id} onDevice={openDevice} /></Panel>
      ) : null}
    </AnimatePresence>
  )

  return (
    <div className="home" data-split={split || undefined} data-full={(!split && !card) || undefined} data-near={(!card && (look || view.focus)) ? '' : undefined}>
      <section className="home-view" data-theme={night ? 'dark' : undefined}>
        <header className="home-head">
          <a className="home-me" {...link('/settings')} aria-label={`${user?.name}, ${t('settings')}`}>{[...(user?.name.trim() ?? '')][0]?.toUpperCase()}</a>
          <div>
            <h1>{t('hi')}<b>{user?.name}</b></h1>
            {calm ? <p>{present.length ? t('whoHome', { names: present.map((p) => p.name).join(', ') }) : people.length && people.every((p) => p.home === false) ? t('nobody') : t('calm')}</p>
              : <button type="button" className="home-news" data-level={urgent!.level} onClick={() => (urgent!.deviceId && devices[urgent!.deviceId] ? visit(urgent!.deviceId) : go('/energy'))}>{insightText(urgent!, devices, settings?.currency)}</button>}
          </div>
          {present.length > 0 && split && <span className="avatars" aria-hidden>{present.slice(0, 4).map((p) => <Avatar key={p.id} person={p} size={34} />)}</span>}
          {!split && user?.admin && <IconButton label={t('add')} onClick={startPlacing}><Plus size={22} /></IconButton>}
          <IconButton label={t('notices')} aria-haspopup="dialog" onClick={() => setNotices(true)}><Bell size={20} />{unread > 0 && <i className="badge" />}</IconButton>
        </header>

        <motion.div className="home-cards" data-deck={card ? (cards.length > 1 ? (at === pages.length - 1 ? 'last' : 'some') : 'one') : undefined} {...deck.pan}>
          <motion.div ref={deck.box} className="home-card" data-card={card || undefined} style={card ? { x: deck.x, ...middle } : undefined}>
            <div className="home-scene">
              <HouseScene shoot={deck.shoot} jump={!!deck.cover} home={shown} devices={devices} mode={card ? 'normal' : mode} levelId={view.levelId} focus={view.focus} look={card ? null : look} still={card} exploded={exploded} sun={sun} weather={weather} dark={dark} caught={caught.photos} onCaught={caught.open} selected={adding ? { type: 'placement', id: adding.placement.id } : selected}
                editing={editing} placing={placing && (devices[placing.deviceId ?? '']?.kind ?? placing.kind)} inset={inset}
                onSelect={select} onPlace={place}
                onMoveItem={(l, id, to) => (lookOutside(itemOutdoors(home.levels.find((x) => x.id === l)!, to)), changeHome(patchLevel(home, l, (l) => patchItem(l, id, to))))}
                onMovePlacement={(l, id, anchor) => {
                  const p = home.levels.flatMap((l) => l.placements).find((p) => p.id === id)
                  if (p) lookOutside(isOutdoors(home.levels.find((x) => x.id === l)!, { ...p, roomId: null, anchor })), changeHome({ ...home, levels: home.levels.map((x) => (x.id === l ? withDevice(x, { ...p, anchor }) : withoutDevice(x, id))) })
                }} />
            </div>

            {card ? (
              <>
                {deck.cover && <motion.div key={deck.cover.id ?? ''} className="card-cover" initial={{ opacity: 1 }} animate={{ opacity: 0 }} transition={{ duration: 0.25, delay: 0.38 }}><Picture page={deck.cover} shot={deck.shots.get(deck.cover.id)} /></motion.div>}
                <div className="card-face">
                  {chips}
                  <IconButton className="round-dark" label={t('open')} onClick={() => openHouse()}><ArrowUpRight size={22} /></IconButton>
                  <h2>{pages[at]?.name ?? home.name}</h2>
                  {shownRoom && shownRoom.lights.length > 0 && <IconButton className="round-glass" aria-pressed={shownRoom.lit} label={t(shownRoom.lit ? 'lightsOff' : 'lightsOn')} onClick={() => setLights(shownRoom.lights, !shownRoom.lit)}><Lightbulb size={20} /></IconButton>}
                </div>
              </>
            ) : (
              <>
                <div className="hud hud-top">{!split && chips}{!split && full && !placing && !editing && <IconButton className="round-dark" label={t('shut')} onClick={() => (close(), setFull(false), setMode('normal'))}><Minimize2 size={20} /></IconButton>}</div>
                {split && chips}
                {(wide || !panel) && (
                  <div className="hud hud-left">
                    <Lift label={t('levels')} value={view.levelId} onChange={goLevel} options={[[null, t('all'), <Box size={18} />], ...[...home.levels].reverse().map((l) => [l.id, l.name, levelMark(home, l)] as const)]} />
                    {home.levels.length > 1 && !view.levelId && !placing && mode === 'normal' && <IconButton className="solid" label={t('explode')} aria-pressed={exploded} onClick={() => (setThing(null), setApart(!exploded))}><Layers size={20} /></IconButton>}
                  </div>
                )}
                {mode !== 'normal' && !placing && !editing && (wide || !panel) && <div className="hud hud-note"><ModeNote mode={mode} onAdd={user?.admin ? () => placeNew(mode === 'climate' ? 'climate_sensor' : 'other') : undefined} /></div>}
                <div className="hud hud-bottom">
                  {placing ? (
                    <motion.div className="hint-bar" initial={{ y: 20, opacity: 0 }} animate={{ y: 0, opacity: 1 }} transition={spring}>{home.kind === 'house' && <Segmented label={t('side')} value={view.levelId ? 'in' : 'out'} onChange={(v) => { if ((v === 'in') !== !!view.levelId) goLevel(v === 'in' ? ground.id : null) }} options={[['out', <><House size={18} />{t('out')}</>], ['in', <><DoorOpen size={18} />{t('in')}</>]] as const} />}<span>{t(view.levelId ? 'whereIn' : 'whereOut')}</span>{!view.levelId && !placing.deviceId && home.kind === 'house' && <Button icon={<Fence size={18} />} onClick={() => go('/editor?yard')}>{t('yard')}</Button>}<IconButton label={t('cancel')} onClick={() => setPlacing(null)}><X size={20} /></IconButton></motion.div>
                  ) : editing ? (
                    <motion.div className="hint-bar" initial={{ y: 20, opacity: 0 }} animate={{ y: 0, opacity: 1 }} transition={spring}>{selected?.type === 'item' ? <><IconButton label={t('turnLeft')} onClick={() => turnItem(-1)}><RotateCcw size={20} /></IconButton><IconButton label={t('turnRight')} onClick={() => turnItem(1)}><RotateCw size={20} /></IconButton></> : <span>{t('arrangeHint')}</span>}<Button icon={<PencilRuler size={18} />} onClick={() => go('/editor')}>{t('plan')}</Button><Button tone="primary" icon={<Check size={18} />} onClick={() => setEditing(false)}>{t('done')}</Button></motion.div>
                  ) : (wide || !panel) && (
                    <>
                      <Segmented label={t('view')} value={mode} onChange={(m) => { setMode(m); if (!view.levelId) setThing(null) }} options={([['normal', Box], ['climate', Thermometer], ['energy', Zap], ['security', ShieldCheck]] as const).map(([m, Icon]) => [m, <><Icon size={18} /><span className="wide-only">{t(m)}</span></>, t(m)] as const)} />
                      {user?.admin && <span className="tools"><IconButton className="solid" label={t('arrange')} onClick={() => (here(), setEditing(true))}><Move3d size={20} /></IconButton><IconButton className="solid main" label={t('add')} onClick={startPlacing}><Plus size={22} /></IconButton></span>}
                    </>
                  )}
                </div>
              </>
            )}
          </motion.div>
          {/* The next room looks in from the side, so one sees there is something to swipe to. */}
          {card && ([[deck.left, -1], [deck.right, 1]] as const).map(([p, side]) => p && <NextCard key={side} page={p} side={side} x={deck.x} step={deck.step} shot={deck.shots.get(p.id)} label={t('next', { name: p.name })} onOpen={() => deck.turnTo(p.id)} />)}
        </motion.div>
        {card && (pages.length > 0 ? <RoomPills pages={[{ id: null, name: t('all') }, ...pages]} page={page} onPage={deck.turnTo} />
          : user?.admin && <div className="home-pills"><button type="button" className="hint-pill" onClick={() => go('/editor')}><PenLine size={16} aria-hidden /><span>{t('nameRooms')}</span></button></div>)}
      </section>

      {caught.shown !== null && <FootageById key={caught.shown} id={caught.shown} onClose={caught.close} />}
      {notices && <Notices onClose={() => setNotices(false)} onVisit={visit} />}
      <aside className="home-side">
        <div className="home-side-in" key={(card && page) || ''} inert={split && panel}>{card && page ? <RoomCards id={page} onDevice={openDevice} /> : <Widgets onDevice={openDevice} onRoom={openRoom} onInside={lookInside} onAdd={user?.admin ? startPlacing : undefined} />}</div>
      </aside>
      {/* Always here, over the widgets where these stand beside the house: a tablet that is turned must not lose what is being typed. */}
      {panels}
    </div>
  )
}

function RoomPills({ pages, page, onPage }: { pages: { id: Id | null; name: string }[]; page: Id | null; onPage: (id: Id | null) => void }) {
  const row = useRef<HTMLDivElement>(null)
  useEffect(() => {
    const el = row.current?.querySelector<HTMLElement>('[aria-checked=true]')
    if (el) row.current!.scrollTo({ left: el.offsetLeft - (row.current!.clientWidth - el.offsetWidth) / 2, behavior: 'smooth' })
  }, [page])
  return <div className="home-pills" role="radiogroup" aria-label={t('places')} ref={row}>{pages.map((p) => <button key={p.id ?? ''} type="button" role="radio" aria-checked={p.id === page} onClick={() => onPage(p.id)}>{p.id === page && <motion.i layoutId="room-pill" transition={spring} />}<span>{p.name}</span></button>)}</div>
}

/** Everything that stands in one room, as cards. */
function RoomCards({ id, onDevice }: { id: Id; onDevice: (id: Id) => void }) {
  const r = useRoom(id)
  if (!r) return null
  const facts = r.list.flatMap((d) => ['temperature', 'humidity', 'co2'].flatMap((id) => { const c = d.capabilities.find((c) => c.id === id); return c && d.online && d.state[id] !== undefined && measuresAir(d) && (id === 'temperature' ? warmth(d) : measured(d, id)) ? [valueText(c, d.state[id])] : [] }))
  return (
    <section className="widgets" aria-label={r.room.name}>
      {(facts.length > 0 || r.lights.length > 1) && <header><p className="room-climate num">{[...new Set(facts)].join('  ·  ')}</p>{r.lights.length > 1 && <Button icon={<Lightbulb size={18} />} tone={r.lit ? undefined : 'primary'} onClick={() => setLights(r.lights, !r.lit)}>{t(r.lit ? 'lightsOff' : 'lightsOn')}</Button>}</header>}
      {r.list.length ? <div className="widget-grid">{r.list.map((d) => <div key={d.id} className={`widget-slot ${isWide('device:' + d.id, { [d.id]: d }) ? 'wide' : ''}`}><DeviceWidget id={d.id} onOpen={() => onDevice(d.id)} /></div>)}</div> : <p className="hint">{t('empty')}</p>}
    </section>
  )
}

/** Short mark for the lift buttons: 1, 2 … for floors, letters for the rest. */
function levelMark(home: Home, l: Level) {
  if (l.kind === 'floor') return String(home.levels.filter((x) => x.kind === 'floor').indexOf(l) + 1)
  return l.kind === 'basement' ? '−1' : '▲'
}

/** A column of round choices beside the house. */
function Lift<T extends string | null>({ label, value, options, onChange }: { label: string; value: T; options: (readonly [T, string, ReactNode])[]; onChange: (v: T) => void }) {
  const id = useId()
  return (
    <div className="lift" role="radiogroup" aria-label={label}>
      {options.map(([v, name, mark]) => <button key={v} type="button" role="radio" aria-checked={v === value} aria-label={name} title={name} onClick={() => onChange(v)}>{v === value && <motion.i layoutId={id} transition={spring} />}<span>{mark}</span></button>)}
    </div>
  )
}

function Existing({ home, onPick }: { home: Home; onPick: (id: Id) => void }) {
  const devices = useStore((s) => s.devices)
  const free = Object.values(devices).filter((d) => !locate(home, d.id))
  if (!free.length) return null
  return <section className="stack" style={{ gap: 8 }}><h3>{t('useExisting')}</h3><PickList options={free.map((d) => [d.id, d.name, { icon: <KindIcon kind={d.kind} />, words: deviceWords(d, home) }] as const)} onPick={onPick} /></section>
}

/** How much of the screen the sheet of a phone covers. `key` changes with what is in it. */
function useSheet(key: Id | null) {
  const [height, setHeight] = useState(0)
  useEffect(() => {
    // The one before is still sliding away, ahead of the new one.
    const el = [...document.querySelectorAll<HTMLElement>('.panel.sheet')].at(-1)
    if (!key || !el) return setHeight(0)
    const watch = new ResizeObserver(() => setHeight(Math.min(el.offsetHeight, innerHeight * 0.66)))
    watch.observe(el)
    return () => watch.disconnect()
  }, [key])
  return height
}

function useSun(place: { lat: number; lon: number } | null) {
  const [now, setNow] = useState(Date.now())
  useEffect(() => {
    const i = setInterval(() => setNow(Date.now()), 5 * 60_000)
    return () => clearInterval(i)
  }, [])
  return useMemo(() => sunAt(now, place), [now, place?.lat, place?.lon])
}
