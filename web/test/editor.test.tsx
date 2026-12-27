import { beforeAll, beforeEach, describe, expect, test } from 'vitest'
import { page, userEvent } from 'vitest/browser'
import { contours } from '../src/lib/geometry'
import { changeHome, useStore } from '../src/lib/store'
import type { Home, Level, Wall } from '../src/lib/types'
import { demo } from './app'
import { at, drag, edit, fingers, motion, onHub, plan, point, tap, wallsOf, wheel } from './draw'

const wall = (id: string, ax: number, ay: number, bx: number, by: number, over: Partial<Wall> = {}): Wall => ({ id, a: { x: ax, y: ay }, b: { x: bx, y: by }, thickness: 0.3, ...over })
const box = [wall('n', 0, 0, 8, 0), wall('e', 8, 0, 8, 6), wall('s', 8, 6, 0, 6), wall('w', 0, 6, 0, 0)]
const level = (over: Partial<Level> = {}): Level => ({ id: 'l', name: 'Ground floor', kind: 'floor', elevation: 0, height: 2.7, walls: [], openings: [], rooms: [], items: [], placements: [], ...over })
const home = (...levels: Level[]): Home => ({ name: 'Home', kind: 'house', northDeg: 0, roof: 'gable', levels })
const now = () => plan().levels[0]!
const button = (name: string | RegExp) => page.getByRole('button', { name, exact: typeof name === 'string' })
const tool = (name: string) => page.getByRole('navigation', { name: 'Floor plan' }).getByRole('button', { name, exact: true })
const field = (name: string) => page.getByRole('complementary').getByRole('textbox', { name })
const type = async (name: string, value: string) => { await field(name).fill(value); await userEvent.keyboard('{Enter}') }
const panel = () => page.getByRole('complementary')

beforeAll(demo)
beforeEach(() => motion('no-preference'))

