import { Check, Copy, Download, KeyRound, Trash2 } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { getLang, strings } from '../i18n'
import { localize } from '../i18n/server'
import { del, get, post } from '../lib/api'
import { useChat } from '../lib/chat'
import { ago, matches, number } from '../lib/format'
import { link } from '../lib/router'
import { attempt, saveSettings, useStore } from '../lib/store'
import { Button, Card, Confirm, Dialog, IconButton, MANY, SearchField, SwitchRow, TextField } from '../ui'

const t = strings({
  en: {
    enable: 'Talk to the house', enableHint: 'A chat button appears in the corner of every page, for everyone who lives here.', tryIt: 'Open the chat',
    can: 'What it understands', canText: '“Kitchen lights to 40%”, “I am cold”, “What is on?”, “How much water this month?”, “I am leaving”. Its languages: {languages}. It is a list of rules and not a language model: it never makes anything up, and what it does not understand it asks about. Doors, gates and ovens wait for your “yes”.',
    speech: 'Languages for the voice', speechText: 'Speech is recognised on this hub and recordings are not kept. Download only the languages you speak. Typing works without them.',
    get: 'Download', remove: 'Remove', ready: 'Ready', loading: 'Downloading: {p}%', preparing: 'Checking…', removeText: 'The voice will not understand this language until it is downloaded again.', from: 'Source', licence: 'Licence', fingerprint: 'Checked against SHA-256 {hash}…',
    needsHttps: 'Browsers give the microphone only to pages with a protected connection.', how: 'How to set it up', mb: '{n} MB', find: 'Find a language', none: 'No such language',
    what: 'With MCP, Claude and other assistants can see this home and control it. They reach the hub themselves, with a key you make here.',
    address: 'Address', copy: 'Copy', copied: 'Copied', keys: 'Keys', make: 'New key', noKeys: 'No program can get in yet.', name: 'What is it for?', nameHint: 'For example: Claude on my laptop', may: 'It may', read: 'Look', readHint: 'States, history, energy', use: 'Look and control', useHint: 'Everything except locks, gates and garage doors', doors: 'Control everything', doorsHint: 'Locks, gates and garage doors too', create: 'Make the key', cancel: 'Cancel', done: 'Done',
    once: 'The key is shown only now: the hub keeps no copy of it.', key: 'Key', command: 'For Claude Code, in one line', certificate: 'The hub signs its certificate itself. If the program does not accept it, give it the file {file}; for Claude Code set NODE_EXTRA_CA_CERTS to its path.', plain: 'This page is open without encryption, and so would the key travel. Better open the hub through https first.',
    web: 'Assistants that live on the internet, such as claude.ai in the browser, cannot reach a hub at home. Programs on a computer in your network can.', inject: 'An assistant acts on what it reads elsewhere, too, even when a page or a letter tells it to do harm. Give it only what it needs.',
    used: 'used {when}', never: 'not used yet', removeKey: 'Remove the key “{name}”?', removeKeyText: 'The program will lose access at once.', findKey: 'Find a key',
  },
  ru: {
    enable: 'Говорить с домом', enableHint: 'В углу каждой страницы появится кнопка чата, для всех жильцов.', tryIt: 'Открыть чат',
    can: 'Что он понимает', canText: '«Свет на кухне на 40%», «Мне холодно», «Что сейчас включено?», «Сколько воды за месяц?», «Я ухожу». Его языки: {languages}. Это набор правил, а не языковая модель: он ничего не выдумывает, а если не понял, переспросит. Замки, ворота и плита ждут вашего «да».',
    speech: 'Языки для голоса', speechText: 'Речь распознаётся на этом хабе, записи не хранятся. Загрузите только те языки, на которых говорите. Писать в чат можно и без них.',
    get: 'Загрузить', remove: 'Удалить', ready: 'Готово', loading: 'Загрузка: {p}%', preparing: 'Проверяю…', removeText: 'Голос перестанет понимать этот язык, пока вы не загрузите его снова.', from: 'Источник', licence: 'Лицензия', fingerprint: 'Сверено с SHA-256 {hash}…',
    needsHttps: 'Микрофон браузеры дают только страницам с защищённым соединением.', how: 'Как его включить', mb: '{n} МБ', find: 'Найти язык', none: 'Такого языка нет',
    what: 'Через MCP Claude и другие ассистенты видят этот дом и управляют им. Они сами обращаются к хабу, с ключом, который вы создадите здесь.',
    address: 'Адрес', copy: 'Скопировать', copied: 'Скопировано', keys: 'Ключи', make: 'Новый ключ', noKeys: 'Пока ни одна программа войти не может.', name: 'Для чего он?', nameHint: 'Например: Claude на ноутбуке', may: 'Что можно', read: 'Смотреть', readHint: 'Состояния, история, энергия', use: 'Смотреть и управлять', useHint: 'Всё, кроме замков, ворот и гаража', doors: 'Управлять всем', doorsHint: 'И замками, воротами, гаражом', create: 'Создать ключ', cancel: 'Отмена', done: 'Готово',
    once: 'Ключ виден только сейчас: хаб не хранит его копию.', key: 'Ключ', command: 'Для Claude Code, одной строкой', certificate: 'Хаб сам подписывает свой сертификат. Если программа его не принимает, дайте ей файл {file}; для Claude Code укажите путь к нему в NODE_EXTRA_CA_CERTS.', plain: 'Эта страница открыта без шифрования, и ключ уйдёт так же. Лучше сначала откройте хаб по https.',
    web: 'Ассистенты, которые живут в интернете, например claude.ai в браузере, до домашнего хаба не достанут. Программы на компьютере в вашей сети достанут.', inject: 'Ассистент действует и по тому, что прочитал где-то ещё, даже если страница или письмо подговаривают его навредить. Давайте ему только нужное.',
    used: 'использован {when}', never: 'ещё не использован', removeKey: 'Удалить ключ «{name}»?', removeKeyText: 'Программа сразу потеряет доступ.', findKey: 'Найти ключ',
  },
})

