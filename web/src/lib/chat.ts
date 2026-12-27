import { create } from 'zustand'
import { getLang } from '../i18n'
import { localize } from '../i18n/server'
import { post, request } from './api'
import { useStore } from './store'
import type { Id } from './types'

/** What the hub says to a sentence; `heard` is what it made of a recording. */
export interface Reply { text: string; lang: string; devices: Id[]; choices: string[]; errors: string[]; heard?: string }
export interface Line { id: number; mine: boolean; text: string; tone?: 'error'; devices: Id[]; choices: string[]; errors: string[] }
/** Lives as long as the page: the hub itself forgets a conversation after three minutes. */
export const useChat = create<{ open: boolean; busy: boolean; lines: Line[]; /** Typed and not sent yet. */ text: string; whose: Id | null }>(() => ({ open: false, busy: false, lines: [], text: '', whose: null }))

let last = 0
const add = (line: Partial<Line> & Pick<Line, 'mine' | 'text'>) => useChat.setState((s) => ({ lines: [...s.lines.slice(-60), { id: ++last, devices: [], choices: [], errors: [], ...line }] }))

/** Shows the answer, or what went wrong, and hands the answer on. */
async function answer(job: Promise<Reply>): Promise<Reply | undefined> {
  useChat.setState({ busy: true })
  try {
    const r = await job
    if (r.heard) add({ mine: true, text: r.heard })
    add({ mine: false, text: r.text, devices: r.devices, choices: r.choices, errors: r.errors.map(localize) })
    return r
  } catch (e) {
    add({ mine: false, tone: 'error', text: e instanceof Error ? e.message : String(e) })
    return undefined
  } finally {
    useChat.setState({ busy: false })
  }
}
export function say(text: string) {
  add({ mine: true, text })
  return answer(post<Reply>('/assistant', { text, lang: getLang(), room: useStore.getState().here }))
}
/** Sixteen-bit samples, 16 000 a second, one channel. */
/** Lets the hub fetch the model from its card while the person is still speaking. */
export const getReady = (lang: string) => void request('POST', `/speech?lang=${lang}`).catch(() => {})
export const hear = (sound: Int16Array<ArrayBuffer>, lang: string) => {
  const room = useStore.getState().here
  return answer(request<Reply>('POST', `/speech?lang=${lang}${room ? `&room=${encodeURIComponent(room)}` : ''}`, new Blob([sound])))
}
