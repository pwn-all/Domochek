import { expect, test } from 'vitest'
// @ts-expect-error a plain script
import { keys, sentences } from '../../scripts/language.mjs'

const gaps = (s: string) => [...new Set(s.match(/\{\w+\}/g) ?? [])].sort().join()
const files = import.meta.glob<Record<string, string>>('./locales/*.json', { import: 'default', eager: true })

test('every sentence is found, and its gaps are the same in both languages', () => {
  const all = sentences()
  expect(all.length).toBeGreaterThan(1800)
  for (const [en, ru, where] of all) expect(gaps(ru), `${where}: ${en}`).toBe(gaps(en))
})

test('the file of a language knows no sentence that is gone, and keeps every gap', () => {
  const known = new Set(keys())
  for (const [file, words] of Object.entries(files)) {
    for (const [key, said] of Object.entries(words)) {
      expect(known, `${file}: npm run language brings it up to date`).toContain(key)
      if (said) expect(gaps(said), `${file}: ${key}`).toBe(gaps(key.split('|')[0]!))
      if (said) expect(new Set(said.match(/\$\d/g)).size, `${file}: ${key}`).toBe(key.split('{}').length - 1)
    }
  }
})
