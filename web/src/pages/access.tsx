import { DoorOpen, LockKeyhole, LogOut, Monitor, Smartphone } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { strings } from '../i18n'
import { localize } from '../i18n/server'
import { del, get, onPassword, request, type Entry, type Signed } from '../lib/api'
import { ago, capInline, day, matches, time, valueText } from '../lib/format'
import { attempt, useStore } from '../lib/store'
import type { Capability, Value } from '../lib/types'
import { Button, Card, Dialog, IconButton, MANY, SearchField, TextField } from '../ui'

const t = strings({
  en: { ask: 'Is it you?', askText: 'This can give the whole house away, so the hub asks for your password once more. Then it does not ask for ten minutes.', password: 'Password', go: 'Continue', where: 'Signed in on', now: 'this device', used: 'used {t}', end: 'Sign out: {name}', device: 'Unknown device', journal: 'Journal', journalText: 'Sign-ins, changes, doors and gates, and the recordings that guards have watched. Nobody can edit it.', find: 'Find in the journal', none: 'Nothing found', empty: 'Nothing recorded yet', more: 'Older entries', failed: 'refused' },
  ru: { ask: 'Это вы?', askText: 'Это действие может отдать весь дом в чужие руки, поэтому хаб ещё раз спрашивает пароль. После этого десять минут он не спрашивает.', password: 'Пароль', go: 'Продолжить', where: 'Где выполнен вход', now: 'это устройство', used: 'активность {t}', end: 'Выйти: {name}', device: 'Неизвестное устройство', journal: 'Журнал', journalText: 'Входы, изменения, двери и ворота, а также записи, которые смотрела охрана. Изменить его нельзя.', find: 'Найти в журнале', none: 'Ничего не найдено', empty: 'Пока ничего не записано', more: 'Более ранние записи', failed: 'отказано' },
})

/** What the journal calls the words and addresses of the hub. */
const done = strings({
  en: {
    footage: 'Watched a recording', login: 'Signed in', logout: 'Signed out', password: 'Changed the password', confirm: 'Confirmed with the password', command: 'Doors', automation: 'Doors, by a scenario', plugin: 'Doors, by a plugin', assistant: 'Doors, by the assistant', mcp: 'Doors, by a program with a key', 'POST /keys': 'Made a key for a program', 'DELETE /keys/{id}': 'Removed the key of a program', 'POST /speech/packs/{id}': 'Downloaded a language', 'DELETE /speech/packs/{id}': 'Removed a language',
    'POST /users': 'Added an account', 'DELETE /users/{id}': 'Removed an account', 'DELETE /sessions/{id}': 'Signed a device out', 'PUT /certificate': 'Asked for a certificate', 'DELETE /certificate': 'Removed the certificate', 'GET /backup': 'Downloaded a backup', 'POST /restore': 'Restored a backup',
    'PUT /home': 'Changed the plan', 'PUT /settings': 'Changed the settings', 'POST /devices': 'Added a device', 'PATCH /devices/{id}': 'Changed a device', 'DELETE /devices/{id}': 'Removed a device', 'POST /devices/{id}/replace': 'Replaced a device',
    'POST /makers/{maker}': 'Connected an account or a bridge', 'POST /makers/{maker}/{link}': 'Connected an account or a bridge', 'DELETE /makers/{maker}/{link}': 'Disconnected an account or a bridge',
    'POST /people': 'Changed a person', 'DELETE /people/{id}': 'Removed a person', 'POST /people/{id}/faces': 'Added a photo of a face', 'DELETE /people/{id}/faces': 'Deleted the photos of a face', 'POST /people/{id}/presence': 'Marked by hand who is home', 'POST /people/{id}/phone': 'Linked a phone', 'DELETE /people/{id}/phone': 'Unlinked a phone',
    'POST /automations': 'Saved a scenario', 'DELETE /automations/{id}': 'Removed a scenario', 'POST /automations/{id}/run': 'Ran a scenario',
    'POST /plugins': 'Installed a plugin', 'DELETE /plugins/{id}': 'Removed a plugin', 'POST /plugins/{id}/enable': 'Allowed a plugin', 'POST /plugins/{id}/disable': 'Switched a plugin off', 'PUT /plugins/{id}/settings': 'Set up a plugin',
  },
  ru: {
    footage: 'Просмотр записи', login: 'Вход', logout: 'Выход', password: 'Смена пароля', confirm: 'Подтверждение паролем', command: 'Двери', automation: 'Двери, по сценарию', plugin: 'Двери, через плагин', assistant: 'Двери, через ассистента', mcp: 'Двери, через программу с ключом', 'POST /keys': 'Создан ключ для программы', 'DELETE /keys/{id}': 'Удалён ключ программы', 'POST /speech/packs/{id}': 'Загружен язык', 'DELETE /speech/packs/{id}': 'Удалён язык',
    'POST /users': 'Добавлена учётная запись', 'DELETE /users/{id}': 'Удалена учётная запись', 'DELETE /sessions/{id}': 'Выход на другом устройстве', 'PUT /certificate': 'Запрошен сертификат', 'DELETE /certificate': 'Удалён сертификат', 'GET /backup': 'Скачана резервная копия', 'POST /restore': 'Восстановление из копии',
    'PUT /home': 'Изменён план', 'PUT /settings': 'Изменены настройки', 'POST /devices': 'Добавлено устройство', 'PATCH /devices/{id}': 'Изменено устройство', 'DELETE /devices/{id}': 'Удалено устройство', 'POST /devices/{id}/replace': 'Заменено устройство',
    'POST /makers/{maker}': 'Подключён аккаунт или мост', 'POST /makers/{maker}/{link}': 'Подключён аккаунт или мост', 'DELETE /makers/{maker}/{link}': 'Отключён аккаунт или мост',
    'POST /people': 'Изменён человек', 'DELETE /people/{id}': 'Удалён человек', 'POST /people/{id}/faces': 'Добавлено фото лица', 'DELETE /people/{id}/faces': 'Удалены фото лица', 'POST /people/{id}/presence': 'Отметка вручную, кто дома', 'POST /people/{id}/phone': 'Привязан телефон', 'DELETE /people/{id}/phone': 'Отвязан телефон',
    'POST /automations': 'Сохранён сценарий', 'DELETE /automations/{id}': 'Удалён сценарий', 'POST /automations/{id}/run': 'Запущен сценарий',
    'POST /plugins': 'Установлен плагин', 'DELETE /plugins/{id}': 'Удалён плагин', 'POST /plugins/{id}/enable': 'Плагин разрешён', 'POST /plugins/{id}/disable': 'Плагин выключен', 'PUT /plugins/{id}/settings': 'Настроен плагин',
  },
})

