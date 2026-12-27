import { useSyncExternalStore } from 'react'

const listeners = new Set<() => void>()
const notify = () => listeners.forEach((f) => f())
if (typeof window !== 'undefined') addEventListener('popstate', notify)

export function go(path: string, replace = false) {
  if (path === location.pathname + location.search) return
  history[replace ? 'replaceState' : 'pushState'](null, '', path)
  notify()
}
const subscribe = (f: () => void) => (listeners.add(f), () => listeners.delete(f))
export const usePath = () => useSyncExternalStore(subscribe, () => location.pathname, () => '/')
export const useSearch = () => useSyncExternalStore(subscribe, () => location.search)

/** For real links: new-tab clicks keep working. */
export const link = (path: string) => ({
  href: path,
  onClick: (e: React.MouseEvent) => {
    if (e.metaKey || e.ctrlKey || e.shiftKey || e.button) return
    e.preventDefault()
    go(path)
  },
})
