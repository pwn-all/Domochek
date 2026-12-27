import { ExternalLink, ShieldCheck, TriangleAlert } from 'lucide-react'
import { useEffect, useState } from 'react'
import { strings } from '../i18n'
import { localize } from '../i18n/server'
import { del, get, put } from '../lib/api'
import { day } from '../lib/format'
import { attempt, refreshStatus, useStore } from '../lib/store'
import { Button, Confirm, Segmented, SwitchRow, TextField } from '../ui'

const t = strings({
  en: {
    title: 'A certificate every device accepts', text: 'Let\'s Encrypt signs a name of your own that leads to this hub. iPhone, Android, Mac, Windows and Linux accept it at once, with nothing to install.', service: 'Where the name is kept', 
    duck1: 'A free name: sign in and add a new one for the hub. It will lead to the hub\'s address at home.', duck2: 'Copy the “token” from the top of the same page.', cloud1: 'For a domain of your own: open My Profile → API Tokens → Create Token and take the template “Edit zone DNS” for your domain.', cloud2: 'Choose a name that is not used yet, such as home.example.org.',
    name: 'Name', token: 'Token', kept: 'Leave it empty to use the one the hub knows', terms: 'I accept the terms of Let\'s Encrypt', termsLink: 'Read them', seen: 'Everybody can look up this name and the hub\'s address at home ({ip}). Nobody can reach the hub with that from the internet.', exposed: 'Everybody can look up this name and the hub\'s address ({ip}). That address can be seen from the internet, so protect the hub with a firewall or a VPN.', go: 'Get the certificate', again: 'Try again',
    address: 'Pointing the name at the hub…', proof: 'Proving that the name is yours, this takes about a minute…', order: 'Let\'s Encrypt is issuing the certificate…', until: 'The hub renews it by itself. Now valid until {d}', open: 'Open', hidden: 'Your router hides this name from the home network. Allow {name} in its settings, under “DNS rebind protection”. Right after the setup it may also help to wait a few minutes.', signIn: 'Sign in once more there, then switch every device to this address.', remove: 'Remove', removeText: '{name} will no longer lead to the hub. Devices that use this address need another one.',
  },
  ru: {
    title: 'Сертификат, которому верят все устройства', text: 'Let\'s Encrypt подписывает ваше собственное имя, которое ведёт на этот хаб. iPhone, Android, Mac, Windows и Linux принимают его сразу, устанавливать ничего не нужно.', service: 'Где хранится имя', 
    duck1: 'Бесплатное имя: войдите и добавьте новое для хаба. Оно будет вести на его домашний адрес.', duck2: 'Скопируйте «token» вверху той же страницы.', cloud1: 'Для своего домена: откройте My Profile → API Tokens → Create Token и возьмите шаблон «Edit zone DNS» для своего домена.', cloud2: 'Придумайте имя, которое ещё не занято, например home.example.org.',
    name: 'Имя', token: 'Токен', kept: 'Оставьте пустым, чтобы взять тот, что хаб уже знает', terms: 'Принимаю условия Let\'s Encrypt', termsLink: 'Прочитать', seen: 'Это имя и домашний адрес хаба ({ip}) сможет узнать любой. Попасть на хаб из интернета это не поможет.', exposed: 'Это имя и адрес хаба ({ip}) сможет узнать любой. Этот адрес виден из интернета, поэтому закройте хаб брандмауэром или VPN.', go: 'Получить сертификат', again: 'Попробовать ещё раз',
    address: 'Направляем имя на хаб…', proof: 'Подтверждаем, что имя ваше. Это займёт около минуты…', order: 'Let\'s Encrypt выпускает сертификат…', until: 'Хаб продлевает его сам. Сейчас действует до {d}', open: 'Открыть', hidden: 'Роутер скрывает это имя в домашней сети. Разрешите {name} в его настройках, раздел «Защита от DNS rebinding». Сразу после настройки может помочь и подождать несколько минут.', signIn: 'Там нужно войти ещё раз, потом откройте этот адрес на всех устройствах.', remove: 'Убрать', removeText: '{name} больше не будет вести на хаб. Устройствам, которые пользуются этим адресом, понадобится другой.',
  },
})

type Service = 'duckdns' | 'cloudflare'
interface Shown { address: string | null; /** Is that an address of a home network? */ home: boolean; step: 'address' | 'proof' | 'order' | null; name?: string; dns?: Service; until?: number | null; /** Does the home network find the name? */ found?: boolean; error?: string }

export const publicUrl = (name: string, port = 443) => `https://${name}${port === 443 ? '' : `:${port}`}/`

