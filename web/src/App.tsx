import { Building2, CloudSun, Ellipsis, House, Lightbulb, Settings as Gear, ShieldCheck, Workflow, Zap } from 'lucide-react'
import { MotionConfig } from 'motion/react'
import { Component, lazy, Suspense, useEffect, useState, type ReactNode } from 'react'
import { strings, useLang } from './i18n'
import { STATS } from './lib/period'
import { go, link, usePath } from './lib/router'
import { connect, refreshStatus, resolveConflict, saveHome, useStore } from './lib/store'
import { Button, Dialog, Toasts, useWide } from './ui'
import './app.css'
import './pages/pages.css'
import { Login } from './pages/Login'
import { AGREED, Agreed } from './pages/makers'
import { AskPassword } from './pages/access'

const Chat = lazy(() => import('./pages/Chat'))
const Setup = lazy(() => import('./pages/Setup'))
const HomePage = lazy(() => import('./pages/HomePage'))
const EditorPage = lazy(() => import('./pages/EditorPage'))
const DevicesPage = lazy(() => import('./pages/DevicesPage'))
const EnergyPage = lazy(() => import('./pages/EnergyPage'))
const StatsPage = lazy(() => import('./pages/StatsPage'))
const ClimatePage = lazy(() => import('./pages/ClimatePage'))
const SecurityPage = lazy(() => import('./pages/SecurityPage'))
const AutomationsPage = lazy(() => import('./pages/AutomationsPage'))
const SettingsPage = lazy(() => import('./pages/SettingsPage'))

const t = strings({
  en: { home: 'Home', devices: 'Devices', energy: 'Energy', climate: 'Climate', security: 'Security', automations: 'Automations', settings: 'Settings', more: 'More', nav: 'Sections', offline: 'No connection to the hub. Showing the last known state.', outdated: 'The hub was updated. Reload this page to get everything new.', unreachable: 'The hub cannot be reached', unreachableText: 'Check that it is switched on and that this device is in the home network.', retry: 'Try again', crash: 'This screen has stopped working', reload: 'Reload', skip: 'Skip to content', conflict: 'The plan was changed by someone else', conflictText: 'While you were drawing, another person saved this plan. Which version should stay?', mine: 'Keep my version', theirs: 'Take theirs' },
  ru: { home: 'Дом', devices: 'Устройства', energy: 'Энергия', climate: 'Климат', security: 'Охрана', automations: 'Сценарии', settings: 'Настройки', more: 'Ещё', nav: 'Разделы', offline: 'Нет связи с хабом. Показано последнее известное состояние.', outdated: 'Хаб обновился. Перезагрузите страницу, чтобы увидеть всё новое.', unreachable: 'Хаб недоступен', unreachableText: 'Проверьте, что он включён и что это устройство в домашней сети.', retry: 'Повторить', crash: 'Этот экран перестал работать', reload: 'Перезагрузить', skip: 'К содержимому', conflict: 'План изменил кто-то ещё', conflictText: 'Пока вы рисовали, этот план сохранил другой человек. Какую версию оставить?', mine: 'Оставить мою', theirs: 'Взять сохранённую' },
})

/** A page of statistics still belongs to its section. */
const inside = (path: string, to: string) => path === to || (to !== '/' && path.startsWith(to + '/'))

const SECTIONS = [
  ['/', 'home', House], ['/devices', 'devices', Lightbulb], ['/energy', 'energy', Zap], ['/climate', 'climate', CloudSun],
  ['/security', 'security', ShieldCheck], ['/automations', 'automations', Workflow], ['/settings', 'settings', Gear],
] as const

/** Guards have these two and nothing else, whatever the address says. */
const GUARD = ['/security', '/settings']

function page(path: string): ReactNode {
  const stat = STATS.find((s) => path === '/energy/' + s)
  if (stat) return <StatsPage of={stat} />
  if (inside(path, '/settings')) return <SettingsPage />
  switch (path) {
    case '/devices': return <DevicesPage />
    case '/energy': return <EnergyPage />
    case '/climate': return <ClimatePage />
    case '/security': return <SecurityPage />
    case '/automations': return <AutomationsPage />
    default: return <HomePage />
  }
}