describe('walls and rooms', () => {
  test('a rectangle becomes a room, gets a name and an exact size, and all of it can be undone', async () => {
    await edit(home(level()))
    await expect.element(page.getByText('Start with one room')).toBeVisible()
    await drag(at(0, 0), at(5, 4), { middle: () => expect.element(page.getByText('5.00 m')).toBeVisible() })
    expect(wallsOf(now())).toEqual([[0, 0, 5, 0], [5, 0, 5, 4], [5, 4, 0, 4], [0, 4, 0, 0]])
    // It is asked at once what it is.
    await button('Bedroom').click()
    expect(now().rooms).toMatchObject([{ type: 'bedroom', name: 'Bedroom' }])
    await type('Name', 'Blue room')
    await button('Kitchen').click()
    expect(now().rooms, 'a name of one’s own stays').toMatchObject([{ type: 'kitchen', name: 'Blue room' }])
    await expect.element(panel().getByText(/20.0 m²/)).toBeVisible()

    await tool('Select').click()
    await tap(at(2.5, 0))
    await expect.element(page.getByRole('heading', { name: 'Wall' })).toBeVisible()
    await type('Length', '6,5')
    expect(now().walls[0]!.b.x).toBeCloseTo(6.5)
    await button('Undo').click()
    expect(now().walls[0]!.b.x).toBeCloseTo(5)
    await button('Redo').click()
    expect(now().walls[0]!.b.x).toBeCloseTo(6.5)
    await userEvent.keyboard('{Control>}zz{/Control}')
    expect(now().rooms).toMatchObject([{ type: 'bedroom', name: 'Blue room' }])
    await userEvent.keyboard('{Control>}y{/Control}{Control>}{Shift>}z{/Shift}{/Control}')
    expect(now().walls[0]!.b.x).toBeCloseTo(6.5)
    // The hub has it as well.
    expect((await onHub()).levels[0]!.rooms).toMatchObject([{ name: 'Blue room' }])
  })

  test('a drag that moves nothing leaves no old floor behind', async () => {
    await edit(home(level({ walls: box })))
    await tool('Select').click()
    await drag(at(2, 0), at(4, 0))
    const added: Level['items'] = [{ id: 'sofa', kind: 'sofa', x: 4, y: 3, rot: 0, w: 2, d: 0.9, h: 0.8 }]
    // Somebody puts a sofa there from another page.
    changeHome(home(level({ walls: box, items: added })))
    await tap(at(2, 0))
    await type('Length', '8,5')
    expect(now().walls[0]!.b.x).toBeCloseTo(8.5)
    expect(now().items).toHaveLength(1)
  })

  test('a tap with the room tool picks the room under it, and a name can be taken away again', async () => {
    await edit(home(level({ walls: box, rooms: [{ id: 'r', type: 'living', name: 'Living room', anchor: { x: 4, y: 3 } }] })))
    await userEvent.keyboard('r')
    await tap(at(4, 3))
    await expect.element(page.getByRole('heading', { name: 'Living room' })).toBeVisible()
    await button('Remove name').click()
    expect(now().rooms).toEqual([])
    // Too small for a room: nothing happens.
    await drag(at(4, 3), at(4.2, 3.2))
    expect(now().walls).toHaveLength(4)
  })

  test('walls are drawn corner after corner, with lengths typed in', async () => {
    await edit(home(level()))
    await tool('Wall').click()
    await tap(at(0, 0))
    await point(at(3, 0))
    await userEvent.keyboard('0{Enter}')
    await tap(at(4.5, 0))
    expect(now().walls, 'no length yet').toEqual([])
    await userEvent.keyboard('{Backspace}77{Backspace}{Backspace}4,,5{Enter}')
    await expect.poll(() => wallsOf(now())).toEqual([[0, 0, 4.5, 0]])
    await expect.element(page.getByText('Tap the next corner or type a length')).toBeVisible()
    // A length that was typed counts for a click as well.
    await point(at(4.5, 2))
    await userEvent.keyboard('3')
    await tap(at(4.5, 2))
    await tap(at(0, 3))
    // Back at the first corner the run is over.
    await tap(at(0, 0))
    expect(wallsOf(now())).toEqual([[0, 0, 4.5, 0], [4.5, 0, 4.5, 3], [4.5, 3, 0, 3], [0, 3, 0, 0]])
    await expect.element(page.getByText('Tap corner after corner, or drag one wall')).toBeVisible()
    // One wall in one go, across the room, is a thin partition.
    await drag(at(2, 0), at(2, 3))
    expect(wallsOf(now()).at(-1)).toEqual([2, 0, 2, 3])
    expect(now().walls.at(-1)!.thickness).toBe(0.15)
    // Escape and the button on the hint stop a run that was begun; what was not finished leaves nothing.
    await tap(at(6, 1))
    await userEvent.keyboard('{Escape}')
    await tap(at(6, 1))
    await page.getByRole('status').getByRole('button', { name: 'Done' }).click()
    await tap(at(6, 1))
    await userEvent.keyboard('{Enter}')
    expect(now().walls).toHaveLength(5)
    await userEvent.keyboard('{Escape}')
    await expect.element(tool('Select')).toHaveAttribute('aria-pressed', 'true')
  })

  test('the last wall of a room ends the run as well when its length is typed in', async () => {
    await edit(home(level()))
    await tool('Wall').click()
    for (const [x, end] of [[0, () => tap(at(0, 0))], [5, () => userEvent.keyboard('{Enter}')]] as const) {
      for (const [dx, y] of [[0, 0], [3, 0], [3, 3], [0, 3]] as const) await tap(at(x + dx, y))
      await point(at(x, 0))
      await userEvent.keyboard('3')
      await end()
      await expect.element(page.getByText('Tap corner after corner, or drag one wall')).toBeVisible()
      expect(contours(now())).toHaveLength(x ? 2 : 1)
    }
  })

  test('a wall and a corner are pulled to where they should be', async () => {
    await edit(home(level({ walls: box })))
    await drag(at(8, 3), at(9, 3))
    expect(wallsOf(now())).toEqual([[0, 0, 9, 0], [9, 0, 9, 6], [9, 6, 0, 6], [0, 6, 0, 0]])
    await drag(at(9, 6), at(9, 7), { middle: () => expect.poll(() => document.querySelector('.pe-guide')).not.toBeNull() })
    expect(now().walls[1]!.b).toEqual({ x: 9, y: 7 })
    await button('0.15').click()
    expect(now().walls[1]!.thickness).toBe(0.15)
    await button('Duplicate').click()
    expect(now().walls).toHaveLength(5)
    await userEvent.keyboard('{Delete}')
    expect(now().walls).toHaveLength(4)
    await tap(at(4, 0))
    await button('Delete').click()
    expect(now().walls).toHaveLength(3)
    // The button is gone and the keys work all the same.
    await userEvent.keyboard('{Control>}z{/Control}')
    expect(now().walls).toHaveLength(4)
  })

  test('when somebody else saves the plan in the middle of a drag, theirs stays', async () => {
    await edit(home(level({ walls: box })))
    await drag(at(8, 3), at(9, 3), { middle: () => useStore.setState({ home: home(level({ walls: box, name: 'Theirs' })) }) })
    expect(now()).toMatchObject({ name: 'Theirs', walls: box })
  })

  test('a wall covered a second time gets a second roof, and deleting one leaves the other', async () => {
    await edit(home(level({ walls: [...box, wall('a', 0, 8, 3, 8)] })))
    const cover = async () => {
      await tap(at(2.7, 8))
      await button('Cover with a roof').click()
      await expect.element(page.getByRole('heading', { name: 'Canopy' })).toBeVisible()
    }
    const roofs = () => now().items.filter((i) => i.kind === 'canopy')
    await cover()
    await userEvent.keyboard('{Shift>}' + '{ArrowUp}'.repeat(18) + '{/Shift}')
    const away = roofs()[0]!
    expect(away.y).toBeLessThan(4)
    await cover()
    expect(roofs()).toHaveLength(2)
    await userEvent.keyboard('{Delete}')
    expect(roofs()).toEqual([away])
  })
})

