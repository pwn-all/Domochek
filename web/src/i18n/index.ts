import { useSyncExternalStore } from 'react'
import { table } from '../lib/table'

/**
 * English and Russian stand side by side in the code. Every other language is one file, locales/<code>.json, made and kept
 * up by `npm run language <code>`: it appears in the settings by itself. See docs/translating.md.
 */
export type Lang = string
const files = import.meta.glob<Record<string, string>>('./locales/*.json', { import: 'default' })
const fileOf = (l: Lang) => files[`./locales/${l}.json`]
export const LANGS: Lang[] = ['ru', 'en', ...Object.keys(files).map((path) => path.slice('./locales/'.length, -'.json'.length))]
/** "Deutsch", as those call it who speak it. */
export const nameOf = (l: Lang) => {
  const name = new Intl.DisplayNames([l], { type: 'language' }).of(l) ?? l
  return name.charAt(0).toLocaleUpperCase(l) + name.slice(1)
}

const KEY = 'domochek.lang'
const listeners = new Set<() => void>()
/** The sentences of a language that has a file. */
let more: Record<string, string> = {}
let lang: Lang = (() => {
  const saved = typeof localStorage === 'undefined' ? null : localStorage.getItem(KEY)
  if (saved && LANGS.includes(saved)) return saved
  const own = typeof navigator === 'undefined' ? 'en' : navigator.language.split('-')[0]!
  return LANGS.includes(own) ? own : /^(be|kk|uk)$/.test(own) ? 'ru' : 'en'
})()

export const getLang = () => lang
export const locale = () => ({ ru: 'ru-RU', en: 'en-GB' })[lang] ?? lang
/** To be waited for before anything is shown. A file that does not come leaves the page in English. */
export const ready = fileOf(lang)?.().then((words) => { more = words }, () => {})
let turns = 0
export function setLang(next: Lang): void | Promise<void> {
  const turn = ++turns
  const apply = (words: Record<string, string>) => {
    // Another language has been chosen while this one was still loading.
    if (turn !== turns) return
    lang = next
    more = words
    if (typeof document !== 'undefined') {
      document.documentElement.lang = next
      // The storage of the browser may be full: then it is only not remembered.
      try { localStorage.setItem(KEY, next) } catch { /* the hub tells it again */ }
    }
    listeners.forEach((f) => f())
  }
  if (!LANGS.includes(next)) next = 'en'
  const load = fileOf(next)
  return load ? load().then(apply) : apply({})
}
/** Re-renders the calling component when the language changes. Use once near the root. */
export const useLang = () => useSyncExternalStore((f) => (listeners.add(f), () => listeners.delete(f)), getLang, getLang)

/** In a file the English sentence is the key; where it has two meanings, "English|Русский" tells which. What is missing stays English. */
export const tr = (en: string, ru: string) => (lang === 'ru' ? ru : lang === 'en' ? en : more[`${en}|${ru}`] || more[en] || en)

/** Each feature keeps its own strings: `const t = strings({ en: {...}, ru: {...} })`, then `t('key', { n: 3 })`. */
export function strings<K extends string>(dict: { en: Record<K, string>; ru: Record<K, string> }) {
  table(dict.en), table(dict.ru)
  return (key: K, vars?: Record<string, string | number>) => {
    const s = tr(dict.en[key], dict.ru[key])
    return vars ? s.replace(/\{(\w+)\}/g, (_, v: string) => String(vars[v] ?? '')) : s
  }
}
/** Picks the current language from catalogue entries. */
export const pick = (o: { en: string; ru: string }) => tr(o.en, o.ru)
