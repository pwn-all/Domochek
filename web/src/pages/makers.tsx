import { Check, Cloud, Copy, ExternalLink, Plus, Router } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { strings } from '../i18n'
import { localize } from '../i18n/server'
import { ApiError, del, post } from '../lib/api'
import { matches } from '../lib/format'
import { HELP, stepsOf } from '../lib/makers-help'
import { BRANDS, useMakers, type Maker, type MakerLink } from '../lib/makers'
import { attempt, toast } from '../lib/store'
import { Button, Confirm, Dialog, Field, MANY, SearchField, TextField } from '../ui'

const t = strings({
  en: {
    connect: 'Connect', where: 'Where do I find this?', get: 'Open {name}', agree: 'Agree on the maker’s page', agreeText: 'Sign in there and allow access. This page goes on by itself.', code: 'The page asks for this code', copy: 'Copy', copied: 'Copied', open: 'Open the page', paste: 'Or paste the address you ended up at', pasteHint: 'The page may not open: the address is all that is needed.', done: 'Go on', optional: 'optional',
    back: 'Now go back to the hub', backText: 'It goes on by itself in the window where you started. If it does not, copy this address there.', address: 'Address', local: 'in the home network', internet: 'through the internet',
    find: 'Find a brand', none: 'This brand is not on the list.', connected: 'Connected', add: 'Connect a maker', addText: 'Bridges, TVs, inverters in the home network, and accounts with makers', works: 'Works', change: 'Change', remove: 'Disconnect', removeText: 'The hub forgets the access to “{name}”. Its devices stay on the plan with their history, but no longer answer.', saved: 'Connected',
    redirect: 'Return address', redirectHint: 'Enter exactly this address when you register the app.', cloud: 'Works through the maker’s servers: without internet these devices do not answer.',
  },
  ru: {
    connect: 'Подключить', where: 'Где это взять?', get: 'Открыть {name}', agree: 'Подтвердите на странице производителя', agreeText: 'Войдите там и разрешите доступ. Эта страница продолжит сама.', code: 'Страница спросит этот код', copy: 'Скопировать', copied: 'Скопировано', open: 'Открыть страницу', paste: 'Или вставьте адрес, на котором вы оказались', pasteHint: 'Страница может не открыться: нужен только её адрес.', done: 'Продолжить', optional: 'необязательно',
    back: 'Теперь вернитесь к хабу', backText: 'В окне, где вы начали, всё продолжится само. Если нет, скопируйте туда этот адрес.', address: 'Адрес', local: 'в домашней сети', internet: 'через интернет',
    find: 'Найти марку', none: 'Этой марки в списке нет.', connected: 'Подключено', add: 'Подключить производителя', addText: 'Мосты, телевизоры, инверторы в домашней сети и аккаунты производителей', works: 'Работает', change: 'Изменить', remove: 'Отключить', removeText: 'Хаб забудет доступ к «{name}». Устройства останутся на плане вместе с историей, но перестанут отвечать.', saved: 'Подключено',
    redirect: 'Адрес возврата', redirectHint: 'Укажите именно этот адрес, когда регистрируете приложение.', cloud: 'Работает через серверы производителя: без интернета эти устройства не ответят.',
  },
})

/** The page a maker sends people back to; it hands its address to the page that waits and closes. */
export const AGREED = '/agreed'
const channel = () => new BroadcastChannel('agreed')
export function Agreed() {
  useEffect(() => { const c = channel(); c.postMessage(location.href); c.close(); close() }, [])
  return (
    <main className="agreed card">
      <Check size={36} aria-hidden /><h1>{t('back')}</h1><p className="hint">{t('backText')}</p>
      <div className="agree-code"><TextField label={t('address')} value={location.href} onChange={() => {}} readOnly /><CopyButton text={location.href} /></div>
    </main>
  )
}

/** What to switch on, and where, on cameras and sensors of different makers. */
export function Tips({ of }: { of: string }) {
  const help = HELP[of]
  return help && <details className="fine"><summary>{t('where')}</summary><ul className="tips">{stepsOf(help).map((s) => <li key={s}>{s}</li>)}</ul></details>
}

interface Asked { id: string; url?: string; code?: string | null; waiting?: boolean; found?: number }

