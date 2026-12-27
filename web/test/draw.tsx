// Hands and eyes for the plan editor and the 3D house: real pointers and fingers, and what is in the scene.
import { _roots, type RootState } from '@react-three/fiber'
import { act, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import * as THREE from 'three'
import { cdp } from 'vitest/browser'
import { changeHome, homeSaved, useStore } from '../src/lib/store'
import { sampleHome } from '../src/lib/sample'
import type { Device, Home, Id, Level, Pt } from '../src/lib/types'
import type { HouseSceneProps } from '../src/scene/api'
import HouseScene from '../src/scene/HouseScene'
import { open, until } from './app'

const chrome = () => cdp() as unknown as { send: (method: string, params: object) => Promise<unknown> }
/** The page under test lies in a frame of the page the browser shows. */
const outer = (p: Pt): Pt => { const f = window.frameElement!.getBoundingClientRect(), k = f.width / innerWidth; return { x: f.left + p.x * k, y: f.top + p.y * k } }
const mouse = (type: string, p: Pt, more = {}) => chrome().send('Input.dispatchMouseEvent', { type, ...outer(p), button: 'left', buttons: 1, clickCount: 1, ...more })
const between = (a: Pt, b: Pt, k: number): Pt => ({ x: a.x + (b.x - a.x) * k, y: a.y + (b.y - a.y) * k })

export const point = (p: Pt) => mouse('mouseMoved', p, { button: 'none', buttons: 0 })
export async function tap(p: Pt) {
  await point(p)
  await mouse('mousePressed', p)
  await mouse('mouseReleased', p, { buttons: 0 })
}
/** From one place to another with the button held; `middle` is what happens before it is let go. */
export async function drag(a: Pt, b: Pt, { button = 'left', middle }: { button?: 'left' | 'middle'; middle?: () => unknown } = {}) {
  const held = { button, buttons: button === 'left' ? 1 : 4 }
  await point(a)
  await mouse('mousePressed', a, held)
  for (let i = 1; i <= 5; i++) await mouse('mouseMoved', between(a, b, i / 5), held)
  await middle?.()
  await mouse('mouseReleased', b, { button, buttons: 0 })
}
export const wheel = (p: Pt, deltaY: number, more: { deltaX?: number; modifiers?: number } = {}) => mouse('mouseWheel', p, { button: 'none', buttons: 0, deltaX: 0, deltaY, ...more })
/** Fingers, each with its way from where it touches to where it is lifted. */
export async function fingers(...ways: [from: Pt, to: Pt][]) {
  const touch = (type: string, k: number) => chrome().send('Input.dispatchTouchEvent', { type, touchPoints: type === 'touchEnd' ? [] : ways.map(([a, b], id) => ({ ...outer(between(a, b, k)), id })) })
  await touch('touchStart', 0)
  for (let i = 1; i <= 5; i++) await touch('touchMove', i / 5)
  await touch('touchEnd', 1)
}
/** What the system says about its user: `reduce` for less motion, `no-preference` otherwise. */
export const motion = (value: 'reduce' | 'no-preference') => chrome().send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value }] })

// ── The plan editor ──────────────────────────────────────────────────────────

/** Opens the plan editor on this plan. */
export async function edit(home: Home, path = '/editor') {
  changeHome(home)
  await open(path)
  // The plan is fitted to the window once the window is measured.
  await until(() => sheet() && sheet()!.ownerSVGElement!.width.baseVal.value > 0)
  await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))
}
const sheet = () => document.querySelector<SVGGElement>('.pe-canvas > svg > g')
/** Where a place on the plan, in metres, is on the page. */
export const at = (x: number, y: number): Pt => { const p = new DOMPoint(x, y).matrixTransform(sheet()!.getScreenCTM()!); return { x: p.x, y: p.y } }
/** The plan as the app holds it now. */
export const plan = () => useStore.getState().home!
/** The plan as the hub has it: what every other screen is shown. */
export async function onHub(): Promise<Home> {
  if (!(await homeSaved())) throw new Error('the plan was not saved')
  const ws = new WebSocket(`ws://${location.host}/api/ws`)
  const first = await new Promise<MessageEvent>((r) => ws.addEventListener('message', r, { once: true }))
  ws.close()
  return JSON.parse(first.data as string).home.home
}
export const wallsOf = (l: Level) => l.walls.map((w) => [w.a.x, w.a.y, w.b.x, w.b.y].map((n) => Math.round(n * 100) / 100))

// ── The 3D house ─────────────────────────────────────────────────────────────

