import { expect, test } from 'vitest'
import { insideNow, outsideSensor, placeOf, wholeStation } from './climate'
import { sampleHome } from './sample'
import type { Device, DeviceKind, Home, Placement } from './types'

const device = (id: string, kind: DeviceKind, state: Device['state'], online = true) => ({ id, name: id, kind, state, online, capabilities: [] }) as unknown as Device

test('the rain gauge and the wind sensor of a station belong to it', () => {
  const part = (id: string, state: Device['state'], adapter = 'netatmo') => ({ ...device(id, 'weather', state), adapter, capabilities: Object.keys(state).map((id) => ({ id, type: 'number' })) }) as Device
  const all = [part('yard', { temperature: 9, battery: 80 }), part('rain', { rain: 3, battery: 10 }), part('wind', { wind_speed: 4, temperature: 1 }), part('toy', { humidity: 50 }, 'demo')]
  const whole = wholeStation(null, all[0]!, all)
  expect(whole.name, 'whoever has told something is named').toBe('yard, rain, wind')
  expect([whole.id, whole.state, whole.capabilities.map((c) => c.id)]).toEqual(['yard', { temperature: 9, battery: 80, rain: 3, wind_speed: 4 }, ['temperature', 'battery', 'rain', 'wind_speed']])
})

test('what hangs outside does not warm the rooms', () => {
  const home = sampleHome(), at = (deviceId: string, x: number, y: number): Placement => ({ id: 'p' + deviceId, deviceId, kind: 'climate_sensor', rot: 0, anchor: { type: 'point', x, y, height: 1 } })
  home.levels[0]!.placements.push(at('yard', -3, -3), at('room', 2, 2))
  const yard = device('yard', 'climate_sensor', { temperature: 2 }), room = device('room', 'climate_sensor', { temperature: 20, humidity: 40 })
  const all = [yard, room, device('loose', 'thermostat', { temperature: 24 }), device('boiler', 'boiler', { temperature: 60 }), device('silent', 'ac', { temperature: 30 }, false)]
  const now = insideNow(home, all)
  expect([now.count, now.told, now.temp, now.humidity, now.cold?.d.id, now.hot?.d.id]).toEqual([3, 2, 22, 40, 'room', 'loose'])
  const grams = { ...device('grams', 'climate_sensor', { humidity: 9 }), capabilities: [{ id: 'humidity', type: 'number', unit: 'g/m³' }] } as Device
  expect(insideNow(home, [...all, grams]).humidity, 'grams of water are no per cent').toBe(40)
  expect(outsideSensor(home, all)).toBe(yard)
  expect(outsideSensor(home, [yard, device('w', 'weather', {})])?.id).toBe('w')
  const bare: Home = { ...home, levels: [{ ...home.levels[0]!, walls: [], rooms: [], openings: [], items: [] }] }
  expect(outsideSensor(bare, [yard]), 'grounds without any walls').toBe(yard)
  const shed = [[4, 8, 4, 5], [4, 5, 8, 5], [8, 5, 8, 8]].map(([ax, ay, bx, by], i) => ({ id: 's' + i, a: { x: ax!, y: ay! }, b: { x: bx!, y: by! }, thickness: 0.1 }))
  const garden = (walls: typeof shed, elevation = 0): Home => ({ ...bare, levels: [{ ...bare.levels[0]!, walls, elevation }] }), closed = [...shed, { id: 's3', a: { x: 8, y: 8 }, b: { x: 4, y: 8.1 }, thickness: 0.1 }]
  expect([outsideSensor(garden(shed), [yard]), outsideSensor(garden(shed), [room]), outsideSensor(garden(shed, -2.5), [yard])], 'beside a shelter in the garden, but not in a cellar').toEqual([yard, room, undefined])
  const inside: Home = { ...garden(closed.map((w) => ({ ...w, fence: undefined }))) }
  inside.levels[0]!.placements = [at('room', 6, 6)]
  expect(outsideSensor(inside, [room]), 'walls all round').toBeUndefined()
  // A terrace is a room of the plan, and what is not on the plan only has its name.
  const roomId = home.levels[0]!.rooms[0]!.id, balcony: Home = { ...home, levels: home.levels.map((l) => ({ ...l, rooms: l.rooms.map((r) => (r.id === roomId ? { ...r, type: 'terrace' } : r)), placements: [...l.placements, { ...at('warm', 2, 2), roomId }] })) }
  expect([insideNow(balcony, [device('warm', 'climate_sensor', { temperature: 4 })]).count, insideNow(home, [{ ...yard, id: 'new', name: 'Уличный термометр' }, { ...yard, id: 'x', name: 'Outdoor thermometer' }, { ...yard, id: 'y', name: 'Kitchen' }]).count]).toEqual([0, 1])
  const read = (d: Device): Device => ({ ...d, adapter: 'bluetooth', capabilities: Object.keys(d.state).map((id) => ({ id, type: 'number' })) }), gauge = read(device('w', 'weather', { rain: 3 }))
  expect(wholeStation(home, gauge, [gauge, read(yard), read(room)]).state, 'a rain gauge and a thermometer outside').toEqual({ rain: 3, temperature: 2 })
  expect(outsideSensor(home, [{ ...device('w', 'weather', {}), adapter: 'demo' }, yard]), 'a virtual station makes its numbers up').toBe(yard)
  const wish = { ...device('heater', 'heater', { temperature: 28 }), capabilities: [{ id: 'temperature', type: 'number' as const, writable: true }] }
  expect(insideNow(home, [room, wish]), 'what somebody wants is not how warm it is').toMatchObject({ count: 1, temp: 20 })
  const light = { ...device('light', 'climate_sensor', { temperature: 3000 }), capabilities: [{ id: 'temperature', type: 'number' as const, unit: 'K' }] }
  expect(insideNow(home, [room, light]), 'the colour of a light').toMatchObject({ count: 1, temp: 20 })
  const station = { ...device('w', 'weather', { temperature: 28, rain: 1 }), capabilities: [...wish.capabilities, { id: 'rain', type: 'number' as const }] }
  expect(wholeStation(home, station, [station]).state, 'nor what it is outside').toEqual({ rain: 1 })
  expect(wholeStation(home, station, [station, read(yard)]).state).toEqual({ rain: 1, temperature: 2 })
  expect(insideNow(home, [yard])).toEqual({ count: 0, told: 0, temp: null, humidity: null })
})

