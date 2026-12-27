import { ArrowUp, Mic, MessageCircle, Square, Volume2, VolumeX } from 'lucide-react'
import { AnimatePresence, motion } from 'motion/react'
import { useEffect, useRef, useState } from 'react'
import { getLang, strings } from '../i18n'
import { get } from '../lib/api'
import { getReady, hear, say, useChat, type Line, type Reply } from '../lib/chat'
import { headline, isOn, KindIcon } from '../lib/device-ui'
import { listen, type Listening } from '../lib/recorder'
import { go } from '../lib/router'
import { attempt, useStore } from '../lib/store'
import type { Device, DeviceKind, Id } from '../lib/types'
import { Button, IconButton, Panel, spring, useWide } from '../ui'
import { DevicePanel } from './DevicePanel'
import './chat.css'

const t = strings({
  en: {
    open: 'Talk to the house', title: 'What shall I do?', write: 'Write what to do', send: 'Send', speak: 'Speak', stop: 'Stop listening', listening: 'Listening…', thinking: 'One moment…', loud: 'Read answers out loud', silent: 'Do not read answers out loud',
    hello: 'Say it in your own words. Everything is worked out on this hub, nothing goes to the internet.', nothing: 'There is nothing to control yet. Add the first device, and this chat will know it.', add: 'Add a device',
    quiet: 'I did not hear anything.', denied: 'The browser does not let this page use the microphone. Allow it in the settings of the page.', noMic: 'There is no microphone here.', needsHttps: 'Browsers give the microphone only to pages with a protected connection.', how: 'How to set it up',
    noLanguage: 'Speech recognition is not downloaded yet.', download: 'Download a language', askAdmin: 'An administrator can download it in the settings.',
    all: 'What is on?', where: 'Where is the light on?', wash: 'How long will the washing take?', window: 'Is any window open?', lights: 'Turn off all the lights', cold: "I'm cold", warm: 'How warm is it at home?', energy: 'How much energy did we use today?', leave: "I'm leaving", water: 'Is the water open?', door: 'Is the door locked?',
  },
  ru: {
    open: 'Поговорить с домом', title: 'Что сделать?', write: 'Напишите, что сделать', send: 'Отправить', speak: 'Сказать', stop: 'Хватит слушать', listening: 'Слушаю…', thinking: 'Секунду…', loud: 'Читать ответы вслух', silent: 'Не читать ответы вслух',
    hello: 'Говорите своими словами. Всё разбирается на этом хабе, в интернет ничего не уходит.', nothing: 'Управлять пока нечем. Добавьте первое устройство, и чат его узнает.', add: 'Добавить устройство',
    quiet: 'Я ничего не слышу.', denied: 'Браузер не даёт этой странице микрофон. Разрешите его в настройках страницы.', noMic: 'Здесь нет микрофона.', needsHttps: 'Микрофон браузеры дают только страницам с защищённым соединением.', how: 'Как его включить',
    noLanguage: 'Распознавание речи ещё не загружено.', download: 'Загрузить язык', askAdmin: 'Его загрузит администратор в настройках.',
    all: 'Что сейчас включено?', where: 'Где включён свет?', wash: 'Сколько ещё будет стирка?', window: 'Есть незакрытое окно?', lights: 'Выключи весь свет', cold: 'Мне холодно', warm: 'Сколько градусов дома?', energy: 'Сколько энергии сегодня?', leave: 'Я ухожу', water: 'Вода открыта?', door: 'Дверь закрыта?',
  },
})

/** What is worth trying in this very home. */
const TRY: [Parameters<typeof t>[0], DeviceKind[] | null][] = [
  ['all', null], ['where', ['light']], ['wash', ['washer']], ['window', ['contact']], ['lights', ['light']], ['cold', ['thermostat', 'heater', 'heat_pump', 'ac']], ['warm', ['climate_sensor', 'thermostat']], ['energy', ['meter']], ['water', ['valve']], ['door', ['lock']], ['leave', ['light', 'lock']],
]
const LOUD = 'domochek.loud'

/** Only a voice that lives in the device: the others send every answer to somebody's cloud. */
function readOut(r: Reply) {
  const voice = window.speechSynthesis?.getVoices().find((v) => v.localService && v.lang.toLowerCase().startsWith(r.lang))
  if (!voice) return
  const said = new SpeechSynthesisUtterance(r.text)
  said.voice = voice
  said.lang = voice.lang
  speechSynthesis.cancel()
  speechSynthesis.speak(said)
}

const spoken = (ready: string[]) => (ready.includes(getLang()) ? getLang() : ready[0]!)

