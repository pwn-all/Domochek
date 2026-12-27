import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import './styles.css'
import './lib/theme'
import { getLang, ready } from './i18n'
import { App } from './App'

document.documentElement.lang = getLang()
void Promise.resolve(ready).then(() => createRoot(document.getElementById('root')!).render(<StrictMode><App /></StrictMode>))

if (import.meta.env.PROD && 'serviceWorker' in navigator) void navigator.serviceWorker.register('/sw.js')