/** There is a 3D house on the page, and it has been drawn: on a busy machine what is in it comes a while after the canvas. */
export const alive = () => {
  const c = document.querySelector<HTMLCanvasElement>('.mh-scene canvas'), s = c && _roots.get(c)?.store.getState()
  return !!s && s.scene.children.length > 0 && !!s.controls && s.gl.info.render.frame > 1
}
export const scene = (): RootState => {
  const canvas = document.querySelector('.mh-scene canvas') as HTMLCanvasElement, root = _roots.get(canvas)
  if (!root) throw new Error('no 3D house on this page')
  return root.store.getState()
}
/** What is drawn of a thing on the plan and in sight. */
export function drawn(id: Id): THREE.Mesh[] {
  const out: THREE.Mesh[] = []
  scene().scene.traverseVisible((o) => void (o instanceof THREE.Mesh && o.userData.pick?.id === id && out.push(o)))
  return out
}
/** Where a place in the house is on the page. */
export function onPage(p: THREE.Vector3): Pt {
  const { camera, gl } = scene(), r = gl.domElement.getBoundingClientRect(), v = p.clone().project(camera)
  return { x: r.left + ((v.x + 1) / 2) * r.width, y: r.top + ((1 - v.y) / 2) * r.height }
}
/** Where the marker over a device (`p:` and its id) or the name of a room (`r:`) is, once it stands still there. */
export async function markAt(key: string): Promise<Pt> {
  const mark = () => document.querySelector<HTMLElement>(`[data-key="${key}"]`)
  let was = ''
  await until(() => {
    const at = mark()?.style.display === 'none' ? '' : (mark()?.style.transform ?? ''), still = at && at === was && !scene().internal.frames
    was = at
    return still
  }, 20_000)
  const r = mark()!.firstElementChild!.getBoundingClientRect()
  return { x: r.x + r.width / 2, y: r.y + r.height / 2 }
}
/** A marker floats 24 px above the place it stands for, and that is what goes to `to`. */
export const carry = async (key: string, to: Pt, how?: Parameters<typeof drag>[2]) => drag(await markAt(key), { x: to.x, y: to.y - 24 }, how)
export const tapMark = async (key: string) => tap(await markAt(key))
export const mark = (key: string) => document.querySelector<HTMLElement>(`[data-key="${key}"] > div`)
/** The demo house with a virtual device in every place, each saying what `states` gives it. */
export function furnished(states: Record<Id, Device['state']> = {}, plan = sampleHome()) {
  const devices: Record<Id, Device> = {}
  const levels = plan.levels.map((l) => ({ ...l, placements: l.placements.map((p) => {
    const { online = true, ...state } = states[p.id] ?? {}
    devices['d-' + p.id] = { id: 'd-' + p.id, name: p.id, kind: p.kind, adapter: 'demo', online: online === true, lastSeen: null, capabilities: 'co2' in state ? [{ id: 'co2', type: 'number', unit: 'ppm', writable: true }] : [], state }
    return { ...p, deviceId: 'd-' + p.id }
  }) }))
  return { home: { ...plan, levels }, devices }
}
export const middle = (o: THREE.Object3D) => new THREE.Box3().setFromObject(o).getCenter(new THREE.Vector3())
/** Waits until no picture is due any more: everything has arrived where it goes. A picture moves it by 0.05 s at most, however long it took to draw. */
export async function rest(ms = 60_000) {
  await until(alive, ms)
  const end = Date.now() + ms
  for (let calm = 0; calm < 3; await new Promise((r) => setTimeout(r, 100))) {
    calm = scene().internal.frames ? 0 : calm + 1
    if (Date.now() > end) throw new Error('the house does not come to rest')
  }
}

let root: Root | null = null
type Given = Partial<HouseSceneProps> & { home: Home }
let give: (props: Partial<HouseSceneProps>) => void
function Host(first: Given) {
  const [props, set] = useState<Given>(first)
  give = (more) => set((p) => ({ ...p, ...more }))
  const nothing = () => {}
  return (
    <div style={{ width: 900, height: 600, position: 'relative' }}>
      <HouseScene devices={{}} mode="normal" levelId={null} exploded={false} sun={{ azimuth: 160, altitude: 40 }} dark={false} selected={null} editing={false} placing={null} inset={{ top: 0, right: 0, bottom: 0, left: 0 }} onSelect={nothing} onPlace={nothing} onMoveItem={nothing} onMovePlacement={nothing} {...props} />
    </div>
  )
}
/** The house by itself, without a page round it. `show` changes what it is given. */
export async function house(props: Given) {
  root?.unmount()
  document.getElementById('root')?.remove()
  const at = document.body.appendChild(document.createElement('div'))
  at.id = 'root'
  root = createRoot(at)
  root.render(<Host {...props} />)
  await until(alive)
}
export async function show(props: Partial<HouseSceneProps>) {
  const react = globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }, before = react.IS_REACT_ACT_ENVIRONMENT
  react.IS_REACT_ACT_ENVIRONMENT = true
  try { await act(async () => give(props)) } finally { react.IS_REACT_ACT_ENVIRONMENT = before }
}
