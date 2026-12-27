import { CircleCheck, CircleDashed, Copy, Smartphone, Trash2, Unlink, UserRoundPlus } from 'lucide-react'
import { useEffect, useState } from 'react'
import { strings } from '../i18n'
import { localize } from '../i18n/server'
import { del, get, post, type Person } from '../lib/api'
import { ago, day, time } from '../lib/format'
import { phoneKey, sayHere, setPhoneKey } from '../lib/phone'
import { attempt, saveSettings, toast, useStore } from '../lib/store'
import { publicUrl } from './certificate'
import { FaceFields } from './faces'
import { Button, Card, Confirm, Dialog, Segmented, SelectField, Switch, SwitchRow, TextField } from '../ui'

const t = strings({
  en: { who: 'Who is home', add: 'Add a person', home: 'Home', away: 'Away', unknown: 'No signal yet', since: 'since {t}', edit: 'Person', name: 'Name', save: 'Save', next: 'Next', remove: 'Remove', removeText: '{name} and their arrival history will be deleted.', phone: 'Phone', phoneHint: 'The phone itself tells the hub that it is home. Its Wi-Fi address may be random and change, that does not matter. Scenarios open doors and gates only once the phone has reported by itself.', sleeping: 'Arrivals by phone are switched off for this home. An administrator can switch them on under “Who is home”.', foreign: 'This phone was linked from another account. Its address is shown only there.', link: 'Link a phone', unlink: 'Unlink the phone', unlinkText: '{name} will be marked by hand until a phone is linked again.', heard: 'The hub knows this phone', silent: 'The hub has not heard from this phone yet', this: 'It is the phone I am holding', thisHint: 'Every time the app is opened at home, the hub recognises it.', auto: 'Without opening the app', autoHint: 'Let the phone open this address by itself when it joins the home Wi-Fi. Keep the address to yourself: it stands for {name}.', onPhone: 'This is easiest on the phone itself: open the hub there and come back to this window.', copy: 'Copy the address', copied: 'Copied', address: 'Address for the phone', ios: 'iPhone: Shortcuts → Automation → Wi-Fi, choose the home network and let it run without asking. Add the action “Get Contents of URL” and paste the address.', android: 'Android: in an automation app such as Tasker or MacroDroid, choose “Wi-Fi connected” to the home network and an HTTP request to this address.', enable: 'Notice arrivals by phone', enableHint: 'Off by default. Stays on this hub.', awayAfter: 'Count as away after', minutes: '{n} minutes', arrived: '{name} came home', left: '{name} left', by_phone: 'phone', by_wifi: 'Wi-Fi', by_manual: 'by hand', by_face: 'face', log: 'Arrivals and departures', empty: 'Add the people who live here to see who is home and to use it in automations.', nothing: 'Nothing recorded yet', mark: '{name} is home' },
  ru: { who: 'Кто дома', add: 'Добавить человека', home: 'Дома', away: 'Не дома', unknown: 'Сигнала ещё не было', since: 'с {t}', edit: 'Человек', name: 'Имя', save: 'Сохранить', next: 'Дальше', remove: 'Удалить', removeText: '{name} и история приходов будут удалены.', phone: 'Телефон', phoneHint: 'Телефон сам сообщает хабу, что он дома. Его адрес в Wi-Fi может быть случайным и меняться, это не мешает. Двери и ворота сценарии открывают, только когда телефон сам дал о себе знать.', sleeping: 'Приход по телефону в этом доме выключен. Администратор включает его в карточке «Кто дома».', foreign: 'Этот телефон привязали из другой учётной записи. Его адрес виден только там.', link: 'Привязать телефон', unlink: 'Отвязать телефон', unlinkText: '{name}: пока телефон не привязан снова, отмечать придётся вручную.', heard: 'Хаб знает этот телефон', silent: 'Телефон ещё ни разу не дал о себе знать', this: 'Это телефон, который у меня в руках', thisHint: 'Каждый раз, когда приложение открывают дома, хаб узнаёт этот телефон.', auto: 'Не открывая приложение', autoHint: 'Пусть телефон сам открывает этот адрес, когда подключается к домашнему Wi-Fi. Никому не показывайте его: он действует от имени «{name}».', onPhone: 'Проще всего настроить это на самом телефоне: откройте там хаб и вернитесь в это окно.', copy: 'Скопировать адрес', copied: 'Скопировано', address: 'Адрес для телефона', ios: 'iPhone: «Команды» → «Автоматизация» → Wi-Fi, выберите домашнюю сеть и запуск без подтверждения. Добавьте действие «Получить содержимое URL» и вставьте адрес.', android: 'Android: в приложении автоматизации, например Tasker или MacroDroid, выберите событие «Подключение к Wi-Fi» с домашней сетью и HTTP-запрос на этот адрес.', enable: 'Замечать приход по телефону', enableHint: 'По умолчанию выключено. Данные не покидают хаб.', awayAfter: 'Считать ушедшим через', minutes: '{n} минут', arrived: '{name}: приход', left: '{name}: уход', by_phone: 'телефон', by_wifi: 'Wi-Fi', by_manual: 'вручную', by_face: 'лицо', log: 'Приходы и уходы', empty: 'Добавьте тех, кто здесь живёт: будет видно, кто дома, и это можно использовать в сценариях.', nothing: 'Пока ничего не записано', mark: '{name}: дома' },
})