/** The button in the corner of every page, and the conversation behind it. */
export default function Chat() {
  const { open, whose } = useChat(), user = useStore((s) => s.user?.id ?? null)
  // Whoever signs in next must not read what the last one said.
  useEffect(() => { if (whose !== user) useChat.setState({ whose: user, lines: [], text: '' }) }, [whose, user])
  return (
    <>
      <AnimatePresence>
        {!open && (
          <motion.button type="button" className="chat-fab" aria-label={t('open')} title={t('open')} onClick={() => useChat.setState({ open: true })}
            initial={{ scale: 0, opacity: 0 }} animate={{ scale: 1, opacity: 1 }} exit={{ scale: 0, opacity: 0 }} whileTap={{ scale: 0.92 }} transition={spring}>
            <MessageCircle size={26} strokeWidth={1.75} aria-hidden />
          </motion.button>
        )}
      </AnimatePresence>
      <AnimatePresence>{open && <div className="chat-dock"><Talk key="chat" /></div>}</AnimatePresence>
    </>
  )
}

type Trouble = 'quiet' | 'denied' | 'noMic' | 'needsHttps' | 'noLanguage'
function Talk() {
  const { lines, busy, text } = useChat(), wide = useWide()
  const devices = useStore((s) => s.devices), admin = useStore((s) => s.user?.admin)
  const [shown, setShown] = useState<Id | null>(null)
  const [loud, setLoud] = useState(() => localStorage.getItem(LOUD) !== 'no')
  /** Languages that can be spoken here; null until the hub has said. */
  const [speech, setSpeech] = useState<string[] | null>(null)
  const [ear, setEar] = useState<Listening | null>(null), [trouble, setTrouble] = useState<Trouble | null>(null)
  const live = useStore((s) => s.link === 'live')
  const learn = () => get<{ ready: string[] }>('/speech').then(({ ready }) => {
    setSpeech(ready)
    if (ready.length && isSecureContext) getReady(spoken(ready))
    return ready
  })
  // An answer that did not come is no “none”.
  useEffect(() => { if (live && !speech) void learn().catch(() => {}) }, [live])
  const list = useRef<HTMLDivElement>(null), field = useRef<HTMLTextAreaElement>(null), gone = useRef<Listening | null>(null)
  gone.current = ear
  useEffect(() => {
    // On a phone the keyboard would cover the examples.
    if (wide) field.current?.focus()
    left.current = false
    return () => { left.current = true; gone.current?.stop() }
  }, [])
  useEffect(() => { list.current?.scrollTo({ top: list.current.scrollHeight, behavior: 'smooth' }) }, [lines.length, busy, trouble, ear, shown])

  const send = (words: string) => {
    if (!words.trim() || busy) return
    // What was asked in writing meanwhile is asked once.
    turn.current++
    ear?.stop()
    setEar(null)
    // What is being written stays when an answer is picked.
    if (words === text) useChat.setState({ text: '' })
    setTrouble(null)
    void say(words.trim())
  }
  const opening = useRef(false), /** The chat was closed: what was being said is not for the hub any more. */ left = useRef(false), /** Nor when something else was opened over it, even while the microphone was still being asked for. */ turn = useRef(0)
  const speak = async () => {
    if (ear) return ear.stop()
    // Still asking for the microphone.
    if (opening.current) return
    window.speechSynthesis?.cancel()
    setTrouble(null)
    if (!isSecureContext) return setTrouble('needsHttps')
    let now: Listening
    const mine = turn.current, over = () => left.current || turn.current !== mine || !useChat.getState().open
    opening.current = true
    const ctx = new AudioContext()
    // Something may have been downloaded since.
    const ready = speech?.includes(getLang()) ? speech : await attempt(learn())
    if (!ready?.length || over()) {
      opening.current = false
      void ctx.close()
      return ready && !over() ? setTrouble('noLanguage') : undefined
    }
    try {
      now = await listen(ctx)
    } catch (e) {
      return setTrouble((e as Error).name === 'NotAllowedError' ? 'denied' : 'noMic')
    } finally {
      opening.current = false
    }
    if (over()) return now.stop()
    setEar(now)
    const lang = spoken(ready)
    getReady(lang)
    const sound = await now.sound.catch(() => null)
    if (over()) return
    setEar(null)
    if (!sound) return setTrouble('quiet')
    const reply = await hear(sound, lang)
    if (reply && localStorage.getItem(LOUD) !== 'no') readOut(reply)
  }
  const kinds = new Set(Object.values(devices).map((d) => d.kind)), empty = !kinds.size
  // It may be opened again before it has slid away.
  const close = () => { turn.current++; ear?.stop(); setEar(null); useChat.setState({ open: false }) }
  const leave = (path: string) => { close(); go(path) }

  if (shown && devices[shown]) return <DevicePanel key={shown} id={shown} onClose={() => setShown(null)} onPlace={() => (setShown(null), leave(`/?place=${shown}`))} />
  return (
    <Panel title={t('title')} onClose={close} actions={<IconButton label={t(loud ? 'silent' : 'loud')} onPointerDown={(e) => e.stopPropagation()} onClick={() => {
      localStorage.setItem(LOUD, loud ? 'no' : 'yes')
      if (loud) window.speechSynthesis?.cancel()
      setLoud(!loud)
    }}>{loud ? <Volume2 size={20} /> : <VolumeX size={20} />}</IconButton>}>
      <div className="chat-list" ref={list} role="log" aria-live="polite">
        {!lines.length && (
          <div className="chat-hello">
            <p>{t(empty ? 'nothing' : 'hello')}</p>
            {empty ? admin && <Button onClick={() => leave('/?place=')}>{t('add')}</Button>
              : <div className="chat-choices">{TRY.filter(([, of]) => !of || of.some((k) => kinds.has(k))).slice(0, 6).map(([key]) => <button key={key} type="button" onClick={() => send(t(key))}>{t(key)}</button>)}</div>}
          </div>
        )}
        {lines.map((l, i) => <Said key={l.id} line={l} devices={devices} fresh={i === lines.length - 1 && !busy} onPick={send} onOpen={(id) => { turn.current++; ear?.stop(); setEar(null); setShown(id) }} />)}
        {busy && <div className="chat-wait" role="status" aria-label={t('thinking')}><i /><i /><i /></div>}
        {trouble && (
          <div className="chat-said" role="alert">
            <p>{t(trouble)}{trouble === 'noLanguage' && !admin && ` ${t('askAdmin')}`}</p>
            {trouble === 'needsHttps' && <div className="chat-choices"><button type="button" onClick={() => leave('/settings/app')}>{t('how')}</button></div>}
            {trouble === 'noLanguage' && admin && <div className="chat-choices"><button type="button" onClick={() => leave('/settings/assistant')}>{t('download')}</button></div>}
          </div>
        )}
      </div>
      <form className="chat-ask" data-ear={!!ear} onSubmit={(e) => (e.preventDefault(), send(text))}>
        {ear ? <Wave ear={ear} /> : <textarea ref={field} rows={1} value={text} maxLength={300} placeholder={t('write')} aria-label={t('write')} enterKeyHint="send"
          onChange={(e) => useChat.setState({ text: e.target.value })} onKeyDown={(e) => { if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) e.preventDefault(), send(text) }} />}
        {text.trim() && !ear ? <button type="submit" aria-label={t('send')} disabled={busy}><ArrowUp size={22} /></button>
          : <button type="button" aria-label={t(ear ? 'stop' : 'speak')} disabled={busy} onClick={() => void speak()}>{ear ? <Square size={18} fill="currentColor" /> : <Mic size={22} />}</button>}
      </form>
    </Panel>
  )
}

