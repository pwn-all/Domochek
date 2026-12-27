// npm run language de — makes src/i18n/locales/de.json with every sentence of the page, or brings it up to date: what is
// translated stays, what is new comes first and empty, what is no longer said is dropped. Without a code it only counts.
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { parseSync } from 'vite'

const src = fileURLToPath(new URL('../src/', import.meta.url)), locales = src + 'i18n/locales/'
/** A sentence in the code, also one with quotes inside; anything that is put together there is none. */
const text = (n) => (n?.type === 'Literal' && typeof n.value === 'string' ? n.value : n?.type === 'TemplateLiteral' && !n.expressions.length ? n.quasis[0].value.cooked : undefined)
const nameOf = (p) => (p.key?.type === 'Identifier' ? p.key.name : p.key?.value)

/** Every sentence with its Russian: `{ en, ru }`, dictionaries and lists below them, calls such as `tr(en, ru)`, and what the hub says. */
export function sentences() {
  const found = []
  const pair = (en, ru, where) => {
    if (!en || !ru) return
    if (text(en) !== undefined && text(ru) !== undefined) return void found.push([text(en), text(ru), where])
    if (en.type === 'ArrayExpression') return en.elements.forEach((e, i) => pair(e, ru.elements[i], where))
    if (en.type === 'ObjectExpression') for (const p of en.properties) pair(p.value, ru.properties.find((r) => nameOf(r) === nameOf(p))?.value, where)
  }
  const walk = (n, where) => {
    if (Array.isArray(n)) return n.forEach((x) => walk(x, where))
    if (!n || typeof n.type !== 'string') return
    if (n.type === 'ObjectExpression') {
      const of = (k) => n.properties.find((p) => nameOf(p) === k)?.value
      pair(of('en'), of('ru'), where)
    }
    // tr('Sofa', 'Диван') and the like: two sentences side by side.
    if (n.type === 'CallExpression') n.arguments.forEach((a, i) => /[а-яё]/i.test(text(n.arguments[i + 1]) ?? '') && !/[а-яё]/i.test(text(a) ?? 'я') && pair(a, n.arguments[i + 1], where))
    if (n.type === 'VariableDeclarator' && ['RU', 'RU_UNITS', 'MAKERS_RU'].includes(n.id.name)) {
      const table = n.init.type === 'CallExpression' ? n.init.arguments[0] : n.init
      for (const p of table.properties) if (text(p.value) !== undefined) found.push([String(nameOf(p)), text(p.value), where])
    }
    for (const k in n) if (k !== 'type' && typeof n[k] === 'object') walk(n[k], where)
  }
  for (const f of readdirSync(src, { recursive: true }).filter((f) => /\.tsx?$/.test(f) && !/\.test\./.test(f)).sort()) walk(parseSync(f, readFileSync(src + f, 'utf8')).program, f)
  return found
}

/** One key for one meaning: the English sentence, and the Russian one behind it where the same words mean two things. */
export function keys() {
  const meanings = new Map()
  for (const [en, ru] of sentences()) meanings.set(en, (meanings.get(en) ?? new Set()).add(ru))
  return [...meanings].flatMap(([en, all]) => (all.size === 1 ? [en] : [...all].map((ru) => `${en}|${ru}`)))
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const code = process.argv[2], all = keys(), file = `${locales}${code}.json`
  if (!code) console.log(`${all.length} sentences`), process.exit()
  if (!/^[a-z]{2,3}(-[A-Za-z]{2,4})?$/.test(code) || ['en', 'ru'].includes(code)) console.error('Give the code of a new language, such as de or pt-BR.'), process.exit(1)
  const old = existsSync(file) ? JSON.parse(readFileSync(file, 'utf8')) : {}
  const done = all.filter((k) => old[k]), open = all.filter((k) => !old[k])
  mkdirSync(locales, { recursive: true })
  writeFileSync(file, JSON.stringify(Object.fromEntries([...open, ...done].map((k) => [k, old[k] ?? ''])), null, 1) + '\n')
  console.log(`${file}: ${done.length} of ${all.length} translated`)
}
