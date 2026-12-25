import { CalendarDays, ChevronLeft, ChevronRight, Film, Image as Photo, Play, X } from 'lucide-react'
import { Fragment, memo, useEffect, useMemo, useRef, useState } from 'react'
import { strings } from '../i18n'
import { get, type Footage } from '../lib/api'
import { dayName, dayOf, dayRange, pairsFor } from '../lib/footage'
import { capName, day, placeOf, time } from '../lib/format'
import { attempt, useStore } from '../lib/store'
import type { Id } from '../lib/types'
import { Button, Card, IconButton, MANY, SearchField, Segmented } from '../ui'

const t = strings({
  en: { title: 'What the cameras noticed', find: 'Camera, room, person, vehicle', day: 'Day', anyDay: 'All days', nothing: 'Nothing found', none: 'When a camera notices a person, a vehicle or something moving, its photo and short video appear here.', earlier: 'Earlier', seen: 'Noticed', view: 'Show', photo: 'Photo', clip: 'Video', next: 'Next', prev: 'Previous', close: 'Close', gone: 'This recording is gone' },
  ru: { title: 'Что заметили камеры', find: 'Камера, комната, человек, машина', day: 'День', anyDay: 'Все дни', nothing: 'Ничего не найдено', none: 'Когда камера заметит человека, машину или движение, здесь появятся её фото и короткое видео.', earlier: 'Раньше', seen: 'Замечено', view: 'Показать', photo: 'Фото', clip: 'Видео', next: 'Следующее', prev: 'Предыдущее', close: 'Закрыть', gone: 'Этой записи больше нет' },
})

const PAGE = 100
export const fileOf = (f: Pick<Footage, 'id'>, ext: 'jpg' | 'mp4') => `/api/footage/${f.id}.${ext}`
/** For lists: a few kilobytes instead of the camera's own photo. */
export const smallOf = (f: Pick<Footage, 'id'>) => fileOf(f, 'jpg') + '?small=1'
const what = (f: Footage) => capName({ id: f.label })

/** Newest first, a part at a time, with whatever is noticed while the page is open. The hub does the searching: the page never has them all. */
function useFootage({ device, query = '', date = '' }: { device?: Id; query?: string; date?: string }) {
  const [words, setWords] = useState('')
  // Devices change with every reading, so they are followed only while somebody searches.
  const seen = useStore((s) => s.seen), home = useStore((s) => s.home), devices = useStore((s) => (words ? s.devices : null))
  useEffect(() => {
    const timer = setTimeout(() => setWords(query.trim()), 250)
    return () => clearTimeout(timer)
  }, [query])
  const pairs = useMemo(() => (devices ? JSON.stringify(pairsFor(words, devices, home)) : ''), [words, devices, home])
  const ask = useMemo(() => {
    const [from, to] = date ? dayRange(date) : []
    return new URLSearchParams({ limit: String(PAGE), ...(device && { device }), ...(pairs && { pairs }), ...(from && { from: String(from), to: String(to) }) }).toString()
  }, [device, pairs, date])
  const [known, setKnown] = useState<{ ask: string; list: Footage[]; more: boolean } | null>(null)
  const latest = useRef(ask), busy = useRef('')
  latest.current = ask
  const load = (before?: number) => {
    const url = `/footage?${ask}${before ? `&before=${before}` : ''}`
    if (busy.current === url) return
    busy.current = url
    void attempt(get<Footage[]>(url)).then((l) => {
      if (busy.current === url) busy.current = ''
      // Another word was typed meanwhile.
      if (l && latest.current === ask) setKnown((k) => ({ ask, list: [...(before && k?.ask === ask ? k.list : []), ...l], more: l.length === PAGE }))
    })
  }
  useEffect(() => { load() }, [ask])
  const list = useMemo(() => {
    const all = new Map((known?.list ?? []).map((f) => [f.id, f])), wanted = pairs && new Set(JSON.parse(pairs) as string[])
    for (const f of seen) if ((!device || f.deviceId === device) && (!wanted || wanted.has(`${f.deviceId} ${f.label}`)) && (!date || dayOf(f.t) === date)) all.set(f.id, f)
    return [...all.values()].sort((a, b) => b.id - a.id)
  }, [known, seen, device, pairs, date])
  return { list, ask: known?.ask, ready: !!known, earlier: known?.more && known.ask === ask ? () => load(known.list.at(-1)!.id) : undefined }
}

