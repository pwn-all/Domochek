import { ImagePlus, Trash2 } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { strings } from '../i18n'
import { localize } from '../i18n/server'
import { del, get, post, type Person, type Settings } from '../lib/api'
import { go } from '../lib/router'
import { attempt, saveSettings, toast, useStore } from '../lib/store'
import { Button, Card, SelectField, SwitchRow } from '../ui'

const t = strings({
  en: { title: 'Faces at the door', enable: 'Recognise faces on cameras', hint: 'Everything is worked out on this hub: pictures are not stored and not sent anywhere. Switching it on downloads two models (39 MB) once.', downloading: 'Downloading and preparing the models…', ready: 'Working', nobody: 'Nobody can be recognised yet. Open a person above and add photos of their face.', cameras: 'What the cameras see', off: 'Does not look for faces', in: 'People coming in', out: 'People leaving', noCameras: 'No cameras yet', addCamera: 'Add a camera', leaving: 'Nothing notices departures yet: choose a camera that sees people leaving, or notice them by phone above.', law: 'Tell guests and family about it: in many countries recognising faces needs their consent.',
    face: 'Face', count: '{n} of 10 photos', none: 'No photos yet. Three to five, from slightly different angles, work well.', consent: '{name} agrees to be recognised by this hub', add: 'Add photos', remove: 'Delete the face', added: 'Photos added: {n}' },
  ru: { title: 'Лица у двери', enable: 'Узнавать лица на камерах', hint: 'Всё считается на этом хабе: снимки не сохраняются и никуда не отправляются. При включении один раз загрузятся две модели (39 МБ).', downloading: 'Модели загружаются и готовятся…', ready: 'Работает', nobody: 'Пока некого узнавать. Откройте человека в списке выше и добавьте фото лица.', cameras: 'Кого видят камеры', off: 'Не ищет лица', in: 'Тех, кто входит', out: 'Тех, кто уходит', noCameras: 'Камер пока нет', addCamera: 'Добавить камеру', leaving: 'Уход пока никто не замечает: выберите камеру, которая видит уходящих, или включите выше отметку по телефону.', law: 'Предупредите семью и гостей: во многих странах для распознавания лиц нужно их согласие.',
    face: 'Лицо', count: 'Фото: {n} из 10', none: 'Фото пока нет. Хорошо работают 3–5 снимков с немного разных сторон.', consent: '{name}: есть согласие на распознавание этим хабом', add: 'Добавить фото', remove: 'Удалить лицо', added: 'Добавлено фото: {n}' },
})
type FaceStatus = { status: 'off' | 'downloading' | 'ready' } | { status: 'failed'; error: string }

export function FacesCard() {
  const { settings, devices, people } = useStore()
  const faces = settings?.faces
  const [state, setState] = useState<FaceStatus>({ status: 'off' })
  useEffect(() => {
    if (!faces?.enabled) return
    let timer: ReturnType<typeof setTimeout>, live = true
    // Asks again only until the models are there.
    const ask = () => void get<FaceStatus>('/faces').then((s) => { if (!live) return; setState(s); if (s.status !== 'ready') timer = setTimeout(ask, 2000) }, () => { if (live) timer = setTimeout(ask, 5000) })
    ask()
    return () => { live = false; clearTimeout(timer) }
  }, [faces?.enabled])
  if (!faces) return null
  const cameras = Object.values(devices).filter((d) => d.capabilities.some((c) => c.type === 'stream'))
  // Shown at once, so that the next choice builds on this one and not on what the hub said last.
  const change = (to: (now: Settings['faces']) => Settings['faces']) => {
    const before = useStore.getState().settings!, next = to(before.faces)
    useStore.setState({ settings: { ...before, faces: next } })
    void saveSettings({ faces: next }).then((ok) => ok === undefined && useStore.setState((s) => (s.settings?.faces === next ? { settings: { ...s.settings, faces: before.faces } } : {})))
  }
  const assign = (id: string, role: 'off' | 'in' | 'out') => change(({ cameras: { [id]: _, ...rest }, ...now }) => ({ ...now, cameras: role === 'off' ? rest : { ...rest, [id]: role } }))
  return (
    <Card title={t('title')}>
      <SwitchRow label={t('enable')} hint={t('hint')} checked={faces.enabled} onChange={(enabled) => change((now) => ({ ...now, enabled }))} />
      {faces.enabled && (
        <div className="stack">
          <p className={state.status === 'failed' ? 'notice' : 'hint'} role="status">{state.status === 'failed' ? localize(state.error) : state.status === 'ready' ? (people.some((p) => p.faces) ? t('ready') : t('nobody')) : t('downloading')}</p>
          <h3>{t('cameras')}</h3>
          {cameras.length ? cameras.map((d) => <SelectField key={d.id} label={d.name} value={faces.cameras[d.id] ?? 'off'} options={[['off', t('off')], ['in', t('in')], ['out', t('out')]] as const} onChange={(r) => assign(d.id, r)} />)
            : <div className="actions"><span className="hint">{t('noCameras')}</span><Button onClick={() => go('/?place=')}>{t('addCamera')}</Button></div>}
          {Object.values(faces.cameras).includes('in') && !Object.values(faces.cameras).includes('out') && !settings.presence.enabled && <p className="notice">{t('leaving')}</p>}
          <p className="hint">{t('law')}</p>
        </div>
      )}
    </Card>
  )
}