/** Let's Encrypt for a name of the owner's: nothing has to be installed on phones and computers. */
export function CertificateCard() {
  const [now, setNow] = useState<Shown | null>(null), [turn, setTurn] = useState(0)
  const port = useStore((s) => s.status?.httpsPort)
  const [wish, setWish] = useState({ dns: 'duckdns' as Service, name: '', token: '', terms: false })
  const [remove, setRemove] = useState(false)
  useEffect(() => {
    let live = true, timer: ReturnType<typeof setTimeout>, told = ''
    const look = () => get<Shown>('/certificate').then((c) => {
      if (!live) return
      setNow(c)
      // The other pages offer the new address, too.
      const name = (!c.step && c.until && c.name) || ''
      if (name && name !== told && name !== useStore.getState().status?.publicName) void refreshStatus()
      told = name
      timer = setTimeout(look, c.step ? 1500 : 20_000)
    }, () => { if (live) timer = setTimeout(look, 5000) })
    void look()
    return () => { live = false; clearTimeout(timer) }
  }, [turn])
  useEffect(() => { if (now?.name && now.dns) setWish((w) => (w.name ? w : { ...w, name: now.name!, dns: now.dns! })) }, [now?.name, now?.dns])
  if (!now) return null
  // A certificate that could not be renewed stays in use while a new token is entered.
  const form = !now.step && (!now.until || !!now.error), known = !!now.name && now.dns === wish.dns
  return (
    <div className="card stack certificate">
      <div><b>{t('title')}</b><p className="hint">{t('text')}</p></div>
      {now.step && <p role="status" className="cert-now"><span className="spin" aria-hidden />{t(now.step)}</p>}
      {now.until && now.name && (
        <>
          <p className="cert-now" data-good><ShieldCheck size={22} aria-hidden /><span className="two-line"><b>{now.name}</b><small>{t('until', { d: day(now.until) })}</small></span></p>
          {!now.found && !now.step && <p className="hint cert-note"><TriangleAlert size={18} aria-hidden /><span>{t('hidden', { name: now.name })}</span></p>}
          <div className="cert-do">
            <a className="btn primary" href={publicUrl(now.name, port)}><ExternalLink size={18} aria-hidden />{t('open')}</a>
            <Button tone="quiet" disabled={!!now.step} onClick={() => setRemove(true)}>{t('remove')}</Button>
          </div>
          {location.hostname !== now.name && <p className="hint">{t('signIn')}</p>}
        </>
      )}
      {now.error && !now.step && <p role="alert" className="hint cert-note"><TriangleAlert size={18} aria-hidden /><span>{localize(now.error)}</span></p>}
      {form && (
        <form className="stack" onSubmit={(e) => (e.preventDefault(), void attempt(put('/certificate', wish)).then((ok) => ok && (setWish({ ...wish, token: '' }), setTurn(turn + 1))))}>
          <Segmented label={t('service')} value={wish.dns} options={[['duckdns', 'DuckDNS'], ['cloudflare', 'Cloudflare']]} onChange={(dns) => setWish({ ...wish, dns })} />
          <ol className="how">
            {(wish.dns === 'duckdns' ? [[t('duck1'), 'https://www.duckdns.org'], [t('duck2')]] : [[t('cloud1'), 'https://dash.cloudflare.com/profile/api-tokens'], [t('cloud2')]]).map(([text, href]) => (
              <li key={text}><div className="how-on"><p>{text} {href && <a href={href} target="_blank" rel="noreferrer">{new URL(href).hostname.replace('www.', '')}<ExternalLink size={13} aria-hidden /></a>}</p></div></li>
            ))}
          </ol>
          <TextField label={t('name')} value={wish.name} placeholder={wish.dns === 'duckdns' ? 'myhouse.duckdns.org' : 'home.example.org'} autoCapitalize="none" autoComplete="off" spellCheck={false} maxLength={200} onChange={(name) => setWish({ ...wish, name })} />
          <TextField label={t('token')} type="password" autoComplete="off" hint={known && t('kept')} value={wish.token} onChange={(token) => setWish({ ...wish, token })} />
          <SwitchRow label={t('terms')} hint={<a href="https://letsencrypt.org/repository/" target="_blank" rel="noreferrer">{t('termsLink')}<ExternalLink size={13} aria-hidden /></a>} checked={wish.terms} onChange={(terms) => setWish({ ...wish, terms })} />
          <p className="hint">{t(now.home || !now.address ? 'seen' : 'exposed', { ip: now.address ?? '–' })}</p>
          <Button className="start" tone="primary" type="submit" disabled={!wish.name.trim() || !(wish.token || known) || !wish.terms}>{t(now.error ? 'again' : 'go')}</Button>
        </form>
      )}
      {remove && now.name && <Confirm title={`${t('remove')}: ${now.name}`} text={t('removeText', { name: now.name })} onClose={() => setRemove(false)} onYes={() => void attempt(del('/certificate')).then(() => { void refreshStatus(); setTurn(turn + 1) })} />}
    </div>
  )
}
