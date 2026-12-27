import { expect, test } from 'vitest'
import en from '../../../docs/SUPPORTED.md?raw'
import ru from '../../../docs/SUPPORTED.ru.md?raw'
import { BRANDS, findBrands } from './makers'
import { HELP } from './makers-help'

test('the search and the documents name the same brands', () => {
  for (const [name] of BRANDS) for (const doc of [en, ru]) expect(doc).toContain(name.replace(/ \(.*/, ''))
  expect(new Set(BRANDS.map(([name]) => name.toLowerCase())).size).toBe(BRANDS.length)
})

test('every connector says where its answers come from', () => {
  const generic = ['network', 'mqtt', 'homeassistant', 'plugin:wled']
  for (const [name, ...ways] of BRANDS) for (const way of ways) if (!generic.includes(way)) expect(HELP, `${name}: ${way}`).toHaveProperty(way)
})

test('what starts with the words goes first', () => {
  expect(findBrands('lg')[0]![0]).toBe('LG')
  expect(findBrands('яндекс')).toHaveLength(1)
  expect(findBrands(' ')).toEqual([])
})