export function Avatar({ person, size = 40 }: { person: Pick<Person, 'name' | 'color' | 'home'>; size?: number }) {
  return <span className="avatar" data-away={person.home === false} style={{ width: size, height: size, fontSize: size * 0.42, background: `var(--p${(person.color % 6) + 1})` }} aria-hidden>{[...person.name.trim()][0]?.toUpperCase()}</span>
}

export function PeopleCard() {
  const { people, settings, user } = useStore()
  const [edit, setEdit] = useState<Person | 'new' | null>(null)
  const presence = settings?.presence
  const foreign = (p: Person) => !user?.admin && !!p.phone && !p.phone.mine, mark = (p: Person, home: boolean) => void attempt(post(`/people/${p.id}/presence`, { home }))
  return (
    <Card title={t('who')} actions={user?.admin && <Button tone="quiet" icon={<UserRoundPlus size={18} />} onClick={() => setEdit('new')}>{t('add')}</Button>}>
      {people.length ? (
        <ul className="people">
          {people.map((p) => (
            <li key={p.id}>
              <button type="button" className="person" onClick={() => setEdit(p)}>
                <Avatar person={p} />
                <span className="two-line"><b>{p.name}</b><small>{p.home === null ? t('unknown') : `${p.home ? t('home') : t('away')}, ${t('since', { t: Date.now() - p.since! < 86_400_000 ? time(p.since!) : day(p.since!) })}`}</small></span>
              </button>
              {p.home === null && !(foreign(p)) ? <Segmented label={t('mark', { name: p.name })} value="" options={[['home', t('home')], ['away', t('away')]]} onChange={(v) => mark(p, v === 'home')} />
                : <Switch label={t('mark', { name: p.name })} disabled={foreign(p)} checked={p.home === true} onChange={(home) => mark(p, home)} />}
            </li>
          ))}
        </ul>
      ) : <p className="hint">{t('empty')}</p>}
      {presence && user?.admin && people.length > 0 && (
        <>
          <SwitchRow label={t('enable')} hint={t('enableHint')} checked={presence.enabled} onChange={(enabled) => void saveSettings({ presence: { ...presence, enabled } })} />
          {presence.enabled && <SelectField label={t('awayAfter')} value={String(presence.awayAfterMin)} options={[5, 10, 15, 30, 60].map((n) => [String(n), t('minutes', { n })] as const)} onChange={(v) => void saveSettings({ presence: { ...presence, awayAfterMin: Number(v) } })} />}
        </>
      )}
      {edit && <EditPerson person={edit === 'new' ? null : edit} onClose={() => setEdit(null)} />}
    </Card>
  )
}

function EditPerson({ person: given, onClose }: { person: Person | null; onClose: () => void }) {
  const { people, user } = useStore()
  const [made, setMade] = useState('')
  const person = given ?? people.find((p) => p.id === made) ?? null
  const [name, setName] = useState(person?.name ?? '')
  const [removing, setRemoving] = useState(false)
  const [busy, setBusy] = useState(false)
  const save = async () => {
    setBusy(true)
    const r = await attempt(post<{ id: string }>('/people', { id: person?.id ?? '', name, color: person?.color ?? people.length % 6 }))
    setBusy(false)
    if (r) person ? onClose() : setMade(r.id)
  }
  if (removing && person) return <Confirm title={t('remove')} text={t('removeText', { name: person.name })} action={t('remove')} onClose={() => setRemoving(false)} onYes={() => (void attempt(del(`/people/${person.id}`)), onClose())} />
  return (
    <Dialog title={user?.admin ? t('edit') : name} onClose={onClose} footer={user?.admin && <>{person && <Button tone="danger" icon={<Trash2 size={18} />} onClick={() => setRemoving(true)}>{t('remove')}</Button>}<Button tone="primary" disabled={!name.trim() || busy || (!!made && !person)} onClick={() => void save()}>{t(person ? 'save' : 'next')}</Button></>}>
      <div className="stack">
        {user?.admin && <TextField label={t('name')} value={name} onChange={setName} maxLength={60} autoFocus={!given} />}
        {person && <PhoneFields id={person.id} />}
        {person && user?.admin && <FaceFields person={person} />}
      </div>
    </Dialog>
  )
}

