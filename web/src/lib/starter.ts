import { tr } from '../i18n'
import { addBuilding, addLevel, addOpening, addRoomRect, attachRect, BUILDINGS, inLevel, newItem } from '../editor/ops'
import { fitOpening, projectOnWall, wallLength } from './geometry'
import type { Home, Level, OpeningKind, Pt, Wall } from './types'

export interface StarterOptions {
  kind: Home['kind']
  name: string
  /** Rooms and floors get their names in it. */
  lang: string
  /** Floors above ground. */
  floors: number
  /** Area of one floor in m²; 0 starts with empty sheets. */
  area: number
  roof: 'gable' | 'flat'
  extras: Record<'basement' | 'attic' | 'garage' | 'annex' | 'solar' | 'battery' | 'ev', boolean>
}

export function starterHome(o: StarterOptions): Home {
  const floorName = (i: number) => (o.kind === 'apartment' && o.floors === 1 ? tr('Apartment', 'Квартира') : tr('Floor {n}', 'Этаж {n}').replace('{n}', String(i)))
  const ground: Level = { id: 'l0', name: floorName(1), kind: 'floor', elevation: 0, height: 2.7, walls: [], openings: [], rooms: [], items: [], placements: [] }
  let home: Home = { name: o.name, kind: o.kind, northDeg: 0, roof: o.kind === 'house' ? o.roof : 'none', levels: [ground] }

  const half = (v: number) => Math.round(v * 2) / 2
  const w = half(Math.sqrt(o.area * 1.25)), d = w ? half(o.area / w) : 0
  if (o.area) home = inLevel(home, 'l0', (l) => addRoomRect(l, { x: 0, y: 0 }, { x: w, y: d }) ?? l)

  // Upper levels copy the bare outline, so they come before the garage.
  for (let i = 2; i <= o.floors; i++) home = addLevel(home, 'floor', floorName(i), o.area > 0).home
  if (o.extras.attic) home = addLevel(home, 'attic', tr('Attic', 'Чердак'), o.area > 0).home
  if (o.extras.basement) home = addLevel(home, 'basement', tr('Basement', 'Подвал'), o.area > 0).home

  const build = (kind: keyof typeof BUILDINGS, near: Pt) => {
    const size = BUILDINGS[kind], level = home.levels.find((l) => l.id === 'l0')!
    home = addBuilding(home, 'l0', kind, attachRect(level, near, size.w, size.d)) ?? home
  }
  if (o.extras.garage) build('garage', { x: w + 0.5, y: d / 2 })
  if (o.extras.annex) build('annex', { x: -0.5, y: d / 2 })

  const put = (levelId: string, kind: string, at: Pt, rot = 0) => {
    const item = { ...newItem(kind)!, ...at, rot }
    home = inLevel(home, levelId, (l) => ({ ...l, items: [...l.items, item] }))
  }
  if (o.extras.solar) {
    const top = home.levels.at(-1)!.id
    put(top, 'solar', { x: Math.max(2, w * 0.27), y: d * 0.75 })
    if (w > 8) put(top, 'solar', { x: w * 0.73, y: d * 0.75 })
  }
  if (o.extras.battery) put('l0', 'battery', { x: Math.max(1, w - 0.6), y: 0.35 })
  if (o.extras.ev) put('l0', 'ev_charger', { x: w ? w * 0.75 : 2, y: d ? d + 0.3 : 1 })
  // An outline with a front door and windows already reads as a house. They come last, so they keep clear of the garage and the annex.
  if (o.area)
    for (const level of home.levels) {
      if (level.kind === 'basement') continue
      const open = (wall: Wall, kind: OpeningKind, offset: number, width: number, height: number, sill: number) =>
        (home = inLevel(home, level.id, (l) => {
          const side = projectOnWall(wall, { x: w / 2, y: d / 2 }).side
          const fitted = fitOpening(l, { id: '', wallId: wall.id, kind, offset, width, height, sill, ...(kind === 'door' && { side }) })
          return fitted ? addOpening(l, fitted) : l
        }))
      const ground = level.id === 'l0'
      for (const wall of level.walls) {
        const on = (axis: 'x' | 'y', v: number) => Math.abs(wall.a[axis] - v) < 0.01 && Math.abs(wall.b[axis] - v) < 0.01
        const front = ground && on('y', d), len = wallLength(wall)
        if (!(on('y', 0) || on('y', d) || (on('x', 0) && !(ground && o.extras.annex)) || (on('x', w) && !(ground && o.extras.garage)))) continue
        if (front) open(wall, 'door', len / 2, 1, 2.1, 0)
        // One window for every three and a half metres, evenly spread; the door takes the middle of the front.
        const n = Math.max(front ? 2 : 1, Math.floor(len / 3.5))
        for (let i = 0; i < n; i++) open(wall, 'window', (len * (i + 0.5)) / n, 1.4, 1.4, 0.9)
      }
    }
  // Ids that depend on the answers alone: the preview grows new floors instead of rebuilding the old ones.
  let floor = 0
  return { ...home, levels: home.levels.map((l) => ({ ...l, id: l.kind === 'floor' ? 'l' + floor++ : l.kind })) }
}