let inView: IntersectionObserver | undefined
/** A photo is asked for only while its place is in view, and let go of when somebody scrolls on before it has come. The browser's own
 * lazy loading keeps hundreds of them waiting in line, and the next part of the list behind them. */
function whenSeen(img: HTMLImageElement) {
  inView ??= new IntersectionObserver((all) => {
    for (const { target, isIntersecting } of all) {
      const img = target as HTMLImageElement
      if (!isIntersecting) { if (!img.complete) img.removeAttribute('src') } else if (!img.hasAttribute('src')) img.src = img.dataset.src!
    }
  }, { scrollMargin: '300px' } as IntersectionObserverInit)
  inView.observe(img)
  return () => inView!.unobserve(img)
}

const Shot = memo(function Shot({ f, named, onOpen }: { f: Footage; named?: boolean; onOpen: (id: number) => void }) {
  const camera = useStore((s) => s.devices[f.deviceId]?.name), guard = useStore((s) => s.user?.guard)
  return (
    <button type="button" className="seen" aria-label={`${t('view')}: ${what(f)}, ${camera ?? ''}, ${day(f.t)} ${time(f.t)}`} onClick={() => onOpen(f.id)}>
      <span className="shot">
        {/* A guard's request for a video goes into the journal as watched, so none is made for a small picture. */}
        {f.photo ? <img ref={whenSeen} data-src={smallOf(f)} alt="" /> : guard ? <p><Film size={22} aria-hidden /></p> : <video src={fileOf(f, 'mp4') + '#t=1'} preload="metadata" muted playsInline />}
        {f.clip && <i><Play size={14} fill="currentColor" /></i>}
      </span>
      {/* In the long list the day stands above. */}
      <span><b>{what(f)}</b><small>{named ? [time(f.t), camera].filter(Boolean).join(' · ') : `${day(f.t)}, ${time(f.t)}`}</small></span>
    </button>
  )
})

/** Asks for the next part by itself before the end comes into view; the button is for whoever goes by keyboard. */
function Earlier({ count, onLoad }: { count: number; onLoad: () => void }) {
  const ref = useRef<HTMLDivElement>(null), call = useRef(onLoad)
  call.current = onLoad
  useEffect(() => {
    const el = ref.current!, watch = new IntersectionObserver(([e]) => { if (e!.isIntersecting) call.current() }, { root: el.parentElement, rootMargin: '600px' })
    watch.observe(el)
    return () => watch.disconnect()
  }, [count])
  return <div ref={ref} className="seen-more"><Button onClick={onLoad}>{t('earlier')}</Button></div>
}

/** The last visits one camera has seen, in its own panel. */
export function FootageStrip({ device }: { device: Id }) {
  const { list, earlier } = useFootage({ device }), [open, setOpen] = useState<number | null>(null)
  if (!list.length) return null
  return (
    <section className="seen-strip" aria-label={t('title')}>
      <b>{t('seen')}</b>
      <div>{list.map((f) => <Shot key={f.id} f={f} onOpen={setOpen} />)}{earlier && <Earlier count={list.length} onLoad={earlier} />}</div>
      {open !== null && <Viewer list={list} id={open} earlier={earlier} onTurn={setOpen} onClose={() => setOpen(null)} />}
    </section>
  )
}

