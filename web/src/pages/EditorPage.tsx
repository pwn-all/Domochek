import { ArrowLeft } from 'lucide-react'
import { useEffect, useState } from 'react'
import PlanEditor from '../editor/PlanEditor'
import { strings } from '../i18n'
import { go } from '../lib/router'
import { changeHome, saveHome, useStore } from '../lib/store'
import { Button, IconButton } from '../ui'

const t = strings({ en: { back: 'Back to the house', done: 'Done' }, ru: { back: 'Вернуться к дому', done: 'Готово' } })

export default function EditorPage() {
  const home = useStore((s) => s.home)
  const [levelId, setLevel] = useState(() => home?.levels.find((l) => l.elevation >= 0)?.id ?? home?.levels[0]?.id ?? '')
  const [yard] = useState(() => new URLSearchParams(location.search).has('yard'))
  useEffect(() => { if (location.search) go('/editor', true) }, [])
  if (!home) return null
  const level = home.levels.some((l) => l.id === levelId) ? levelId : (home.levels[0]?.id ?? '')
  const leave = () => (void saveHome(), go('/'))
  return (
    <div className="full">
      <header>
        <IconButton label={t('back')} onClick={leave}><ArrowLeft size={20} /></IconButton>
        <h1>{home.name}</h1>
        <Button tone="primary" onClick={leave}>{t('done')}</Button>
      </header>
      <div><PlanEditor home={home} onChange={changeHome} levelId={level} onLevel={setLevel} yard={yard} /></div>
    </div>
  )
}