export function App() {
  useLang()
  const { status, user, link: state, stuck, home, conflict } = useStore()
  const asked = usePath(), path = user?.guard && !inside(asked, '/settings') && asked !== AGREED ? '/security' : asked
  const [failed, setFailed] = useState(false)
  const load = () => (setFailed(false), refreshStatus().catch(() => setFailed(true)))
  useEffect(() => void load(), [])
  // The connection may have come back by itself.
  useEffect(() => { if (state === 'live') setFailed(false) }, [state])

  const setup = (path === '/setup' && !!user?.admin) || !!status?.needsSetup || (state !== 'connecting' && !home && !!user?.admin)
  useEffect(() => {
    if (setup && path !== '/setup') go('/setup', true)
  }, [setup, path])

  const keeper = state === 'live' && !!user?.admin
  // Of two pages that are open the second one is refused, and so it should be.
  useEffect(() => { if (keeper) void import('./lib/demo').then((d) => d.narrowShows()).catch(() => {}) }, [keeper])

  let content: ReactNode
  if (path === AGREED) content = <Agreed />
  else if (failed || (stuck && user)) content = <Splash><h1>{t('unreachable')}</h1><p>{t('unreachableText')}</p><Button tone="primary" onClick={load}>{t('retry')}</Button></Splash>
  else if (!status) content = <Splash />
  else if (!status.needsSetup && !user) content = <Login onDone={() => refreshStatus().then(connect)} />
  else if (!status.needsSetup && state === 'connecting') content = <Splash />
  else if (setup) content = <Setup />
  else if (path === '/editor' && user?.admin) content = <EditorPage />
  else content = <Shell path={path}>{page(path)}</Shell>

  return (
    <MotionConfig reducedMotion="user">
      {/* The settings keep what is not saved yet while one goes from section to section. */}
      <Guard key={inside(path, '/settings') ? '/settings' : path}>
        <Suspense fallback={<Splash />}>{content}</Suspense>
      </Guard>
      {/* Without the hub nothing can be decided, and nothing drawn either: it would take the place of the plan that waits. */}
      {conflict && (
        <Dialog title={t('conflict')} footer={<><Button disabled={state !== 'live'} onClick={() => resolveConflict(false)}>{t('theirs')}</Button><Button tone="primary" disabled={state !== 'live'} onClick={() => resolveConflict(true)}>{t('mine')}</Button></>}>
          <p>{t('conflictText')}</p>
          {state !== 'live' && <p className="hint">{t('offline')}</p>}
        </Dialog>
      )}
      <AskPassword />
      <Toasts />
    </MotionConfig>
  )
}

const Splash = ({ children }: { children?: ReactNode }) => (
  <main className="splash"><Building2 size={40} strokeWidth={1.25} className={children ? '' : 'pulse'} aria-hidden />{children}</main>
)

function Shell({ path, children }: { path: string; children: ReactNode }) {
  const wide = useWide()
  const offline = useStore((s) => s.link === 'offline'), outdated = useStore((s) => s.outdated)
  // The bell with the list is on the home page.
  const unread = useStore((s) => s.unread), chat = useStore((s) => !!s.settings?.assistant)
  const [more, setMore] = useState(false)
  const guard = useStore((s) => s.user?.guard), sections = SECTIONS.filter(([to]) => !guard || GUARD.includes(to))
  const tabs = sections.length > 5 ? 4 : sections.length
  useEffect(() => setMore(false), [path])
  const item = ([to, key, Icon]: (typeof SECTIONS)[number]) => (
    <a key={to} {...link(to)} aria-current={inside(path, to) ? 'page' : undefined}>
      <span className="nav-icon"><Icon size={22} strokeWidth={1.75} />{to === '/' && unread > 0 && <i className="badge" />}</span>
      <span>{t(key)}</span>
    </a>
  )
  return (
    <div className="shell" data-chat={chat}>
      <a className="skip" href="#content">{t('skip')}</a>
      <nav aria-label={t('nav')} className={wide ? 'rail' : 'tabs'}>
        {wide ? sections.map(item) : (
          <>
            {sections.slice(0, tabs).map(item)}
            {tabs < sections.length && <button type="button" aria-expanded={more} aria-current={sections.slice(tabs).some(([to]) => inside(path, to)) ? 'page' : undefined} onClick={() => setMore(true)}>
              <span className="nav-icon"><Ellipsis size={22} /></span><span>{t('more')}</span>
            </button>}
          </>
        )}
      </nav>
      <main id="content" className={path === '/' ? 'home-main' : 'page'} tabIndex={-1}>
        {offline && <p className="offline" role="alert">{t('offline')}</p>}
        {outdated && !offline && <p className="offline" role="status">{t('outdated')}<button type="button" onClick={() => void saveHome().then(() => location.reload())}>{t('reload')}</button></p>}
        {/* A page that was never open here cannot come without a connection: the way to the others stays. */}
        <Guard key={inside(path, '/settings') ? '/settings' : path}><Suspense fallback={null}>{children}</Suspense></Guard>
      </main>
      {chat && <Guard quiet><Suspense fallback={null}><Chat /></Suspense></Guard>}
      {more && <Dialog title={t('more')} onClose={() => setMore(false)}><div className="more" onClick={(e) => (e.target as Element).closest('a') && setMore(false)}>{sections.slice(tabs).map(item)}</div></Dialog>}
    </div>
  )
}

/** One broken screen must not take the navigation with it. */
class Guard extends Component<{ children: ReactNode; /** Without it the rest is whole: nothing is shown. */ quiet?: boolean }, { error: Error | null }> {
  override state = { error: null as Error | null }
  static getDerivedStateFromError = (error: Error) => ({ error })
  override render() {
    if (!this.state.error) return this.props.children
    if (this.props.quiet) return null
    return <Splash><h1>{t('crash')}</h1><p>{this.state.error.message}</p><Button tone="primary" onClick={() => location.reload()}>{t('reload')}</Button></Splash>
  }
}