function PhoneFields({ id }: { id: string }) {
  const { people, settings, status, user } = useStore()
  const person = people.find((p) => p.id === id), linked = !!person?.phone, own = !!person?.phone?.mine
  const [key, setKey] = useState<string | null>(null)
  const [mine, setMine] = useState(phoneKey)
  const [asking, setAsking] = useState(false)
  const touch = matchMedia('(pointer: coarse)').matches
  // Asking for the key of a linked phone gives the same one again.
  const link = () => attempt(post<{ key: string }>(`/people/${id}/phone`)).then((r) => (r && setKey(r.key), !!r))
  const live = useStore((s) => s.link === 'live')
  // Unlinked elsewhere, it gets another one when it is linked again, and that may have happened while nobody told this page.
  useEffect(() => { if (!own) setKey(null); else if (live) void link() }, [own, live])
  if (!person) return null
  const start = async () => {
    if (!(await link())) return
    const presence = settings?.presence
    if (presence && !presence.enabled && user?.admin) await saveSettings({ presence: { ...presence, enabled: true } })
  }
  // A phone finds the hub the way this page was opened, unless that was from the hub itself.
  const host = /^(localhost|127\.|\[::1)/.test(location.hostname) ? status?.host : location.hostname
  // Most phones refuse the hub's own certificate, so without a public name it is asked for only where nothing else is accepted.
  const base = status?.publicName || settings?.httpsOnly ? publicUrl(status?.publicName ?? host!, status?.httpsPort) : `http://${host}${(status?.httpPort ?? 80) === 80 ? '' : `:${status?.httpPort}`}/`
  const address = key && `${base}api/here/${key}`
  const copy = (e: React.MouseEvent<HTMLElement>) => {
    // The clipboard of the browser works only over HTTPS, this one everywhere.
    e.currentTarget.parentElement!.querySelector('input')!.select()
    if (document.execCommand('copy')) toast(t('copied'))
  }
  return (
    <section className="stack">
      <div><h3>{t('phone')}</h3><p className="hint">{t('phoneHint')}</p></div>
      {!linked ? <Button className="start" icon={<Smartphone size={18} />} onClick={() => void start()}>{t('link')}</Button> : (own ? address : true) && (
        <>
          <p className="status-line" data-tone={person.phone!.seen ? 'calm' : ''}>{person.phone!.seen ? <CircleCheck size={20} aria-hidden /> : <CircleDashed size={20} aria-hidden />}{t(person.phone!.seen ? 'heard' : 'silent')}</p>
          {settings && !settings.presence.enabled && <p className="hint" role="status">{t('sleeping')}</p>}
          {!own && <p className="hint">{t('foreign')}</p>}
          {own && (touch || mine === key) && <SwitchRow label={t('this')} hint={t('thisHint')} checked={mine === key} onChange={(on) => (setPhoneKey(on ? key : null, user?.id), setMine(on ? key : null), void sayHere().then((e) => e && toast(localize(e), 'error')))} />}
          {own && address && <details className="fine" open={!person.phone!.seen}>
            <summary>{t('auto')}</summary>
            <div className="stack">
              <p className="hint">{t('autoHint', { name: person.name })}</p>
              {!touch && <p className="hint">{t('onPhone')}</p>}
              <TextField label={t('address')} value={address} readOnly onChange={() => {}} onFocus={(e) => e.target.select()} />
              <Button className="start" icon={<Copy size={18} />} onClick={copy}>{t('copy')}</Button>
              <p className="hint">{t('ios')}</p>
              <p className="hint">{t('android')}</p>
            </div>
          </details>}
          {(own || user?.admin) && <Button className="start" tone="quiet" icon={<Unlink size={18} />} onClick={() => setAsking(true)}>{t('unlink')}</Button>}
        </>
      )}
      {asking && <Confirm title={t('unlink')} text={t('unlinkText', { name: person.name })} action={t('unlink')} onClose={() => setAsking(false)} onYes={() => void attempt(del(`/people/${id}/phone`)).then((ok) => { if (!ok) return; if (mine === key) setPhoneKey(null), setMine(null); setKey(null) })} />}
    </section>
  )
}

export function PresenceLog() {
  const people = useStore((s) => s.people)
  const [log, setLog] = useState<{ personId: string; t: number; home: boolean; source: NonNullable<Person['source']> }[] | null>(null)
  const live = useStore((s) => s.link === 'live')
  useEffect(() => {
    // The answer to an earlier question may come last.
    let last = true
    void get<NonNullable<typeof log>>('/presence?limit=60').then((l) => last && setLog(l), () => last && setLog((l) => l ?? []))
    return () => { last = false }
  }, [people, live])
  if (!log || !people.length) return null
  return (
    <Card title={t('log')}>
      {log.length ? (
        <ol className="log">{log.map((e) => { const p = people.find((p) => p.id === e.personId); return p && <li key={`${e.personId}${e.t}`}><time title={ago(e.t)}>{day(e.t)}, {time(e.t)}</time><span>{t(e.home ? 'arrived' : 'left', { name: p.name })}</span><small>{t(`by_${e.source}`)}</small></li> })}</ol>
      ) : <p className="hint">{t('nothing')}</p>}
    </Card>
  )
}
