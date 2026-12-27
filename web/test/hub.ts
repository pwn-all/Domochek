import { execFileSync, spawn, type ChildProcess } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'

const PORT = Number(process.env.TEST_PORT ?? 18473)
export const HUB = `http://127.0.0.1:${PORT}`

let running: { hub: ChildProcess; data: string } | null = null
function stop() {
  running?.hub.kill('SIGKILL')
  if (running) rmSync(running.data, { recursive: true, force: true })
  running = null
}
process.on('exit', stop)

/** An own hub that knows nothing yet. Build it with `cargo build` first. */
export async function freshHub() {
  stop()
  await start(mkdtempSync(join(tmpdir(), 'domochek-test-')))
}
/** The hub loses its power… */
export async function cutHub() {
  const { hub } = running!
  await new Promise((gone) => { hub.once('exit', gone); hub.kill('SIGKILL') })
}
/** …and comes back with what it knew. */
export const wakeHub = () => start(running!.data)

async function start(data: string) {
  const env = { ...process.env, DOMOCHEK_DATA: data, DOMOCHEK_HTTP_PORT: String(PORT), DOMOCHEK_HTTPS_PORT: String(PORT + 1), DOMOCHEK_HOST: 'domochek-test.local' }
  running = { data, hub: spawn(process.env.DOMOCHEK_BIN ?? resolve(import.meta.dirname, '../../target/debug/domochek'), { env, stdio: 'ignore' }) }
  // It must not keep the tests from ending.
  running.hub.unref()
  for (let i = 0; i < 100; i++) {
    if (await fetch(HUB + '/api/status').then((r) => r.ok, () => false)) return
    await new Promise((r) => setTimeout(r, 100))
  }
  throw new Error('the hub does not start')
}

let box: Record<string, unknown> | null = null
/** A wallbox in the home network that answers as one of go-e does, and its address. */
export async function wallbox() {
  if (!box) {
    box = { sse: '4711', typ: 'go-eCharger_V4', fna: 'Garage box', car: 1, frc: 1, amp: 16, ama: 32, eto: 1000, nrg: Array(16).fill(0) }
    createServer((q, r) => {
      const set = [...new URL(q.url!, HUB).searchParams].filter(([k]) => k !== 'filter')
      for (const [k, v] of set) box![k] = Number(v)
      r.setHeader('content-type', 'application/json').setHeader('connection', 'close').end(JSON.stringify(set.length ? Object.fromEntries(set.map(([k]) => [k, true])) : box))
    }).listen(PORT + 2, '127.0.0.1').unref()
  }
  return `127.0.0.1:${PORT + 2}`
}
/** The plugin of this repository, packed as for a release, in base64. */
export function pluginFile() {
  const file = join(running!.data, 'wled.zip')
  execFileSync('python3', ['-m', 'zipfile', '-c', file, 'plugin.json', 'main.py'], { cwd: resolve(import.meta.dirname, '../../plugins/wled') })
  return readFileSync(file, 'base64')
}
