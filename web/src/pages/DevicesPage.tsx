import { Lightbulb, MapPinOff, Plus } from 'lucide-react'
import { AnimatePresence, motion } from 'motion/react'
import { useMemo, useState } from 'react'
import { pick, strings } from '../i18n'
import { DEVICE_KINDS } from '../lib/catalog'
import { KindIcon, canSwitch, headline, isAlarm } from '../lib/device-ui'
import { deviceWords, locate, matches } from '../lib/format'
import { go } from '../lib/router'
import { command, useStore } from '../lib/store'
import type { Device, DeviceKind } from '../lib/types'
import { Button, Empty, SearchField, Switch, spring } from '../ui'
import { DevicePanel } from './DevicePanel'

const t = strings({
  en: { title: 'Devices', find: 'Find a device', add: 'Add a device', none: 'No devices yet', noneText: 'Put a dot on the 3D house where the device stands, choose its type and connect it.', outside: 'Outside and on the land', loose: 'Not on the plan', nothing: 'Nothing matches “{q}”', toggle: '{name}: on or off' },
  ru: { title: 'Устройства', find: 'Найти устройство', add: 'Добавить устройство', none: 'Устройств пока нет', noneText: 'Поставьте точку на 3D-доме там, где стоит устройство, выберите тип и подключите его.', outside: 'Снаружи и на участке', loose: 'Не на плане', nothing: 'По запросу «{q}» ничего нет', toggle: '{name}: включить или выключить' },
})

export default function DevicesPage() {
  const { devices, home, user } = useStore()
  // A card on the home page can ask for one kind only.
  const [q, setQ] = useState(() => { const kind = new URLSearchParams(location.search).get('kind') as DeviceKind | null; return kind && DEVICE_KINDS[kind] ? pick(DEVICE_KINDS[kind]) : '' })
  const [open, setOpen] = useState<string | null>(null)
  const groups = useMemo(() => {
    const map = new Map<string, { title: string; order: number; list: Device[] }>()
    for (const d of Object.values(devices)) {
      const at = locate(home, d.id)
      const title = at ? (at.room?.name ?? t('outside')) : t('loose')
      if (!matches(q, `${deviceWords(d, home)} ${title}`)) continue
      const level = at ? home!.levels.indexOf(at.level) : 99
      const key = at?.room?.id ?? title
      const g = map.get(key) ?? { title, order: at?.room ? level : at ? 50 : 99, list: [] }
      g.list.push(d)
      map.set(key, g)
    }
    return [...map.entries()].sort((a, b) => a[1].order - b[1].order || a[1].title.localeCompare(b[1].title))
  }, [devices, home, q])
  const total = Object.keys(devices).length
  return (
    <div className={`with-panel ${open ? 'open' : ''}`}>
      <div className="page-in">
        <header className="page-head"><h1>{t('title')}</h1>{user?.admin && total > 0 && <Button tone="primary" icon={<Plus size={18} />} onClick={() => go('/?place=')}>{t('add')}</Button>}</header>
        {(total > 6 || q) && <SearchField label={t('find')} value={q} onChange={setQ} />}
        {!total && <Empty icon={<Lightbulb size={32} strokeWidth={1.25} />} title={t('none')}><p>{t('noneText')}</p>{user?.admin && <Button tone="primary" onClick={() => go('/?place=')}>{t('add')}</Button>}</Empty>}
        {total > 0 && !groups.length && <p className="hint">{t('nothing', { q })}</p>}
        {groups.map(([key, g]) => (
          <section key={key} className="room-group">
            <h2>{g.title === t('loose') && <MapPinOff size={16} aria-hidden />}{g.title}</h2>
            <ul className="device-grid">
              {g.list.sort((a, b) => a.name.localeCompare(b.name)).map((d) => {
                const on = !!canSwitch(d) && d.state.on === true
                return (
                  <motion.li key={d.id} layout="position" transition={spring} className="device-tile" data-on={on} data-offline={!d.online} data-alarm={isAlarm(d)}>
                    <button type="button" onClick={() => setOpen(d.id)}><i className="kind" data-on={on}><KindIcon kind={d.kind} /></i><span className="two-line"><b>{d.name}</b><small className="num">{headline(d)}</small></span></button>
                    {canSwitch(d) && <Switch label={t('toggle', { name: d.name })} checked={on} disabled={!d.online} onChange={(v) => void command(d.id, 'on', v)} />}
                  </motion.li>
                )
              })}
            </ul>
          </section>
        ))}
      </div>
      <AnimatePresence>{open && <DevicePanel key={open} id={open} onClose={() => setOpen(null)} />}</AnimatePresence>
    </div>
  )
}