/** The parts of the settings, as the hub names them. */
const parts = strings({
  en: { lang: 'language', currency: 'currency', tariff: 'prices', location: 'location', forecast: 'forecast', mqtt: 'MQTT broker', homeassistant: 'Home Assistant', go2rtcUrl: 'go2rtc', historyDays: 'how long measurements are kept', httpsOnly: 'only encrypted connections', presence: 'arrivals by phone', faces: 'recognising faces', assistant: 'the assistant' },
  ru: { lang: 'язык', currency: 'валюта', tariff: 'цены', location: 'местоположение', forecast: 'прогноз', mqtt: 'MQTT-брокер', homeassistant: 'Home Assistant', go2rtcUrl: 'go2rtc', historyDays: 'срок хранения измерений', httpsOnly: 'только защищённое соединение', presence: 'приход по телефону', faces: 'распознавание лиц', assistant: 'ассистент' },
})

/** The hub wants the password again before something that could give the house away. */
export function AskPassword() {
  const [answer, setAnswer] = useState<{ give: (ok: boolean) => void } | null>(null)
  useEffect(() => onPassword(() => new Promise((give) => setAnswer({ give }))), [])
  return answer && <Ask onDone={(ok) => (setAnswer(null), answer.give(ok))} />
}
function Ask({ onDone }: { onDone: (ok: boolean) => void }) {
  const [password, setPassword] = useState('')
  const [wrong, setWrong] = useState('')
  const [busy, setBusy] = useState(false)
  const send = async () => {
    setBusy(true)
    await request('POST', '/confirm', { password }).then(() => onDone(true), (e: Error) => (setWrong(e.message), setPassword(''), setBusy(false)))
  }
  return (
    <Dialog title={t('ask')} onClose={() => onDone(false)} footer={<Button tone="primary" busy={busy} disabled={!password} onClick={() => void send()}>{t('go')}</Button>}>
      <form className="stack" onSubmit={(e) => (e.preventDefault(), password && !busy && void send())}>
        <p>{t('askText')}</p>
        <TextField label={t('password')} type="password" autoComplete="current-password" autoFocus value={password} onChange={setPassword} />
        {wrong && <p role="alert" style={{ color: 'var(--danger)' }}>{wrong}</p>}
      </form>
    </Dialog>
  )
}

/** “Safari, iPhone”: enough to tell one's own devices apart. */
export function browserName(agent: string): string {
  const find = (names: [string, RegExp][]) => names.find(([, re]) => re.test(agent))?.[0]
  const app = find([['Edge', /Edg/], ['Opera', /OPR/], ['Yandex', /YaBrowser/], ['Samsung Internet', /SamsungBrowser/], ['Firefox', /Firefox|FxiOS/], ['Chrome', /Chrome|CriOS/], ['Safari', /Safari/]])
  const on = find([['iPhone', /iPhone/], ['iPad', /iPad/], ['Android', /Android/], ['Windows', /Windows/], ['macOS', /Mac OS X/], ['ChromeOS', /CrOS/], ['Linux', /Linux/]])
  return [app, on].filter(Boolean).join(', ')
}