/** Connects an address or an account: what the maker's documents ask for, then its own page if the owner has to agree there. */
export function Connect({ maker, link, host, name, onDone }: { maker: Maker; /** An existing connection gets new answers. */ link?: MakerLink; host?: string; /** What it calls itself: that is how the hub finds it again at another address. */ name?: string; onDone: (id: string) => void }) {
  const [answers, setAnswers] = useState<Record<string, string>>(() => Object.fromEntries(maker.needs.map((n) => [n.id, link?.answers[n.id] || (n.id === 'host' && host) || (n.id === 'redirect' ? location.origin + AGREED : (n.value ?? ''))])))
  const [asked, setAsked] = useState<Asked | null>(null)
  const [busy, setBusy] = useState(false)
  const [paste, setPaste] = useState('')
  const done = useRef(onDone)
  done.current = onDone
  // An answer that comes when another maker is open already is not for that one.
  const open = useRef(true)
  useEffect(() => { open.current = true; return () => { open.current = false } }, [])
  const help = HELP[maker.id]
  // It takes the place of a long list that may be scrolled far down: the first step has to be seen.
  const root = useRef<HTMLElement>(null)
  useEffect(() => { root.current?.closest('.dialog-body, .panel-body')?.scrollTo(0, 0) }, [asked])

  async function finish(code: string, id = asked?.id) {
    const r = await post<Asked>(`/makers/${maker.id}/${id}`, { code })
    if (!r.waiting && open.current) done.current(r.id)
  }
  async function submit(e?: React.FormEvent) {
    e?.preventDefault()
    setBusy(true)
    const r = await attempt(post<Asked>(`/makers/${maker.id}`, { id: link?.id, answers: { ...answers, ...(name && { name }) } }))
    if (!open.current) return
    setBusy(false)
    if (r?.url) setAsked(r)
    else if (r) onDone(r.id)
  }
  // Nothing to ask: a device in the home network that needs no key.
  const bare = !link && maker.needs.every((n) => n.optional || (n.id === 'host' && host))
  useEffect(() => { if (bare) void submit() }, [])

  useEffect(() => {
    if (!asked) return
    if (asked.code) {
      // The maker says when the owner has agreed there; an expired code ends it.
      let on = true
      const later = () => { if (on) timer = setTimeout(again, 5000) }
      const again = () => finish('').then(later, (e) => {
        if (!on) return
        // The hub was out of reach for a moment.
        if (e instanceof ApiError && !e.status) return later()
        toast(localize((e as Error).message), 'error')
        setAsked(null)
      })
      let timer = setTimeout(again, 5000)
      return () => { on = false; clearTimeout(timer) }
    }
    const c = channel()
    c.onmessage = (e: MessageEvent<string>) => void attempt(finish(e.data))
    return () => c.close()
  }, [asked])

  if (asked)
    return (
      <div ref={(el) => { root.current = el }} className="stack">
        <h3>{t('agree')}</h3>
        <p className="hint">{t('agreeText')}</p>
        {asked.code && <div className="agree-code"><small>{t('code')}</small><b>{asked.code}</b><CopyButton text={asked.code} /></div>}
        <a className="btn primary" href={asked.url} target="_blank" rel="noopener"><ExternalLink size={18} />{t('open')}</a>
        {!asked.code && <><TextField label={t('paste')} hint={t('pasteHint')} value={paste} onChange={setPaste} autoCapitalize="none" spellCheck={false} /><Button disabled={!paste.trim()} onClick={() => void attempt(finish(paste))}>{t('done')}</Button></>}
      </div>
    )
  return (
    <form ref={(el) => { root.current = el }} className="stack" onSubmit={submit}>
      {help && <ol className="how">{stepsOf(help).map((s) => <li key={s}><p>{s}</p></li>)}</ol>}
      {help?.url && <a className="btn" href={help.url} target="_blank" rel="noopener"><ExternalLink size={18} />{t('get', { name: new URL(help.url).hostname.replace(/^www\./, '') })}</a>}
      {maker.needs.map((n) => n.id === 'redirect'
        ? <div key={n.id} className="stack"><TextField label={t('redirect')} hint={t('redirectHint')} value={answers[n.id] ?? ''} onChange={(v) => setAnswers({ ...answers, [n.id]: v })} autoCapitalize="none" spellCheck={false} /><CopyButton text={answers[n.id] ?? ''} /></div>
        : n.lines ? <Field key={n.id} label={n.optional ? `${localize(n.label)} (${t('optional')})` : localize(n.label)}>{(id) => <textarea id={id} rows={6} required={!n.optional} autoCapitalize="none" spellCheck={false} value={answers[n.id] ?? ''} onChange={(e) => setAnswers({ ...answers, [n.id]: e.target.value })} />}</Field>
        : <TextField key={n.id} label={n.optional ? `${localize(n.label)} (${t('optional')})` : localize(n.label)} type={n.secret ? 'password' : 'text'} required={!n.optional} autoComplete={n.secret ? 'new-password' : 'off'} autoCapitalize="none" spellCheck={false} value={answers[n.id] ?? ''} onChange={(v) => setAnswers({ ...answers, [n.id]: v })} />)}
      {maker.cloud && <p className="hint">{t('cloud')}</p>}
      <Button type="submit" tone="primary" busy={busy}>{t('connect')}</Button>
    </form>
  )
}

