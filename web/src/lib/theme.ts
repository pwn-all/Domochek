import { useSyncExternalStore } from 'react'

export type Theme = 'system' | 'light' | 'dark'
const KEY = 'domochek.theme'
const media = matchMedia('(prefers-color-scheme: dark)')
const listeners = new Set<() => void>()
let theme = (localStorage.getItem(KEY) as Theme | null) ?? 'system'

export const isDark = () => (theme === 'system' ? media.matches : theme === 'dark')
export const getTheme = () => theme
function paint() {
  document.documentElement.dataset.theme = isDark() ? 'dark' : 'light'
  document.querySelector('meta[name=theme-color]')?.setAttribute('content', isDark() ? '#1e1917' : '#e9e5e1')
  listeners.forEach((f) => f())
}
/** Day and night cross-fade, whether the person or the device switched. */
function apply() {
  if (!document.startViewTransition || matchMedia('(prefers-reduced-motion: reduce)').matches) return paint()
  // A hidden page skips the fade, not the change.
  document.startViewTransition(paint).ready.catch(() => {})
}
export function setTheme(next: Theme) {
  theme = next
  localStorage.setItem(KEY, next)
  apply()
}
media.addEventListener('change', () => theme === 'system' && apply())
paint()
const subscribe = (f: () => void) => (listeners.add(f), () => listeners.delete(f))
export const useDark = () => useSyncExternalStore(subscribe, isDark)
export const useTheme = () => useSyncExternalStore(subscribe, getTheme)