export function SignedIn({ admin }: { admin: boolean }) {
  const [list, setList] = useState<Signed[]>([])
  const [query, setQuery] = useState('')
  const load = () => void get<Signed[]>('/sessions').then(setList, () => {})
  useEffect(load, [useStore((s) => s.link === 'live')])
  const named = list.map((s) => ({ ...s, name: browserName(s.agent) || t('device') }))
  return (
    <Card title={t('where')} className="set-rows">
      {(list.length > MANY || query) && <SearchField value={query} onChange={setQuery} />}
      {named.filter((s) => matches(query, `${s.name} ${s.user} ${s.ip}`)).map((s) => (
        <div key={s.id} className="set-user">
          <i aria-hidden>{/iPhone|Android/.test(s.name) ? <Smartphone size={20} /> : <Monitor size={20} />}</i>
          <span className="two-line"><b>{admin ? `${s.user}: ${s.name}` : s.name}</b><small>{s.current ? t('now') : t('used', { t: ago(s.used) })} · {s.ip}</small></span>
          {!s.current && <IconButton label={t('end', { name: s.name })} onClick={() => void attempt(del(`/sessions/${s.id}`)).then(load)}><LogOut size={18} /></IconButton>}
        </div>
      ))}
    </Card>
  )
}

/** A lock or a gate was moved. */
const DOORS = ['command', 'automation', 'plugin', 'assistant', 'mcp']
/** The hub writes “Front door: lock false”. */
export function aboutText(e: Pick<Entry, 'what' | 'about'>): string {
  if (e.what === 'PUT /settings') return e.about.split(', ').map((k) => (parts as (k: string) => string | undefined)(k) ?? k).join(', ')
  const said = DOORS.includes(e.what) && /^(.*): (\w+) (.+)$/.exec(e.about)
  if (!said) return e.about
  let value: Value = said[3]!
  try { value = JSON.parse(value) as Value } catch { /* cut off: shown as it is */ }
  const cap = { id: said[2]!, name: '' } as Capability
  return `${said[1]}: ${typeof value === 'number' ? `${capInline(cap)} ${value}` : `${/_\d+$/.test(cap.id) ? `${capInline(cap)} ` : ''}${valueText(cap, value).toLowerCase()}`}`
}

const PAGE = 100
export function Journal() {
  const [list, setList] = useState<Entry[] | null>(null)
  const [query, setQuery] = useState('')
  const [end, setEnd] = useState(false)
  const last = useRef<number | undefined>(undefined)
  const load = () => attempt(get<Entry[]>(`/journal?limit=${PAGE}${last.current ? `&before=${last.current}` : ''}`)).then((next) => {
    if (!next) return
    last.current = next.at(-1)?.id ?? last.current
    setEnd(next.length < PAGE)
    setList((l) => [...(l ?? []), ...next.filter((e) => !l?.some((x) => x.id === e.id))])
  })
  const ready = useStore((s) => s.link === 'live')
  useEffect(() => { if (ready && !list) void load() }, [ready])
  if (!list) return null
  const rows = list.map((e) => ({ ...e, text: (done as (k: string) => string | undefined)(e.what) ?? e.what, more: aboutText(e) }))
  const found = rows.filter((e) => matches(query, `${e.who} ${e.text} ${e.more} ${e.ip} ${day(e.t)} ${e.ok ? '' : t('failed')}`))
  return (
    <Card title={t('journal')} className="journal">
      <p className="hint">{t('journalText')}</p>
      {(list.length > MANY || query) && <SearchField label={t('find')} value={query} onChange={setQuery} />}
      <ol className="log">
        {found.map((e) => (
          <li key={e.id} data-level={e.ok ? undefined : 'warning'}>
            <time title={ago(e.t)}>{day(e.t)}, {time(e.t)}</time>
            <span>{DOORS.includes(e.what) && <DoorOpen size={15} aria-hidden />}{e.what === 'login' && !e.ok && <LockKeyhole size={15} aria-hidden />} {e.text}{!e.ok && `: ${t('failed')}`}{e.more && <small>{localize(e.more)}</small>}</span>
            <small>{e.who === '?' ? '' : e.who}<br />{e.ip}</small>
          </li>
        ))}
      </ol>
      {!found.length && <p className="hint" role="status">{t(list.length ? 'none' : 'empty')}</p>}
      {!end && <Button className="start" onClick={() => void load()}>{t('more')}</Button>}
    </Card>
  )
}