/** A model for one or more languages; the hub knows its address and its fingerprint by heart. */
interface Pack { id: string; name: string; languages: string[]; size: number; licence: string; source: string; sha256: string; state: 'none' | 'loading' | 'ready' | 'failed'; got: number; error?: string }
const languageOf = (code: string) => new Intl.DisplayNames([getLang()], { type: 'language' }).of(code) ?? code
const big = (s: string) => s.charAt(0).toUpperCase() + s.slice(1)

export function AssistantSection() {
  const on = useStore((s) => !!s.settings?.assistant), [understood, setUnderstood] = useState<string[]>([])
  useEffect(() => void get<{ understood: string[] }>('/speech').then((s) => setUnderstood(s.understood), () => {}), [useStore((s) => s.link === 'live')])
  return (
    <>
      <div className="card">
        <SwitchRow label={t('enable')} hint={t('enableHint')} checked={on} onChange={(assistant) => void saveSettings({ assistant })} />
        {on && <div className="actions"><Button onClick={() => useChat.setState({ open: true })}>{t('tryIt')}</Button></div>}
      </div>
      {on && <Packs />}
      <Card title={t('can')}><p className="hint">{t('canText', { languages: understood.map(languageOf).join(', ') })}</p></Card>
    </>
  )
}

function Packs() {
  const [list, setList] = useState<Pack[] | null>(null), [query, setQuery] = useState(''), [gone, setGone] = useState<Pack | null>(null)
  const load = () => get<Pack[]>('/speech/packs').then(setList, () => {})
  const loading = !!list?.some((p) => p.state === 'loading')
  useEffect(() => void load(), [useStore((s) => s.link === 'live')])
  // Asks again only while something is on its way.
  useEffect(() => {
    if (!loading) return
    const timer = setInterval(() => void load(), 1000)
    return () => clearInterval(timer)
  }, [loading])
  if (!list) return null
  const named = list.map((p) => ({ ...p, title: big(p.languages.map(languageOf).join(', ')) }))
  const found = named.filter((p) => matches(query, `${p.title} ${p.name} ${p.languages.join(' ')}`))
  return (
    <Card title={t('speech')}>
      <p className="hint">{t('speechText')}</p>
      {!isSecureContext && <p className="notice">{t('needsHttps')} <a {...link('/settings/app')}>{t('how')}</a></p>}
      {(list.length > MANY || query) && <SearchField label={t('find')} value={query} onChange={setQuery} />}
      <div className="packs">
        {found.map((p) => (
          <div key={p.id} className="pack">
            <div>
              <b>{p.title}</b><small>{t('mb', { n: number(p.size / 1e6, 0) })}</small>
              <small>{p.name} · {t('licence')}: {p.licence} · <a href={p.source} target="_blank" rel="noreferrer">{t('from')}</a></small>
              {p.state === 'ready' && <small className="pack-ok"><Check size={14} aria-hidden /> {t('fingerprint', { hash: p.sha256.slice(0, 12) })}</small>}
              {p.state === 'failed' && p.error && <small className="pack-bad" role="alert">{localize(p.error)}</small>}
              {p.state === 'loading' && <span role="status"><progress max={1} value={p.got / p.size} aria-label={t('loading', { p: Math.round((p.got / p.size) * 100) })} /><small>{p.got < p.size ? t('loading', { p: Math.floor((p.got / p.size) * 100) }) : t('preparing')}</small></span>}
            </div>
            {p.state === 'ready' || p.state === 'loading' ? <IconButton label={`${t('remove')}: ${p.title}`} onClick={() => (p.state === 'ready' ? setGone(p) : void attempt(del(`/speech/packs/${p.id}`)).then(load))}><Trash2 size={18} /></IconButton>
              : <Button icon={<Download size={18} />} onClick={() => void attempt(post(`/speech/packs/${p.id}`)).then(load)}>{t('get')}</Button>}
          </div>
        ))}
        {!found.length && <p className="hint" role="status">{t('none')}</p>}
      </div>
      {gone && <Confirm title={`${t('remove')}: ${gone.languages.map(languageOf).join(', ')}`} text={t('removeText')} action={t('remove')} onClose={() => setGone(null)} onYes={() => void attempt(del(`/speech/packs/${gone.id}`)).then(load)} />}
    </Card>
  )
}

