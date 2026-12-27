import { beforeAll, expect, test, vi } from 'vitest'
import { page, userEvent } from 'vitest/browser'
import { put } from '../src/lib/api'
import { useChat } from '../src/lib/chat'
import { button, demo, deviceAt, hub, instead, open } from './app'

beforeAll(async () => {
  await demo()
  await put('/settings', { assistant: true })
})
const last = () => [...document.querySelectorAll('.chat-said')].at(-1)?.textContent ?? ''
const talk = async (path = '/devices') => {
  useChat.setState({ open: false, lines: [] })
  await open(path)
  await button('Talk to the house').click()
}
/** An almost silent room, and somebody who says one thing in it. */
async function voice() {
  const ctx = new AudioContext(), tone = ctx.createOscillator(), loud = ctx.createGain(), out = ctx.createMediaStreamDestination(), at = ctx.currentTime
  for (const [gain, after] of [[0.003, 0], [0.5, 0.6], [0.003, 1.2]] as const) loud.gain.setValueAtTime(gain, at + after)
  tone.connect(loud).connect(out)
  tone.start()
  return out.stream
}
const lights = async () => (await hub()).devices.filter((d) => d.kind === 'light').map((d) => d.state.on)

test('the house answers what is typed, shows what it means and does what it is told', async () => {
  await talk()
  await button('Turn off all the lights').click()
  await expect.poll(lights).not.toContain(true)
  const field = page.getByLabelText('Write what to do')
  await field.fill('turn on the kitchen light')
  await userEvent.keyboard('{Enter}')
  await expect.poll(async () => (await lights()).filter(Boolean).length).toBe(1)
  await field.fill('is it on?')
  await button('Send').click()
  await expect.poll(last).toMatch(/Light, Kitchen/)
  await field.fill('and in the hall')
  await page.getByRole('log').getByRole('button', { name: /^Light, Kitchen/ }).last().click()
  await expect.element(page.getByLabelText('Brightness')).toBeVisible()
  await button('Close').click()
  // The conversation is still there, and what was being written.
  await expect.poll(last).toMatch(/Light, Kitchen/)
  await expect.element(field).toHaveValue('and in the hall')
  await field.fill('')
})

test('a door opens only after a yes', async () => {
  await talk()
  const field = page.getByLabelText('Write what to do')
  await field.fill('unlock the door')
  await button('Send').click()
  await expect.element(page.getByRole('log').getByRole('button', { name: /^yes/i })).toBeVisible()
  expect((await deviceAt('lock')).state.lock).toBe(true)
  await field.fill('and lock it at')
  await page.getByRole('log').getByRole('button', { name: /^yes/i }).click()
  await expect.poll(async () => (await deviceAt('lock')).state.lock).toBe(false)
  await expect.element(field, { message: 'what is being written is not sent' }).toHaveValue('and lock it at')
  // Escape closes the chat, and the device that was opened beside it stays until the next one.
  document.querySelector<HTMLElement>('button:has(> .two-line)')!.click()
  await expect.poll(() => document.querySelectorAll('.panel').length).toBe(2)
  await field.click()
  await userEvent.keyboard('{Escape}')
  await expect.poll(() => [...document.querySelectorAll('.panel')].map((p) => !!p.querySelector('.chat-ask'))).toEqual([false])
  await userEvent.keyboard('{Escape}')
  await expect.poll(() => document.querySelectorAll('.panel').length).toBe(0)
  useChat.setState({ text: '' })
})

