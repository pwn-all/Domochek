import { beforeAll, expect, test } from 'vitest'
import { page } from 'vitest/browser'
import { demo, open } from './app'

beforeAll(demo)
test.each([['/devices', 'Devices'], ['/energy', 'Energy'], ['/energy/electricity', 'Electricity'], ['/climate', 'Climate'], ['/security', 'Security'], ['/automations', 'Automations'], ['/settings', 'Settings'], ['/settings/plan', 'House plan']])('%s opens', async (path, title) => {
  await open(path)
  await expect.element(page.getByRole('heading', { name: title }).first()).toBeVisible()
})
test('the editor opens', async () => {
  await open('/editor')
  await expect.poll(() => document.querySelectorAll('svg').length).toBeGreaterThan(3)
})