const FEW = 4
function Said({ line, devices, fresh, onPick, onOpen }: { line: Line; devices: Record<Id, Device>; fresh: boolean; onPick: (text: string) => void; onOpen: (id: Id) => void }) {
  const about = line.devices.flatMap((id) => devices[id] ?? [])
  return (
    <motion.div className="chat-said" data-mine={line.mine} data-tone={line.tone} initial={{ opacity: 0, y: 10 }} animate={{ opacity: 1, y: 0 }} transition={{ duration: 0.18 }}>
      <p>{line.text}</p>
      {line.errors.map((e) => <small key={e}>{e}</small>)}
      {about.length > 0 && <div className="chat-things">{about.slice(0, FEW).map((d) => <button key={d.id} type="button" data-on={d.online && isOn(d)} onClick={() => onOpen(d.id)}><KindIcon kind={d.kind} size={18} /><span>{d.name}</span><b className="num">{headline(d)}</b></button>)}{about.length > FEW && <small>+{about.length - FEW}</small>}</div>}
      {fresh && line.choices.length > 0 && <div className="chat-choices">{line.choices.map((c) => <button key={c} type="button" onClick={() => onPick(c)}>{c}</button>)}</div>}
    </motion.div>
  )
}

const BARS = 24
/** The last second and a half of the voice. */
function Wave({ ear }: { ear: Listening }) {
  const row = useRef<HTMLDivElement>(null)
  useEffect(() => {
    const timer = setInterval(() => {
      const bars = row.current!.children, loud = Math.min(1, Math.sqrt(ear.level()) * 2.2)
      for (let i = 0; i < bars.length - 1; i++) (bars[i] as HTMLElement).style.scale = (bars[i + 1] as HTMLElement).style.scale
      ;(bars[bars.length - 1] as HTMLElement).style.scale = `1 ${0.12 + 0.88 * loud}`
    }, 60)
    return () => clearInterval(timer)
  }, [ear])
  return <div className="chat-wave" role="status" aria-label={t('listening')}><span>{t('listening')}</span><div ref={row} aria-hidden>{Array.from({ length: BARS }, (_, i) => <i key={i} style={{ scale: '1 0.12' }} />)}</div></div>
}