test('a room round another one says how large it is by itself, away from the walls of the other', async () => {
  const room = (id: string, x0: number, y0: number, x1: number, y1: number) => [wall(id + 'n', x0, y0, x1, y0), wall(id + 'e', x1, y0, x1, y1), wall(id + 's', x1, y1, x0, y1), wall(id + 'w', x0, y1, x0, y0)]
  // The middle of the outer one is 10 cm beside the inner one.
  await edit(home(level({ walls: [...room('out', 0, 0, 10, 10), ...room('in', 1, 2, 4.9, 8)] })))
  const labels = () => [...document.querySelectorAll('.pe-label')].map((e) => [e.querySelector('.pe-area')!.textContent, Number(/translate\((\S+)/.exec(e.getAttribute('transform')!)![1])] as const)
  const outer = labels().find(([area]) => area!.startsWith('76.6'))!
  expect(labels()).toHaveLength(2)
  expect(outer[1]).toBeGreaterThan(6)
  await tap(at(8, 1.5))
  await expect.element(panel().getByText(/^Area: 76\.6/)).toBeVisible()
  await type('Name', 'Hall')
  await expect.poll(() => now().rooms).toMatchObject([{ name: 'Hall' }])
})

test('of a switch over a socket the next tap takes the other one', async () => {
  const on = (id: string, kind: 'switch' | 'plug', height: number) => ({ id, deviceId: null, kind, rot: 0, anchor: { type: 'wall' as const, wallId: 'n', offset: 3, height, side: -1 as const } })
  await edit(home(level({ walls: box, placements: [on('up', 'switch', 1), on('down', 'plug', 0.3)] })))
  const spot = at(3, 0.15), title = () => document.querySelector('aside h2, aside h3')?.textContent
  await tap(spot)
  await expect.poll(title).toBe('Wall switch')
  await tap(spot)
  await expect.poll(title).toBe('Smart plug')
  // And it is the one that is dragged.
  await drag(spot, at(5, 0.15))
  expect(now().placements.map((p) => p.anchor.type === 'wall' && p.anchor.offset)).toEqual([3, 5])
})

test('a tap on the name of a number leaves the number as it is', async () => {
  await edit(home(level({ walls: box })))
  await tap(at(4, 0))
  await panel().getByText('Length').click()
  expect(now().walls).toEqual(box)
  await expect.element(field('Length')).toHaveFocus()
})

describe('doors, windows and what stands in the rooms', () => {
  test('a door goes into the wall beside the pointer, slides along it and turns round', async () => {
    await edit(home(level({ walls: box })))
    await tool('Door').click()
    await button('0.8 × 2.1').click()
    await tap(at(3, 0.6))
    expect(now().openings).toMatchObject([{ kind: 'door', wallId: 'n', offset: 3, width: 0.8 }])
    await userEvent.keyboard('n')
    await tap(at(8, 2))
    await userEvent.keyboard('g')
    await tap(at(4, 6))
    // There is no room for a second one in the same place.
    await tap(at(4, 6))
    expect(now().openings.map((o) => o.kind)).toEqual(['door', 'window', 'garage'])

    await userEvent.keyboard('v')
    // Held at its side it moves as far as the finger does.
    await drag(at(3.3, 0), at(4.3, 0))
    expect(now().openings[0]).toMatchObject({ offset: 4, wallId: 'n' })
    await drag(at(4, 0), at(5, 0))
    expect(now().openings[0]).toMatchObject({ offset: 5, wallId: 'n' })
    const { side } = now().openings[0]!
    await button('Open to the other side').click()
    await button('Hinges on the other end').click()
    expect(now().openings[0]).toMatchObject({ side: side === -1 ? 1 : -1, hinge: -1 })
    await type('Width', '1.6')
    await expect.element(button('Hinges on the other end')).not.toBeInTheDocument()
    await button('Width: Less').click()
    await button('0.9 × 2.1').click()
    await button('Height: More').click()
    expect(now().openings[0]).toMatchObject({ width: 0.9, height: 2.15 })
    await userEvent.keyboard('{ArrowRight}')
    await tap(at(5.05, 0))
    await userEvent.keyboard('{Shift>}{ArrowRight}{/Shift}')
    expect(now().openings[0]!.offset).toBeGreaterThan(5.2)

    await tap(at(8, 2))
    await type('Height above floor', '1.1')
    await button('Duplicate').click()
    expect(now().openings.filter((o) => o.kind === 'window')).toMatchObject([{ sill: 1.1 }, { sill: 1.1 }])
    await button('Close').click()
    await expect.element(page.getByRole('heading', { name: 'Ground floor: settings' })).toBeVisible()
  })

  test('in a basement things stand in its rooms and not in the earth beside them', async () => {
    const off = box.map((w) => ({ ...w, a: { x: w.a.x + 2, y: w.a.y }, b: { x: w.b.x + 2, y: w.b.y } }))
    await edit(home(level({ kind: 'basement', elevation: -2.5, walls: off })))
    await tool('Furnish').click()
    await button('Sofa').click()
    await tap(at(1, 3))
    expect(now().items).toEqual([])
    await tap(at(6, 3))
    expect(now().items).toMatchObject([{ kind: 'sofa', x: 6 }])
  })

  test('the first room of a basement is not drawn beside what stands there', async () => {
    const sofa = { id: 's', kind: 'sofa', x: 12, y: 3, w: 2, d: 0.9, h: 0.8, rot: 0 } as const
    await edit(home(level({ kind: 'basement', elevation: -2.5, walls: box.slice(0, 3), items: [sofa] })))
    await tool('Wall').click()
    await drag(at(0, 6), at(0, 0))
    await expect.element(page.getByText(/No wall can stand here/)).toBeVisible()
    expect(now().walls).toHaveLength(3)
    // A whole room beside it is refused in the same words, one that is too small in none.
    await page.getByRole('status').or(page.getByRole('alert')).getByRole('button', { name: 'Close' }).first().click()
    await tool('Room').click()
    await drag(at(1, 1), at(1.2, 5))
    await expect.element(page.getByText(/No wall can stand here/)).not.toBeInTheDocument()
    await drag(at(1, 1), at(5, 5))
    await expect.element(page.getByText(/No wall can stand here/)).toBeVisible()
    expect(now().walls).toHaveLength(3)
  })

  test('furniture is found, put against the wall, moved, turned, copied and thrown out', async () => {
    await edit(home(level({ walls: box })))
    await userEvent.keyboard('f')
    const search = page.getByRole('searchbox', { name: 'Search furniture and equipment' })
    await search.fill('no such thing')
    await expect.element(page.getByText('Nothing found')).toBeVisible()
    await search.fill('диван')
    await button('Sofa').click()
    await expect.element(page.getByText('Tap the plan to place: Sofa')).toBeVisible()
    await point(at(4, 0.6))
    await tap(at(4, 0.6))
    const sofa = () => now().items[0]!
    expect(sofa()).toMatchObject({ kind: 'sofa', x: 4, rot: 0 })
    expect(sofa().y - sofa().d / 2, 'its back is on the wall').toBeCloseTo(0.15)
    const px = 26 / (at(1, 0).x - at(0, 0).x)
    // It does not look into the wall, and what changed nothing is no step to take back.
    await drag(at(4, sofa().y + sofa().d / 2 + px), at(4, -1))
    expect(sofa().rot).toBe(0)
    await button('Undo').click()
    expect(now().items).toEqual([])
    await button('Redo').click()
    await tap(at(4, 0.6))

    await drag(at(sofa().x, sofa().y), at(4, 3))
    expect(sofa()).toMatchObject({ x: 4, y: 3 })
    // By the handle in front of it.
    await drag(at(4, 3 + sofa().d / 2 + px), at(1, 3))
    expect(sofa().rot).toBe(90)
    await button('Rotate 90°').click()
    expect(sofa().rot).toBe(180)
    await type('Rotation', '45')
    await type('Depth', '1')
    expect(sofa()).toMatchObject({ rot: 45, d: 1 })
    await tap(at(4, 3))
    await userEvent.keyboard('{ArrowLeft}{ArrowUp}{ArrowDown}{ArrowDown}{Control>}d{/Control}')
    expect(now().items).toHaveLength(2)
    expect(sofa()).toMatchObject({ x: expect.closeTo(3.95), y: expect.closeTo(3.05) })
    await userEvent.keyboard('{Backspace}')
    expect(now().items).toHaveLength(1)
    await userEvent.keyboard('{Escape}{Delete}')
    expect(now().items, 'nothing is selected any more').toHaveLength(1)
  })

  test('things are pulled out of the list onto the plan', async () => {
    await edit(home(level({ walls: box })))
    await tool('Furnish').click()
    const centre = (name: string) => { const r = button(name).element().getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 } }
    await page.getByRole('group', { name: 'Furnish' }).getByRole('button', { name: 'Bedroom' }).click()
    await expect.element(button('Double bed')).toBeVisible()
    await drag(centre('Double bed'), at(4, 3))
    await expect.poll(() => now().items.map((i) => i.kind)).toEqual(['bed_double'])
    // Dropped outside of the plan it is not there.
    await tool('Furnish').click()
    await page.getByRole('group', { name: 'Furnish' }).getByRole('button', { name: 'Bedroom' }).click()
    await expect.element(button('Double bed')).toBeVisible()
    const from = centre('Double bed')
    await drag(from, { x: from.x, y: 5 })
    expect(now().items).toHaveLength(1)
    await userEvent.keyboard('{Escape}')
    // Another tool chosen by its key lets go of what is carried.
    await page.getByRole('group', { name: 'Furnish' }).getByRole('button', { name: 'Bedroom' }).click()
    await expect.element(button('Double bed')).toBeVisible()
    await drag(centre('Double bed'), at(4, 3), { middle: () => userEvent.keyboard('w') })
    expect(now().items).toHaveLength(1)
    expect(document.querySelector('.pe-ghost')).toBeNull()
    await tool('Furnish').click()
    await page.getByRole('group', { name: 'Furnish' }).getByRole('button', { name: 'Bedroom' }).click()
    // An entry tapped twice is put back.
    await button('Wardrobe').click()
    await button('Wardrobe').click()
    await expect.element(page.getByText('Tap the plan to place: Wardrobe')).not.toBeInTheDocument()
  })

  test('devices get a place as well, and a height', async () => {
    await edit(home(level({ walls: box })))
    await tool('Furnish').click()
    await page.getByRole('group', { name: 'Furnish' }).getByRole('button', { name: 'Devices' }).click()
    await button('Camera').click()
    await point(at(4, 0.4))
    await tap(at(4, 0.4))
    expect(now().placements).toMatchObject([{ kind: 'camera', anchor: { type: 'wall', wallId: 'n', offset: 4 } }])
    await expect.element(page.getByText('Not linked to a device yet')).toBeVisible()
    await type('Mounting height', '2.2')
    await button('Rotation: More').click()
    expect(now().placements[0]).toMatchObject({ rot: 15, anchor: { height: 2.2 } })
    const c = now().placements[0]!
    await drag(at(4, 0.15), at(7.8, 3))
    expect(now().placements[0]).toMatchObject({ id: c.id, anchor: { type: 'wall', wallId: 'e' } })
    await button('Duplicate').click()
    expect(now().placements).toHaveLength(2)
  })

  test('nothing hangs above the fence it is on', async () => {
    await edit(home(level({ walls: [...box, wall('f', -3, -3, 11, -3, { fence: 1.5, thickness: 0.08 })], placements: [{ id: 'c', deviceId: null, kind: 'camera', rot: 0, anchor: { type: 'wall', wallId: 'f', offset: 4, height: 1.2, side: 1 } }] })))
    await tap(at(1, -3))
    await type('Mounting height', '2.5')
    expect(now().placements[0]!.anchor.height).toBe(1.5)
  })
})

