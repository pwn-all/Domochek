// Harness for the plan editor. ?empty starts from a bare level, ?dark, ?en, ?first (first-run mode).
import { useEffect, useState } from 'react'
import { createRoot } from 'react-dom/client'
import PlanEditor from '../src/editor/PlanEditor'
import { setLang } from '../src/i18n'
import { sampleHome } from '../src/lib/sample'
import type { Home } from '../src/lib/types'
import '../src/styles.css'

const q = new URLSearchParams(location.search)
const lang = q.has('en') ? 'en' : 'ru'
setLang(lang)
if (q.has('dark')) document.documentElement.dataset.theme = 'dark'

const start = (): Home => {
  const home = sampleHome(lang)
  if (!q.has('empty')) return home
  return { ...home, levels: [{ ...home.levels[0]!, walls: [], openings: [], rooms: [], items: [], placements: [] }] }
}

function App() {
  const [home, setHome] = useState(start)
  const [levelId, setLevelId] = useState(home.levels[0]!.id)
  useEffect(() => {
    Object.assign(window, { home, setHome, setLevelId, changes: ((window as { changes?: number }).changes ?? -1) + 1 })
  }, [home])
  return <PlanEditor home={home} onChange={setHome} levelId={levelId} onLevel={setLevelId} firstRun={q.has('first')} />
}

createRoot(document.getElementById('root')!).render(<App />)
