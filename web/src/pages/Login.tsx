import { House } from 'lucide-react'
import { useState } from 'react'
import { strings } from '../i18n'
import { post } from '../lib/api'
import { useStore } from '../lib/store'
import { Button, TextField } from '../ui'
import { Gate, Shape } from './Gate'

const t = strings({
  en: { title: 'Welcome home', name: 'Name', password: 'Password', enter: 'Sign in' },
  ru: { title: 'С возвращением домой', name: 'Имя', password: 'Пароль', enter: 'Войти' },
})

export function Login({ onDone }: { onDone: () => Promise<void> }) {
  const host = useStore((s) => s.status?.host)
  const [name, setName] = useState('')
  const [password, setPassword] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setBusy(true)
    setError('')
    try {
      await post('/login', { name, password })
      await onDone()
    } catch (e) {
      setError((e as Error).message)
      setBusy(false)
    }
  }
  return (
    <Gate step="type" stage={<Shape on bumps={9}><House size={72} strokeWidth={1.5} /></Shape>} head={<b>{host}</b>} actions={<Button type="submit" form="login" tone="primary" busy={busy}>{t('enter')}</Button>}>
      <form id="login" className="gate-step" onSubmit={submit}>
        <h1>{t('title')}</h1>
        <TextField label={t('name')} value={name} onChange={setName} autoComplete="username" autoCapitalize="words" required autoFocus />
        <TextField label={t('password')} type="password" value={password} onChange={setPassword} autoComplete="current-password" required />
        {error && <p role="alert" style={{ color: 'var(--danger)' }}>{error}</p>}
      </form>
    </Gate>
  )
}