describe('outside', () => {
  test('a narrow rug stays as it was drawn', async () => {
    await edit(home(level({ walls: box })))
    await tool('Furnish').click()
    await button('Rug').click()
    await drag(at(1, 1), at(3, 1.45))
    expect(now().items.at(-1)).toMatchObject({ kind: 'rug', x: 2, w: 2 })
    expect(now().items.at(-1)!.d).toBeCloseTo(0.45)
  })

  test('a pond and a gazebo are drawn at their size, panels follow the roof', async () => {
    await edit(home(level({ walls: box, items: [{ id: 'far', kind: 'tree', x: -8, y: 9, w: 2, d: 2, h: 4, rot: 0 }] })), '/editor?yard')
    await button('Pond or lake').click()
    await drag(at(-6, 1), at(-2, 4), { middle: () => expect.element(page.getByText('4.00 m')).toBeVisible() })
    expect(now().items.at(-1)).toMatchObject({ kind: 'pond', x: -4, y: 2.5, w: 4, d: 3 })
    await userEvent.keyboard('f')
    await button('Gazebo').click()
    await tap(at(-4, 7))
    const gazebo = now().items.at(-1)!
    expect(gazebo).toMatchObject({ kind: 'gazebo', x: -4, y: 7 })
    await type('Height', '2.5')
    for (const [x, y] of [[4, 3], [-4, 7]] as const) {
      await userEvent.keyboard('f')
      await page.getByRole('searchbox').fill('solar panels')
      await page.getByRole('complementary').getByRole('button', { name: /solar/i }).first().click()
      await tap(at(x, y))
    }
    expect(now().items.filter((i) => i.kind === 'solar')).toHaveLength(2)
    await button('On the ground').click()
    await type('Tilt', '30')
    await type('Peak power, kWp', '3')
    expect(now().items.at(-1)).toMatchObject({ mount: 'ground', energy: { kwp: 3, tiltDeg: 30 } })
  })

  test('a garage joins the house with its door, an annex without', async () => {
    await edit(home(level({ walls: box })))
    for (const [name, x, y] of [['Garage', 8.5, 3], ['Annex', 3, 6.3]] as const) {
      await userEvent.keyboard('f')
      await page.getByRole('group', { name: 'Furnish' }).getByRole('button', { name: 'Buildings' }).click()
      await panel().getByRole('button', { name, exact: true }).last().click()
      await point(at(x, y))
      await tap(at(x, y))
      await expect.poll(() => now().walls.length).toBe(name === 'Garage' ? 7 : 10)
    }
    expect(now().rooms).toMatchObject([{ type: 'garage', name: 'Garage' }])
    expect(now().openings).toMatchObject([{ kind: 'garage' }])
  })

  test('the fence goes round everything or where it is drawn, and stays on the ground', async () => {
    const far = level({ id: 'u', name: 'Upstairs', walls: box.map((w) => ({ ...w, id: 'u' + w.id })), elevation: 3 })
    await edit(home(level({ walls: box }), far))
    await tool('Fence').click()
    await button('Close').first().click()
    await expect.element(tool('Select')).toHaveAttribute('aria-pressed', 'true')
    await tool('Fence').click()
    await button('1.5').click()
    await drag(at(-1, 1), at(-1, 5))
    expect(now().walls.at(-1)).toMatchObject({ fence: 1.5, thickness: 0.08 })
    await userEvent.keyboard('{Control>}z{/Control}')
    // What was begun as a fence does not end as a wall of the house.
    await drag(at(-1, 1), at(-1, 5), { middle: () => userEvent.keyboard('v') })
    expect(now().walls).toHaveLength(4)
    await tool('Fence').click()
    await button('Fence everything in').click()
    expect(now().walls.filter((w) => w.fence)).toHaveLength(4)
    await userEvent.keyboard('{Home}')
    await tool('Garage').click()
    await tap(at(4, 9))
    await tool('Select').click()
    await tap(at(-3, 3))
    await type('Height', '2')
    expect(now().walls.filter((w) => w.fence === 2)).toHaveLength(1)
    // There is nothing to fence in upstairs, so the pointer selects there instead of drawing.
    await tool('Fence').click()
    await page.getByRole('tab', { name: 'Upstairs' }).click()
    await expect.element(tool('Select')).toHaveAttribute('aria-pressed', 'true')
    await drag(at(1, 1), at(4, 1))
    expect(plan().levels[1]!.walls).toHaveLength(4)
  })
})