function CopyButton({ text }: { text: string }) {
  // Browsers have no clipboard for a page that came over plain HTTP.
  if (!navigator.clipboard) return null
  return <Button tone="quiet" icon={<Copy size={18} />} onClick={() => void navigator.clipboard.writeText(text).then(() => toast(t('copied')))}>{t('copy')}</Button>
}

/** Makers to choose from: the connected ones first, then those that are called what was typed, then those that speak for such a brand. */
export function MakerStep({ makers, onPick }: { makers: Maker[]; onPick: (id: string) => void }) {
  const [q, setQ] = useState('')
  const found = (name: string) => Number(!!q.trim() && matches(q, name))
  const brands = (id: string) => BRANDS.filter(([, ...ways]) => ways.includes(id)).map(([name]) => name).sort((a, b) => found(b) - found(a))
  const list = makers.filter((m) => matches(q, `${m.name} ${brands(m.id).join(' ')}`))
    .sort((a, b) => Number(!!b.links.length) - Number(!!a.links.length) || found(b.name) - found(a.name) || a.name.localeCompare(b.name))
  return (
    <>
      {makers.length > MANY && <SearchField label={t('find')} value={q} onChange={setQ} onEnter={() => list[0] && onPick(list[0].id)} />}
      {list.length ? <ul className="pick-list tall brands">{list.map((m) => <li key={m.id}><button type="button" onClick={() => onPick(m.id)}>{m.cloud ? <Cloud size={20} /> : <Router size={20} />}<span className="two-line"><b>{m.name}</b><small>{m.links.length ? t('connected') : brands(m.id).filter((b) => !m.name.includes(b)).join(', ') || t(m.cloud ? 'internet' : 'local')}</small></span></button></li>)}</ul> : <p className="hint" role="status">{t('none')}</p>}
    </>
  )
}

/** Settings → Connections: every address and account the hub holds, and a way to add one. */
export function MakerLinks() {
  const [makers, reload] = useMakers()
  const [open, setOpen] = useState<{ maker?: Maker; link?: MakerLink } | null>(null)
  const [remove, setRemove] = useState<{ maker: Maker; link: MakerLink } | null>(null)
  return (
    <>
      {makers.flatMap((maker) => maker.links.map((link) => (
        <div key={link.id} className="card source" data-on={!link.error}>
          <header><i aria-hidden>{maker.cloud ? <Cloud size={20} /> : <Router size={20} />}</i><div><b>{maker.name}</b>{link.name !== maker.name && <p className="hint">{link.name}</p>}</div></header>
          <footer><small data-tone={link.error ? 'failed' : 'running'}>{link.error ? localize(link.error) : t('works')}</small><Button tone="quiet" onClick={() => setOpen({ maker, link })}>{t('change')}</Button><Button tone="quiet" onClick={() => setRemove({ maker, link })}>{t('remove')}</Button></footer>
        </div>
      )))}
      <button type="button" className="set-add" onClick={() => setOpen({})}><Plus size={20} aria-hidden /><b>{t('add')}</b><small>{t('addText')}</small></button>
      {open && (
        <Dialog title={open.maker?.name ?? t('add')} onClose={() => setOpen(null)}>
          {open.maker ? <Connect maker={open.maker} link={open.link} onDone={() => (toast(t('saved')), setOpen(null), reload())} /> : <div className="stack"><MakerStep makers={makers} onPick={(id) => setOpen({ maker: makers.find((m) => m.id === id) })} /></div>}
        </Dialog>
      )}
      {remove && <Confirm title={`${t('remove')}: ${remove.maker.name}`} text={t('removeText', { name: remove.link.name })} action={t('remove')} onClose={() => setRemove(null)} onYes={() => void attempt(del(`/makers/${remove.maker.id}/${remove.link.id}`)).then(reload)} />}
    </>
  )
}
