import { createRoot, type Root } from 'react-dom/client'
import { onTestFinished } from 'vitest'
import { commands, page } from 'vitest/browser'
import { App } from '../src/App'
import { ready } from '../src/i18n'
import type { ServerEvent } from '../src/lib/api'
import { addShows, bindDemo } from '../src/lib/demo'
import { sampleHome } from '../src/lib/sample'
import { changeHome, homeSaved, refreshStatus, useStore } from '../src/lib/store'
import '../src/styles.css'
import '../src/lib/theme'

declare module 'vitest/browser' {
  interface BrowserCommands { freshHub: () => Promise<void>; cutHub: () => Promise<void>; wakeHub: () => Promise<void>; wallbox: () => Promise<string>; pluginFile: () => Promise<string> }
}

export const OWNER = { name: 'Anna', password: 'only for this machine' }

const call = async (path: string, body?: object) => {
  const r = await fetch('/api' + path, body && { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) })
  if (!r.ok) throw new Error(`${path}: ${r.status} ${await r.text()}`)
  return r
}
export const until = async (ok: () => unknown, ms = 10_000) => {
  for (const end = Date.now() + ms; !ok(); await new Promise((r) => setTimeout(r, 50))) if (Date.now() > end) throw new Error('waited in vain for ' + ok)
}

/** A hub of its own for this file, with the furnished house and its virtual devices. */
export async function demo() {
  await owned()
  await furnish()
}
/** The first half: a new hub with its owner, and nothing in it. */
export async function owned() {
  await commands.freshHub()
  await call('/setup', OWNER)
  await refreshStatus()
  await until(() => useStore.getState().link === 'live')
}
/** The second half: the house, its devices and their two weeks of history, counted with the prices of this moment. */
export async function furnish() {
  const home = await bindDemo(sampleHome())
  changeHome(home)
  if (!(await homeSaved())) throw new Error('the plan was not saved')
  await addShows(home, 'All alarms', 'All weather', 'All at work', 'Leak stop')
}

let root: Root | null = null
/** Shows the app at this address, as after a click on a link. */
export async function open(path: string) {
  root?.unmount()
  document.getElementById('root')?.remove()
  await ready
  const at = document.body.appendChild(document.createElement('div'))
  at.id = 'root'
  history.replaceState(null, '', path)
  root = createRoot(at)
  root.render(<App />)
}

/** What the hub itself knows at this moment, asked past the app. */
export const hub = () => new Promise<Extract<ServerEvent, { type: 'snapshot' }>>((done, fail) => {
  const ws = new WebSocket(`ws://${location.host}/api/ws`)
  ws.onmessage = (m) => { ws.close(); done(JSON.parse(m.data as string)) }
  ws.onerror = fail
})
/** What the hub knows about the first device of this kind, or the one of this id. */
export const deviceAt = async (kind: string) => (await hub()).devices.find((d) => d.kind === kind || d.id === kind)!
export const button = (name: string | RegExp) => page.getByRole('button', { name, exact: typeof name === 'string' })
/** The window or panel that is open on top. */
export const dialog = () => page.getByRole('dialog').last()

const answers = new Map<string, (body: string | undefined, method: string) => unknown>()
/** Until the test ends the page gets this answer in place of the hub's, for what the hub itself would have to ask the internet. Nothing as an answer leaves it to the hub. */
export function instead(path: string, answer: (body: string | undefined, method: string) => unknown) {
  if (!answers.size) {
    const real = window.fetch
    window.fetch = async (url, init) => {
      const own = await answers.get(String(url).replace(/^\/api|\?.*$/g, ''))?.(init?.body as string | undefined, init?.method ?? 'GET')
      return own instanceof Response ? own : own === undefined ? real(url, init) : Response.json(own)
    }
    onTestFinished(() => { answers.clear(); window.fetch = real })
  }
  answers.set(path, answer)
}
/** Where the app sends the browser. Really going there would take the test with it. */
export function leaving() {
  const to: string[] = []
  const stay = (e: NavigateEvent) => { if (!e.destination.sameDocument) e.preventDefault(), to.push(new URL(e.destination.url).pathname) }
  navigation.addEventListener('navigate', stay)
  onTestFinished(() => navigation.removeEventListener('navigate', stay))
  return to
}