describe('levels and the house', () => {
  test('levels are added, named, taken away and brought back', async () => {
    await edit(home(level({ walls: box })))
    const add = async (name: string) => { await button('Add level').click(); await page.getByRole('menuitem', { name }).click() }
    await add('Floor above')
    await expect.element(page.getByRole('tab', { name: 'Floor 2: settings' })).toHaveAttribute('aria-selected', 'true')
    expect(plan().levels[1]).toMatchObject({ name: 'Floor 2', elevation: 3 })
    expect(plan().levels[1]!.walls).toHaveLength(4)
    await add('Attic')
    await button('Add level').click()
    await expect.element(page.getByRole('menuitem', { name: 'Attic' })).toBeDisabled()
    await page.getByRole('checkbox', { name: 'Start from the outer walls' }).click()
    await page.getByRole('menuitem', { name: 'Basement' }).click()
    await expect.poll(() => plan().levels.map((l) => [l.kind, l.walls.length])).toEqual([['basement', 0], ['floor', 4], ['floor', 4], ['attic', 4]])
    await tool('Select').click()
    await type('Level name', 'Cellar')
    await type('Ceiling height', '2')
    expect(plan().levels[0]).toMatchObject({ name: 'Cellar', height: 2, elevation: expect.closeTo(-2.3) })
    await button('Delete level').click()
    await button('Cancel').click()
    await button('Delete level').click()
    await expect.element(page.getByText('Delete “Cellar” with everything on it?')).toBeVisible()
    await page.getByRole('alertdialog').getByRole('button', { name: 'Delete' }).click()
    expect(plan().levels).toHaveLength(3)
    await button('Undo').click()
    expect(plan().levels[0]!.name).toBe('Cellar')
    await button('Redo').click()
    await expect.element(page.getByRole('tab', { name: 'Cellar' })).not.toBeInTheDocument()
  })

  test('a plan without a level offers the first floor', async () => {
    await edit(home(level())) // The canvas is what the helper waits for.
    changeHome(home())
    await button('Add the first floor').click()
    await expect.poll(() => plan().levels).toMatchObject([{ name: 'Ground floor', kind: 'floor' }])
    await drag(at(0, 0), at(3, 3))
    expect(now().walls).toHaveLength(4)
  })

  test('the roof and the north are set for the whole house', async () => {
    await edit(home(level({ walls: box })))
    await button('Flat').click()
    expect(plan().roof).toBe('flat')
    await type('Plan top faces', '30')
    expect(plan().northDeg).toBe(30)
    const arrow = page.getByRole('button', { name: /^North/ }), r = arrow.element().getBoundingClientRect(), c = { x: r.x + r.width / 2, y: r.y + r.height / 2 }
    await drag({ x: c.x, y: c.y - 15 }, { x: c.x + 60, y: c.y })
    expect(plan().northDeg, 'north is to the right now, so the top faces west').toBe(270)
    await arrow.element().focus()
    await userEvent.keyboard('{ArrowRight}{ArrowRight}{ArrowLeft}x')
    expect(plan().northDeg).toBe(275)
  })
})