/** Turned upright and made small in the browser: the hub reads only JPEG, and full-size photos add nothing. */
async function prepare(file: File): Promise<Blob> {
  const img = await createImageBitmap(file)
  const k = Math.min(1, 1600 / Math.max(img.width, img.height))
  const canvas = document.createElement('canvas')
  canvas.width = Math.round(img.width * k)
  canvas.height = Math.round(img.height * k)
  canvas.getContext('2d')!.drawImage(img, 0, 0, canvas.width, canvas.height)
  img.close()
  return new Promise((ok, no) => canvas.toBlob((b) => (b ? ok(b) : no(new Error())), 'image/jpeg', 0.92))
}

/** Whose photos were taken away since this page was opened, and how often: the rest of what is on its way must not bring the face back. */
const removed = new Map<string, number>()
/** Photos of the same person go one lot after another, or taking back a late one would take the new ones as well. */
const lots = new Map<string, Promise<number>>()

export function FaceFields({ person }: { person: Person }) {
  const faces = useStore((s) => s.people.find((p) => p.id === person.id)?.faces ?? 0)
  const enabled = useStore((s) => s.settings?.faces.enabled)
  const [agreed, setAgreed] = useState(faces > 0)
  const [busy, setBusy] = useState(false)
  const input = useRef<HTMLInputElement>(null)
  if (!enabled && !faces) return null
  async function add(files: File[]) {
    setBusy(true)
    const since = removed.get(person.id), lot = (lots.get(person.id) ?? Promise.resolve(0)).then(() => send(files, since))
    lots.set(person.id, lot)
    const n = await lot
    setBusy(false)
    if (n) toast(t('added', { n }))
  }
  async function send(files: File[], since?: number) {
    let n = 0
    for (const f of files) {
      if (removed.get(person.id) !== since) break
      const jpeg = await prepare(f).catch(() => f)
      if (await attempt(post(`/people/${person.id}/faces`, jpeg))) n++
      // It was on its way while the face was taken away.
      if (removed.get(person.id) !== since) { n = 0; await attempt(del(`/people/${person.id}/faces`)); break }
    }
    return n
  }
  return (
    <div className="stack">
      <div><h3>{t('face')}</h3><p className="hint">{faces ? t('count', { n: faces }) : t('none')}</p></div>
      {enabled && <SwitchRow label={t('consent', { name: person.name })} checked={agreed} onChange={setAgreed} />}
      <input ref={input} type="file" accept="image/*" multiple hidden onChange={(e) => { const files = [...(e.target.files ?? [])]; e.target.value = ''; void add(files) }} />
      <div className="actions">
        {enabled && <Button icon={<ImagePlus size={18} />} disabled={!agreed || faces >= 10} busy={busy} onClick={() => input.current?.click()}>{t('add')}</Button>}
        {faces > 0 && <Button tone="danger" icon={<Trash2 size={18} />} disabled={busy} onClick={() => { removed.set(person.id, (removed.get(person.id) ?? 0) + 1); void attempt(del(`/people/${person.id}/faces`)) }}>{t('remove')}</Button>}
      </div>
    </div>
  )
}
