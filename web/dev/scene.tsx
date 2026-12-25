// Harness for the 3D scene: the sample home with made-up device states. Drive it from the console or the URL:
//   scene.set({ mode: 'energy', levelId: 'l0' })   scene.device('d-p-lamp', { on: false })   scene.log
//   ?levelId=l0&mode=climate&alt=-20&az=250&dark=1&exploded=1&placing=camera&editing=1&still=1
import { useState } from 'react'
import { createRoot } from 'react-dom/client'
import '../src/styles.css'
import { setLang } from '../src/i18n'
import { sampleHome } from '../src/lib/sample'
import type { Device, DeviceKind, Home, Id } from '../src/lib/types'
import type { HouseSceneProps } from '../src/scene/api'
import HouseScene from '../src/scene/HouseScene'

const q = new URLSearchParams(location.search)
setLang(q.get('lang') === 'en' ? 'en' : 'ru')
const home0 = sampleHome('ru')
const STATE: Partial<Record<DeviceKind, Device['state']>> = {
  weather: { temperature: -3.5 }, climate_sensor: { temperature: 21.4 }, thermostat: { temperature: 23.8, target_temperature: 21.5 },
  camera: { motion: false }, plug: { on: true, power: 86 }, light: { on: true, brightness: 80, color_temp: 2700, power: 7.2 },
  motion: { motion: true }, contact: { contact: false }, leak: { leak: false }, meter: { power: -420 }, solar: { power: 2350 },
  battery: { power: 900, soc: 64 }, ev_charger: { on: true, power: 0 },
}
const devices0: Record<Id, Device> = {}
// One placement stays unbound, one device is offline, so every look is on screen.
for (const level of home0.levels)
  for (const p of level.placements) {
    if (p.id === 'p-plug-office') continue
    p.deviceId = 'd-' + p.id
    devices0[p.deviceId] = { id: p.deviceId, name: p.id, kind: p.kind, adapter: 'demo', online: p.id !== 'p-plug-tv', lastSeen: null, capabilities: [], state: { ...STATE[p.kind] } }
  }
devices0['d-p-climate-bed']!.state.temperature = 18.2
devices0['d-p-hall-light']!.state.on = false
devices0['d-p-plug-kitchen']!.state.power = 1840
devices0['d-p-window']!.state.contact = true

type View = Omit<HouseSceneProps, 'home' | 'devices' | 'onSelect' | 'onPlace' | 'onMoveItem' | 'onMovePlacement'>
const api = { log: [] as unknown[][], set: (_: Partial<View>) => {}, device: (_id: Id, _state: Device['state'], _online?: boolean) => {}, home: home0 }
Object.assign(window, { scene: api })
if (q.has('dark')) document.documentElement.dataset.theme = 'dark'
if (q.has('still')) window.matchMedia = ((query: string) => ({ matches: query.includes('reduce'), addEventListener() {}, removeEventListener() {} })) as never

function App() {
  const [home, setHome] = useState<Home>(home0)
  const [devices, setDevices] = useState(devices0)
  const [view, setView] = useState<View>({
    mode: (q.get('mode') as View['mode']) ?? 'normal', levelId: q.get('levelId'), exploded: q.has('exploded'),
    sun: { azimuth: +(q.get('az') ?? 130), altitude: +(q.get('alt') ?? 42) }, dark: q.has('dark'), selected: null,
    editing: q.has('editing'), placing: q.get('placing') as DeviceKind | null,
    inset: { top: +(q.get('top') ?? 0), right: +(q.get('right') ?? 0), bottom: +(q.get('bottom') ?? 0), left: +(q.get('left') ?? 0) },
  })
  api.set = (v) => setView((old) => ({ ...old, ...v }))
  api.device = (id, state, online = true) => setDevices((old) => ({ ...old, [id]: { ...old[id]!, online, state: { ...old[id]!.state, ...state } } }))
  api.home = home
  const note = (...a: unknown[]) => api.log.push(a)
  const patch = (levelId: Id, f: (l: Home['levels'][number]) => Partial<Home['levels'][number]>) =>
    setHome((h) => ({ ...h, levels: h.levels.map((l) => (l.id === levelId ? { ...l, ...f(l) } : l)) }))
  return (
    <HouseScene
      home={home} devices={devices} {...view}
      onSelect={(selected) => (note('select', selected), setView((v) => ({ ...v, selected })))}
      onPlace={(levelId, anchor) => {
        note('place', levelId, anchor)
        patch(levelId, (l) => ({ placements: [...l.placements, { id: 'new' + l.placements.length, deviceId: null, kind: view.placing!, rot: 0, anchor }] }))
      }}
      onMoveItem={(levelId, id, to) => (note('moveItem', levelId, id, to), patch(levelId, (l) => ({ items: l.items.map((i) => (i.id === id ? { ...i, ...to } : i)) })))}
      onMovePlacement={(levelId, id, anchor) => (note('movePlacement', levelId, id, anchor), patch(levelId, (l) => ({ placements: l.placements.map((p) => (p.id === id ? { ...p, anchor } : p)) })))}
    />
  )
}
createRoot(document.getElementById('root')!).render(<App />)