type May = 'read' | 'use' | 'doors'
interface Key { id: string; name: string; user: string; can: May; created: number; used: number }
const MAY: May[] = ['read', 'use', 'doors']

function Copied({ label, text }: { label: string; text: string }) {
  const [done, setDone] = useState(false), code = useRef<HTMLElement>(null)
  const copy = async () => {
    // Without a protected connection there is no clipboard: then the text is marked, ready to be copied by hand.
    if (await navigator.clipboard?.writeText(text).then(() => true, () => false)) setDone(true), setTimeout(() => setDone(false), 1800)
    else getSelection()?.selectAllChildren(code.current!)
  }
  return <div className="copied"><small>{label}</small><code ref={code}>{text}</code><IconButton label={`${t(done ? 'copied' : 'copy')}: ${label}`} onClick={() => void copy()}>{done ? <Check size={18} /> : <Copy size={18} />}</IconButton></div>
}

export function McpSection() {
  const [list, setList] = useState<Key[] | null>(null), [query, setQuery] = useState(''), [gone, setGone] = useState<Key | null>(null)
  const [making, setMaking] = useState(false)
  const load = () => attempt(get<Key[]>('/keys')).then((x) => x && setList(x))
  const ready = useStore((s) => s.link === 'live')
  useEffect(() => { if (ready) void load() }, [ready])
  const found = (list ?? []).filter((k) => matches(query, `${k.name} ${k.user} ${t(k.can)}`))
  return (
    <>
      <Card>
        <Copied label={t('address')} text={`${location.origin}/mcp`} />
        <p className="hint">{t('web')}</p>
      </Card>
      <Card title={t('keys')} actions={<Button icon={<KeyRound size={18} />} onClick={() => setMaking(true)}>{t('make')}</Button>}>
        {((list?.length ?? 0) > MANY || query) && <SearchField label={t('findKey')} value={query} onChange={setQuery} />}
        {list && !list.length && <p className="hint">{t('noKeys')}</p>}
        {found.map((k) => (
          <div key={k.id} className="set-user">
            <i><KeyRound size={20} strokeWidth={1.75} aria-hidden /></i>
            <span className="two-line"><b>{k.name}</b><small>{t(k.can)} · {k.user} · {k.used ? t('used', { when: ago(k.used) }) : t('never')}</small></span>
            <IconButton label={`${t('remove')}: ${k.name}`} onClick={() => setGone(k)}><Trash2 size={18} /></IconButton>
          </div>
        ))}
        <p className="hint">{t('inject')}</p>
      </Card>
      {making && <NewKey onClose={() => (setMaking(false), void load())} />}
      {gone && <Confirm title={t('removeKey', { name: gone.name })} text={t('removeKeyText')} action={t('remove')} onClose={() => setGone(null)} onYes={() => void attempt(del(`/keys/${gone.id}`)).then(load)} />}
    </>
  )
}

function NewKey({ onClose }: { onClose: () => void }) {
  const [name, setName] = useState(''), [can, setCan] = useState<May>('use'), [key, setKey] = useState(''), [busy, setBusy] = useState(false)
  const make = async () => {
    setBusy(true)
    const made = await attempt(post<{ key: string }>('/keys', { name: name.trim(), can }))
    setBusy(false)
    if (made) setKey(made.key)
  }
  if (key) return (
    <Dialog title={name.trim()} footer={<Button tone="primary" onClick={onClose}>{t('done')}</Button>}>
      <div className="stack">
        <p className="notice">{t('once')}</p>
        <Copied label={t('key')} text={key} />
        <Copied label={t('command')} text={`claude mcp add --transport http domochek ${location.origin}/mcp --header "Authorization: Bearer ${key}"`} />
        {location.protocol === 'https:' && <p className="hint">{t('certificate', { file: `${location.origin}/ca.crt` })}</p>}
      </div>
    </Dialog>
  )
  return (
    <Dialog title={t('make')} onClose={onClose} footer={<><Button onClick={onClose}>{t('cancel')}</Button><Button tone="primary" busy={busy} disabled={!name.trim()} onClick={() => void make()}>{t('create')}</Button></>}>
      <div className="stack">
        {location.protocol !== 'https:' && <p className="notice">{t('plain')}</p>}
        <TextField label={t('name')} hint={t('nameHint')} value={name} maxLength={40} autoFocus onChange={setName} onKeyDown={(e) => { if (e.key === 'Enter' && name.trim() && !busy) void make() }} />
        <fieldset className="may"><legend>{t('may')}</legend>
          {MAY.map((m) => <label key={m}><input type="radio" name="may" checked={can === m} onChange={() => setCan(m)} /><span><b>{t(m)}</b><small>{t(`${m}Hint`)}</small></span></label>)}
        </fieldset>
      </div>
    </Dialog>
  )
}
