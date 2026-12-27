import { expect, test } from 'vitest'
import { setLang } from '.'
import { MAKERS_RU } from './makers'
import { localize } from './server'

setLang('ru')

test('what a connector says is shown in Russian, with its numbers and names kept', () => {
  expect(localize('The answer was an error: 404')).toBe('В ответ пришла ошибка: 404')
  expect(localize('This is a bridge, 7 devices are connected through it. Search again and choose them.')).toContain('устройств: 7')
  expect(localize('“Client Secret” is required')).toBe('Заполните поле «Client Secret»')
  expect(localize('Lock: open')).toBe('Lock: open')
  expect(localize('the time must look like 07:30'), 'whole, though a colon is in it').toBe('Время пишется так: 07:30')
  // Every place that differs is named in the translation.
  for (const [en, ru] of Object.entries(MAKERS_RU)) expect(new Set(ru.match(/\$\d/g) ?? []).size, en).toBe(en.split('{}').length - 1)
})