test('a sentence is listened to, sent to the hub and answered out loud by a voice of this device', async () => {
  let sent = 0
  const lamp = (await deviceAt('light')).id
  instead('/speech', (body, method) => {
    if (method === 'GET') return { ready: ['en'], understood: ['en'] }
    if (!body) return {}
    sent = (body as unknown as Blob).size
    return { heard: 'what is on', text: 'Nothing is on', lang: 'en', devices: [lamp], choices: [], errors: [] }
  })
  const speak = vi.spyOn(speechSynthesis, 'speak').mockImplementation(() => {})
  vi.spyOn(speechSynthesis, 'getVoices').mockReturnValue([{ localService: false, lang: 'en-US', name: 'cloud' }, { localService: true, lang: 'en-GB', name: 'own' }] as SpeechSynthesisVoice[])
  vi.stubGlobal('SpeechSynthesisUtterance', class { voice: SpeechSynthesisVoice | null = null; constructor(readonly text: string) {} })
  vi.spyOn(navigator.mediaDevices, 'getUserMedia').mockImplementation(voice)
  await talk()
  await button('Speak').click()
  await expect.element(page.getByRole('status', { name: 'Listening…' })).toBeVisible()
  // It ends by itself once nobody speaks any more.
  await expect.element(page.getByText('Nothing is on')).toBeVisible()
  await expect.element(page.getByText('what is on', { exact: true })).toBeVisible()
  // Sixteen-bit samples, 16 000 a second: at least a quarter of a second.
  expect(sent).toBeGreaterThan(8000)
  expect(speak.mock.calls.map(([said]) => [said.text, said.voice?.name])).toEqual([['Nothing is on', 'own']])

  await button('Do not read answers out loud').click()
  await button('Speak').click()
  await expect.poll(() => useChat.getState().lines.length).toBe(4)
  expect(speak).toHaveBeenCalledOnce()
  await button('Read answers out loud').click()
  // Somebody opens the lamp instead of speaking: nobody listens behind its page.
  await button('Speak').click()
  await expect.element(page.getByRole('status', { name: 'Listening…' })).toBeVisible()
  document.querySelector<HTMLElement>('.chat-things button')!.click()
  await expect.element(page.getByRole('status', { name: 'Listening…' })).not.toBeInTheDocument()
  await new Promise((r) => setTimeout(r, 1500))
  expect(useChat.getState().lines.length).toBe(4)
  // Nor if the browser was still asking for the microphone.
  await button('Close').click()
  let allow = () => {}, heard: MediaStream | undefined
  vi.spyOn(navigator.mediaDevices, 'getUserMedia').mockImplementation(async () => (await new Promise<void>((ok) => { allow = ok }), heard = await voice()))
  await button('Speak').click()
  document.querySelector<HTMLElement>('.chat-things button')!.click()
  allow()
  await expect.poll(() => heard?.getTracks().every((x) => x.readyState === 'ended')).toBe(true)
  // Nor when the question is tapped instead of spoken.
  await button('Close').click()
  useChat.setState({ lines: [] })
  vi.spyOn(navigator.mediaDevices, 'getUserMedia').mockImplementation(voice)
  await button('Speak').click()
  await expect.element(page.getByRole('status', { name: 'Listening…' })).toBeVisible()
  document.querySelector<HTMLElement>('.chat-hello button')!.click()
  await expect.element(page.getByRole('status', { name: 'Listening…' })).not.toBeInTheDocument()
  await new Promise((r) => setTimeout(r, 1500))
  expect(useChat.getState().lines.length).toBe(2)
  // Nor when the chat is closed while somebody is still heard.
  await button('Speak').click()
  await expect.element(page.getByRole('status', { name: 'Listening…' })).toBeVisible()
  await button('Close').click()
  // It is opened again at once, and hears nobody any more.
  useChat.setState({ open: true })
  await new Promise((r) => setTimeout(r, 1500))
  await expect.element(page.getByRole('status', { name: 'Listening…' })).not.toBeInTheDocument()
  expect(useChat.getState().lines.length).toBe(2)
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

test('what stands in the way of listening is said in words', async () => {
  let ready: string[] = []
  instead('/speech', (_, method) => (method === 'GET' ? { ready, understood: ['en'] } : {}))
  await talk()
  await expect.poll(async () => { await button('Speak').click(); return last() }).toMatch(/^Speech recognition is not downloaded yet/)
  await button('Download a language').click()
  expect(location.pathname).toBe('/settings/assistant')

  ready = ['en']
  await talk()
  const mic = vi.spyOn(navigator.mediaDevices, 'getUserMedia')
  mic.mockRejectedValue(new DOMException('', 'NotAllowedError'))
  await button('Speak').click()
  await expect.poll(last).toMatch(/^The browser does not let this page use the microphone/)
  mic.mockRejectedValue(new DOMException('', 'NotFoundError'))
  await button('Speak').click()
  await expect.poll(last).toBe('There is no microphone here.')
  // Somebody who changes their mind sends nothing.
  mic.mockImplementation(async () => new AudioContext().createMediaStreamDestination().stream)
  await button('Speak').click()
  await button('Stop listening').click()
  await expect.poll(last).toBe('I did not hear anything.')
  mic.mockRestore()

  vi.stubGlobal('isSecureContext', false)
  await button('Speak').click()
  await button('How to set it up').click()
  expect(location.pathname).toBe('/settings/app')
  vi.unstubAllGlobals()
})