test('how damp somebody wants it is not how damp it is', () => {
  const of = (id: string, humidity: number, writable: boolean): Device => ({ id, name: id, kind: 'climate_sensor', adapter: 'mqtt', online: true, lastSeen: null, state: { temperature: 21, humidity }, capabilities: [{ id: 'temperature', type: 'number', unit: '°C' }, { id: 'humidity', type: 'number', unit: '%', writable }] })
  expect(insideNow(null, [of('a', 40, false), of('b', 80, true)]).humidity).toBe(40)
})

test('two sensors of one room are told apart', () => {
  const home = sampleHome(), { id: roomId, name } = home.levels[0]!.rooms.find((r) => r.name)!
  const [air, heat] = ['air', 'heat'].map((id) => device(id, 'climate_sensor', { temperature: 20 })) as [Device, Device]
  for (const { id } of [air, heat]) home.levels[0]!.placements.push({ id: 'p' + id, deviceId: id, kind: 'climate_sensor', roomId, rot: 0, anchor: { type: 'point', x: 2, y: 2, height: 1 } })
  expect([placeOf(home, air, [air]), placeOf(home, air, [air, heat]), placeOf(home, device('loose', 'heater', {}), [air])]).toEqual([name, `${name}, air`, 'loose'])
  const kitchen = { ...air, name: `Sensor, ${name}` }
  expect(placeOf(home, kitchen, [kitchen, heat])).toBe(kitchen.name)
})
