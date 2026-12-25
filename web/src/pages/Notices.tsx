import { Bell, Check, MapPin } from 'lucide-react'
import { useEffect, useState } from 'react'
import { strings } from '../i18n'
import { get, post, type Notice } from '../lib/api'
import { day, locate, matches, time, told } from '../lib/format'
import { attempt, useStore } from '../lib/store'
import type { Id } from '../lib/types'
import { Button, Dialog, Empty, MANY, SearchField } from '../ui'
import { FootageById, smallOf } from './footage'

const t = strings({
  en: { notices: 'Notifications', none: 'Nothing has happened yet', noneText: 'Alarms, open doors and messages from your automations will appear here.', read: 'Mark all as read', allow: 'Show on this device', locked: 'The text and the picture of the camera also show while the screen is locked.', show: 'Show what the camera saw', find: 'What happened, where, which day', nothing: 'Nothing found', visit: 'Show in the house', loose: 'not on the plan yet' },
  ru: { notices: 'Уведомления', none: 'Пока ничего не случилось', noneText: 'Здесь появятся тревоги, открытые двери и сообщения ваших сценариев.', read: 'Отметить прочитанными', allow: 'Показывать на этом устройстве', locked: 'Текст и снимок камеры видны и на заблокированном экране.', show: 'Показать, что увидела камера', find: 'Что случилось, где, в какой день', nothing: 'Ничего не найдено', visit: 'Показать в доме', loose: 'ещё не на плане' },
})

/** What the bell opens, over whatever is on the screen. `onVisit` goes to the device a message is about. */
export function Notices({ onClose, onVisit }: { onClose: () => void; onVisit: (device: Id) => void }) {
  const { unread, devices, home } = useStore()
  const [list, setList] = useState<Notice[] | null>(null), [query, setQuery] = useState('')
  const [shown, setShown] = useState<number | null>(null), [lost, setLost] = useState<number[]>([])
  const [asked, setAsked] = useState('Notification' in window ? Notification.permission : 'denied')
  useEffect(() => void attempt(get<Notice[]>('/notifications?limit=500')).then((l) => l && setList(l)), [unread])
  const read = () => void attempt(post('/notifications/read')).then((ok) => ok && useStore.setState({ unread: 0 }))
  const allow = asked === 'default' && isSecureContext && <Button icon={<Bell size={18} />} onClick={() => void Notification.requestPermission().then(setAsked)}>{t('allow')}</Button>
  const found = (list ?? []).map((n) => ({ ...n, ...told(n, devices, home), when: `${day(n.t)}, ${time(n.t)}` })).filter((n) => matches(query, `${n.title} ${n.text} ${n.place} ${n.when}`))
  return (
    <Dialog title={t('notices')} onClose={onClose} footer={(unread > 0 || allow) && <>{allow}{unread > 0 && <Button tone="primary" icon={<Check size={18} />} onClick={read}>{t('read')}</Button>}</>}>
      {list && list.length > MANY && <SearchField label={t('find')} value={query} onChange={setQuery} />}
      {allow && <p className="hint">{t('locked')}</p>}
      {list && (list.length
        ? <ol className="log notices">{found.map((n) => {
          const there = !!n.deviceId && !!devices[n.deviceId], where = [n.text, there && !locate(home, n.deviceId!) ? t('loose') : n.place].filter(Boolean).join(' · ')
          const what = <><b>{n.title}</b>{where && <small>{there && <MapPin size={13} aria-hidden />}{where}</small>}</>
          return (
            <li key={n.id} data-unread={!n.read} data-level={n.level}>
              <time>{n.when}</time>
              {there ? <button type="button" className="notice-go" title={t('visit')} onClick={() => onVisit(n.deviceId!)}>{what}</button> : <span>{what}</span>}
              {n.footage && !lost.includes(n.footage) && <button type="button" className="seen-mini" aria-label={t('show')} onClick={() => setShown(n.footage)}><img src={smallOf({ id: n.footage })} alt="" loading="lazy" onError={() => setLost((l) => [...l, n.footage!])} /></button>}
            </li>
          )
        })}</ol>
        : <Empty icon={<Bell size={36} strokeWidth={1.25} />} title={t('none')}><p>{t('noneText')}</p></Empty>)}
      {!!list?.length && !found.length && <p className="hint" role="status">{t('nothing')}</p>}
      {shown !== null && <FootageById id={shown} onClose={() => setShown(null)} />}
    </Dialog>
  )
}