export function FootageCard() {
  const [query, setQuery] = useState(''), [date, setDate] = useState(''), [open, setOpen] = useState<number | null>(null)
  const { list, ask, ready, earlier } = useFootage({ query, date }), grid = useRef<HTMLDivElement>(null)
  useEffect(() => { grid.current?.scrollTo({ top: 0 }) }, [ask])
  const days = useMemo(() => {
    const all = new Map<string, Footage[]>()
    for (const f of list) { const d = dayOf(f.t); all.set(d, [...(all.get(d) ?? []), f]) }
    return [...all]
  }, [list])
  if (!ready) return null
  const asked = !!query.trim() || !!date
  return (
    <Card title={t('title')}>
      {(list.length > MANY || asked) && (
        <div className="seen-find">
          <SearchField label={t('find')} value={query} onChange={setQuery} />
          <span className="search"><CalendarDays size={18} aria-hidden /><input type="date" aria-label={t('day')} title={t('day')} max={dayOf(Date.now())} value={date} onChange={(e) => setDate(e.target.value)} />{date && <IconButton label={t('anyDay')} onClick={() => setDate('')}><X size={18} /></IconButton>}</span>
        </div>
      )}
      {days.length > 0 && <div className="seen-grid" ref={grid}>{days.map(([d, l]) => <Fragment key={d}><h3>{dayName(l[0]!.t)}</h3>{l.map((f) => <Shot key={f.id} f={f} named onOpen={setOpen} />)}</Fragment>)}{earlier && <Earlier count={list.length} onLoad={earlier} />}</div>}
      {!list.length && <p className="hint" role="status">{t(asked ? 'nothing' : 'none')}</p>}
      {open !== null && <Viewer list={list} id={open} earlier={earlier} onTurn={setOpen} onClose={() => setOpen(null)} />}
    </Card>
  )
}

/** One visit known only by its number: from a notification or from the house. */
export function FootageById({ id, onClose }: { id: number; onClose: () => void }) {
  const [f, setF] = useState<Footage | null>(null), [gone, setGone] = useState(false)
  useEffect(() => void attempt(get<Footage[]>(`/footage?limit=1&before=${id + 1}`)).then((l) => (l?.[0]?.id === id ? setF(l[0]) : setGone(true))), [id])
  return f ? <Viewer list={[f]} id={id} onTurn={() => {}} onClose={onClose} /> : gone ? <Viewer list={[]} id={id} onTurn={() => {}} onClose={onClose} /> : null
}

function Viewer({ list, id, earlier, onTurn, onClose }: { list: Footage[]; id: number; /** There are more behind the last one. */ earlier?: () => void; onTurn: (id: number) => void; onClose: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null), [still, setStill] = useState(false)
  useEffect(() => dialog.current?.showModal(), [])
  const at = list.findIndex((f) => f.id === id), f = list[at], newer = list[at - 1], older = list[at + 1]
  const camera = useStore((s) => (f ? s.devices[f.deviceId]?.name : undefined)), place = useStore((s) => (f && camera ? placeOf(s.home, { id: f.deviceId, name: camera }) : ''))
  useEffect(() => { if (at >= list.length - 3) earlier?.() }, [at, list.length])
  const turn = (to?: Footage) => to && onTurn(to.id)
  return (
    <dialog ref={dialog} className="full-camera" aria-label={f ? `${what(f)}, ${camera ?? ''}` : t('gone')} onCancel={(e) => (e.preventDefault(), onClose())}
      onKeyDown={(e) => { if (!(e.target instanceof HTMLVideoElement)) turn(e.key === 'ArrowLeft' ? newer : e.key === 'ArrowRight' ? older : undefined) }}>
      {!f ? <p className="full-gone">{t('gone')}</p>
        : f.clip && !(still && f.photo) ? <video key={f.id} src={fileOf(f, 'mp4')} {...(f.photo && { poster: fileOf(f, 'jpg') })} autoPlay muted loop playsInline controls />
        : <div className="shot"><img src={fileOf(f, 'jpg')} alt={`${what(f)}, ${camera ?? ''}`} /></div>}
      <header>
        <span>{f && <span className="full-name"><b>{what(f)}</b><small>{[camera, place, `${day(f.t)}, ${time(f.t)}`].filter(Boolean).join(' · ')}</small></span>}</span>
        <span>
          {f?.photo && f.clip && <Segmented label={t('view')} value={still ? 'photo' : 'clip'} onChange={(v) => setStill(v === 'photo')} options={[['clip', <><Film size={16} /><span className="wide-only">{t('clip')}</span></>, t('clip')], ['photo', <><Photo size={16} /><span className="wide-only">{t('photo')}</span></>, t('photo')]] as const} />}
          <IconButton label={t('close')} onClick={onClose}><X size={24} /></IconButton>
        </span>
      </header>
      {newer && <IconButton className="full-turn" label={t('prev')} onClick={() => turn(newer)}><ChevronLeft size={26} /></IconButton>}
      {older && <IconButton className="full-turn is-next" label={t('next')} onClick={() => turn(older)}><ChevronRight size={26} /></IconButton>}
    </dialog>
  )
}