describe('looking round the plan', () => {
  const scale = () => at(1, 0).x - at(0, 0).x
  test('the wheel and the trackpad zoom to the pointer and pan', async () => {
    await edit(home(level({ walls: box })))
    const z = scale(), p = at(2, 2)
    await wheel(p, -120)
    await expect.poll(scale).toBeGreaterThan(z * 1.1)
    expect(at(2, 2), 'what is under the pointer stays there').toEqual({ x: expect.closeTo(p.x, 0), y: expect.closeTo(p.y, 0) })
    await wheel(p, 30, { modifiers: 2 })
    await expect.poll(scale).toBeLessThan(z * 1.1)
    const before = at(0, 0), kept = scale()
    await wheel(p, 12, { deltaX: 20 })
    await expect.poll(() => Math.round(at(0, 0).x - before.x)).toBe(-20)
    expect(Math.round(at(0, 0).y - before.y)).toBe(-12)
    expect(scale()).toBeCloseTo(kept)
    await button('Fit to screen').click()
    await expect.poll(scale).toBeCloseTo(z)
  })

  test('large grounds are fitted to a small screen as a whole', async () => {
    await page.viewport(360, 740)
    const corners = [[0, 0], [80, 0], [80, 40], [0, 40]] as const
    await edit(home(level({ walls: corners.map(([x, y], i) => ({ id: 'f' + i, a: { x, y }, b: { x: corners[(i + 1) % 4]![0], y: corners[(i + 1) % 4]![1] }, thickness: 0.08, fence: 1.8 })) })))
    const z = scale()
    expect([at(0, 0).x > 0, at(80, 0).x < 360]).toEqual([true, true])
    await wheel(at(40, 20), -120)
    await expect.poll(scale).toBeGreaterThan(z * 1.1)
    for (let i = 0; i < 3; i++) await wheel(at(40, 20), 120)
    await expect.poll(scale).toBeCloseTo(z)
    await page.viewport(1470, 830)
  })

  test('the empty plan, the middle button and the space bar move it', async () => {
    await edit(home(level({ walls: box })))
    const by = async (go: () => Promise<unknown>) => { const a = at(0, 0); await go(); const b = at(0, 0); return [Math.round(b.x - a.x), Math.round(b.y - a.y)] }
    expect(await by(() => drag(at(4, 3), { x: at(4, 3).x + 50, y: at(4, 3).y + 30 }))).toEqual([50, 30])
    expect(await by(() => drag(at(0, 0), { x: at(0, 0).x + 40, y: at(0, 0).y }, { button: 'middle' }))).toEqual([40, 0])
    await tap(at(4, 3))
    await userEvent.keyboard('{ >}')
    expect(await by(() => drag(at(0, 0), { x: at(0, 0).x + 40, y: at(0, 0).y }))).toEqual([40, 0])
    await userEvent.keyboard('{/ }')
    expect(now().walls).toEqual(box)
    // Let go after a tap on a button, it is let go all the same.
    await userEvent.keyboard('{ >}')
    await tool('Wall').click()
    await userEvent.keyboard('{/ }')
    expect(await by(() => drag(at(2, 3), at(5, 3)))).toEqual([0, 0])
    expect(now().walls).toHaveLength(5)
    await userEvent.keyboard('{Home}')
    expect(at(4, 3).x).toBeGreaterThan(0)
  })

  test('two fingers pinch and move it, one draws and sees what it covers', async () => {
    await page.viewport(420, 800)
    await edit(home(level({ walls: box })))
    const z = scale(), c = at(4, 3)
    await fingers([{ x: c.x - 40, y: c.y }, { x: c.x - 80, y: c.y }], [{ x: c.x + 40, y: c.y }, { x: c.x + 80, y: c.y }])
    expect(scale() / z).toBeCloseTo(2, 0)
    await button('Fit to screen').click()
    await tool('Wall').click()
    await fingers([at(4, 0), at(4, 6)])
    expect(now().walls).toHaveLength(5)
    await userEvent.keyboard('{Escape}{Escape}')
    await fingers([at(4, 3), at(5, 3)])
    expect(now().walls.at(-1)!.a.x).toBeGreaterThan(4.5)
    // On a phone the settings of a level are behind its tab.
    await page.getByRole('tab', { name: 'Ground floor: settings' }).click()
    await expect.element(page.getByRole('heading', { name: 'Ground floor: settings' })).toBeVisible()
    await button('Close').click()
    await expect.element(page.getByRole('heading', { name: 'Ground floor: settings' })).not.toBeInTheDocument()
    await page.viewport(1470, 830)
  })
})
