import { Camera, ShieldCheck, TriangleAlert } from 'lucide-react'
import { useState } from 'react'
import { strings } from '../i18n'
import { actionIcon, GUARDS, KindIcon, headline, isAlarm, isOpen, mainAction } from '../lib/device-ui'
import { actionText, placeOf } from '../lib/format'
import { insightText, useInsights } from '../lib/insights'
import { command, useStore } from '../lib/store'
import type { Device } from '../lib/types'
import { Button, Card } from '../ui'
import { FullCamera, Snapshots } from './CameraView'
import { FacesCard } from './faces'
import { FootageCard } from './footage'
import { PeopleCard, PresenceLog } from './people'

const t = strings({
  en: { title: 'Security', cameras: 'Cameras', openings: 'Doors, windows and sensors', calm: 'Everything is closed and quiet', open: 'Open now: {n}', alarm: 'Needs attention', watch: 'Watch {name}', noSensors: 'Gates and door, window, motion, leak and smoke sensors will appear here.' },
  ru: { title: 'Охрана', cameras: 'Камеры', openings: 'Двери, окна и датчики', calm: 'Всё закрыто и спокойно', open: 'Сейчас открыто: {n}', alarm: 'Требует внимания', watch: 'Смотреть: {name}', noSensors: 'Здесь появятся ворота и датчики дверей, окон, движения, протечки и дыма.' },
})

export default function SecurityPage() {
  const { devices, home } = useStore()
  const { admin, guard } = useStore((s) => s.user) ?? {}
  const [watching, setWatching] = useState<Device | null>(null)
  const insights = useInsights().filter((i) => i.level !== 'info')
  const all = Object.values(devices)
  const cameras = all.filter((d) => d.capabilities.some((c) => c.type === 'stream')).sort((a, b) => a.name.localeCompare(b.name))
  const guards = all.filter((d) => GUARDS.includes(d.kind)).sort((a, b) => Number(isOpen(b)) - Number(isOpen(a)) || a.name.localeCompare(b.name))
  const open = guards.filter(isOpen).length, alarm = guards.some(isAlarm)
  return (
    <div className="page-in">
      <h1>{t('title')}</h1>
      {guards.length > 0 && <p className="status-line" data-tone={alarm ? 'alarm' : open ? 'open' : 'calm'}>{alarm ? <TriangleAlert size={22} /> : <ShieldCheck size={22} />}{alarm ? t('alarm') : open ? t('open', { n: open }) : t('calm')}</p>}
      {cameras.length > 0 && <section className="cameras" aria-label={t('cameras')}>{cameras.map((d) => <button key={d.id} type="button" aria-label={t('watch', { name: d.name })} onClick={() => setWatching(d)}><Snapshots device={d} every={5000} /><span><Camera size={16} aria-hidden />{d.name}</span></button>)}</section>}
      {cameras.length > 0 && <FootageCard />}
      <div className="columns">
        {!guard && <PeopleCard />}
        {admin && <FacesCard />}
        <Card title={t('openings')}>
          {guards.length ? <ul className="guards">{guards.map((d) => { const place = placeOf(home, d), act = d.kind === 'gate' && d.online && !guard ? mainAction(d) : undefined, Icon = act && actionIcon(act.name); return <li key={d.id} data-open={isOpen(d)} data-offline={!d.online}><KindIcon kind={d.kind} /><span className="two-line"><b>{d.name}</b>{place && <small>{place}</small>}</span><span>{headline(d)}</span>{act && Icon && <Button icon={<Icon size={18} />} aria-label={`${d.name}: ${actionText(act.name)}`} onClick={() => void command(d.id, act.cap, act.name)}>{actionText(act.name)}</Button>}</li> })}</ul> : <p className="hint">{t('noSensors')}</p>}
          {insights.length > 0 && <ul className="tips">{insights.map((i) => <li key={i.code + i.deviceId} data-level={i.level}><TriangleAlert size={18} aria-hidden /><span>{insightText(i, devices)}</span></li>)}</ul>}
        </Card>
        {!guard && <PresenceLog />}
      </div>
      {watching && <FullCamera device={watching} onClose={() => setWatching(null)} />}
    </div>
  )
}
