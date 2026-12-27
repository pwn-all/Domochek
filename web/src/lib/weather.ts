import { outsideSensor, partsOf, wholeStation } from './climate'
import { Cloud, CloudDrizzle, CloudFog, CloudHail, CloudLightning, CloudRain, CloudSnow, CloudSun, Moon, Sun, type LucideIcon } from 'lucide-react'
import { useEffect, useMemo, useState } from 'react'
import { useShallow } from 'zustand/react/shallow'
import { ApiError, get } from './api'
import { attempt, useStore } from './store'
import { sunAt } from './sun'
import type { Device, Id } from './types'

export interface Forecast {
  utc_offset_seconds?: number
  current: { temperature_2m: number; relative_humidity_2m: number; weather_code: number; wind_speed_10m: number; wind_direction_10m?: number }
  hourly: Record<string, number[]> & { time: number[] }
  daily: { time: number[]; weather_code: number[]; temperature_2m_max: number[]; temperature_2m_min: number[]; precipitation_sum: number[] }
}

export const CONDITIONS = ['sunny', 'partly', 'cloudy', 'fog', 'rain', 'thunder', 'hail', 'snow'] as const
export type Condition = (typeof CONDITIONS)[number]
/** The weather outside right now, from the station, the forecast or both. */
export interface Weather {
  condition: Condition | null
  /** How much of it, 0…1. */
  strength: number
  temp: number | null
  humidity: number | null
  /** m/s, and the bearing it blows from. */
  wind: number
  from: number
  night: boolean
  /** Some of it comes from Open-Meteo, whose licence asks for a link beside the data. */
  area: boolean
}

/** WMO weather codes. */
export function fromCode(code: number): [Condition, number] {
  if (code === 0) return ['sunny', 1]
  if (code <= 2) return ['partly', code / 2]
  if (code === 3) return ['cloudy', 1]
  if (code <= 48) return ['fog', 1]
  if (code <= 57) return ['rain', 0.25]
  // Light freezing rain and snow grains: here the last digit is no strength.
  if (code === 66 || code === 77) return [code === 66 ? 'rain' : 'snow', 0.37]
  if (code <= 77) return [code <= 67 ? 'rain' : 'snow', Math.min(1, 0.2 + (code % 10) / 6)]
  if (code <= 82) return ['rain', (code - 79) / 3]
  if (code <= 86) return ['snow', (code - 84) / 2]
  return [code === 95 ? 'thunder' : 'hail', 1]
}
const ICON: Record<Condition, LucideIcon> = { sunny: Sun, partly: CloudSun, cloudy: Cloud, fog: CloudFog, rain: CloudRain, thunder: CloudLightning, hail: CloudHail, snow: CloudSnow }
export const conditionIcon = (c: Condition, strength = 1, night = false): LucideIcon => (c === 'sunny' && night ? Moon : c === 'rain' && strength < 0.3 ? CloudDrizzle : ICON[c])
export const skyIcon = (code: number) => conditionIcon(...fromCode(code))

const num = (v: unknown) => (typeof v === 'number' ? v : null)

/** What the station measures beats the forecast; the forecast knows what no station does: clouds, thunder, hail. `dripping`: its rain gauge has just moved. */
export function weatherNow(station: Device | undefined, area: Forecast | null, altitude: number, dripping = false): Weather | null {
  if (!station && !area) return null
  const all = station?.state ?? {}, told = CONDITIONS.find((c) => c === all.condition)
  // A virtual station makes its numbers up, so a real forecast wins over it.
  const own = area && !told && station?.adapter === 'demo' ? {} : all
  const temp = num(own.temperature) ?? area?.current.temperature_2m ?? null
  // Grams in a cubic metre are no per cent.
  const damp = (station?.capabilities.find((c) => c.id === 'humidity')?.unit ?? '%') === '%' ? num(own.humidity) : null
  const rest = {
    temp, humidity: damp ?? area?.current.relative_humidity_2m ?? null, night: altitude < -2,
    wind: num(own.wind_speed) ?? area?.current.wind_speed_10m ?? 2, from: num(own.wind_direction) ?? area?.current.wind_direction_10m ?? 240, area: !!area,
  }
  if (told) return { ...rest, condition: told, strength: 0.8, area: false }
  let [condition, strength]: [Condition | null, number] = area ? fromCode(area.current.weather_code) : [null, 1]
  const perHour = station?.capabilities.some((c) => c.id === 'rain' && c.unit === 'mm/h')
  // Some only say that it rains.
  const rate = num(own.rain_rate) ?? (perHour ? num(own.rain) : null) ?? (own.raining === false ? 0 : null)
  if (rate === 0 && condition === 'rain') condition = 'cloudy'
  const lux = num(own.illuminance)
  // Its own light tells how clear it is, also under a forecast that thinks otherwise. Fog and storms it does not know.
  if (lux !== null && (!condition || (altitude >= 8 && ['sunny', 'partly', 'cloudy'].includes(condition)))) {
    // Full sun gives about 120 000 lx straight above. Near the horizon light says nothing about clouds.
    const share = lux / (120_000 * Math.sin((altitude * Math.PI) / 180))
    condition = altitude < 8 || share > 0.45 ? 'sunny' : share > 0.18 ? 'partly' : 'cloudy'
    strength = 1
  }
  // Its own word for how hard it rains goes before what a moving count tells.
  if (rate ?? (own.raining === true || (dripping && own === all))) {
    if (condition !== 'thunder' && condition !== 'hail') condition = temp !== null && temp <= 1 ? 'snow' : 'rain'
    strength = Math.min(1, 0.3 + (rate ?? 1) / 6)
  }
  return { ...rest, condition: condition ?? (rate === 0 ? 'sunny' : null), strength }
}

const gauges = new Map<Id, { total: number; at: number }>()
/** Most gauges only count millimetres up: it rains while the count moves. `missed`: nobody knows when it did.
 *  shortcut: a page opened in the rain learns of it at the next tick of the gauge, ask the hub for the last change if that is too late. */
export function drips(d: Device, missed = false): boolean {
  const total = d.state.rain, last = gauges.get(d.id)
  if (typeof total !== 'number') return false
  if (!last || total < last.total) gauges.set(d.id, { total, at: 0 })
  else if (total > last.total) gauges.set(d.id, { total, at: missed ? last.at : Date.now() })
  return Date.now() - gauges.get(d.id)!.at < 10 * 60_000
}

// Also while another page is open: rain that fell an hour ago is not found out about by coming home.
useStore.subscribe((s, was) => {
  if (s.devices !== was.devices) for (const d of Object.values(s.devices)) if (d !== was.devices[d.id] && d.state?.rain !== undefined) drips(d, was.link !== 'live' || !was.devices[d.id]?.online)
})

/** Weather for the home's area; null until it arrives, and for good when the owner has not allowed asking for it. */
export function useForecast(): Forecast | null {
  const place = useStore((s) => (s.settings?.forecast && s.settings.location ? `${s.settings.location.lat} ${s.settings.location.lon}` : null))
  const [area, setArea] = useState<Forecast | null>(null), ready = useStore((s) => s.link === 'live')
  useEffect(() => setArea(null), [place])
  useEffect(() => {
    let live = true
    if (!place || !ready) return
    const load = () => {
      const f = get<Forecast | null>('/weather')
      // The hub is there and has no forecast any more: that of this morning is not the weather now.
      f.then((f) => live && f && setArea(f), (e) => live && e instanceof ApiError && e.status && setArea(null))
      return f
    }
    void attempt(load())
    // The hub itself asks every half an hour at most.
    const i = setInterval(() => void load().catch(() => {}), 10 * 60_000)
    return () => { live = false; clearInterval(i) }
  }, [place, ready])
  return area
}

export function useWeather(): Weather | null {
  const station = useStore((s) => {
    const on = Object.values(s.devices).filter((d) => d.online)
    // A virtual station that is told to show rain shows it, whatever else hangs outside.
    return on.find((d) => d.adapter === 'demo' && CONDITIONS.some((c) => c === d.state.condition)) ?? outsideSensor(s.home, on)
  }), place = useStore((s) => s.settings?.location ?? null), parts = useStore(useShallow((s) => (station ? partsOf(s.home, station, Object.values(s.devices)) : [])))
  const area = useForecast(), dripping = !!station && [station, ...parts].some((d) => drips(d)), [, again] = useState(0), altitude = Math.round(sunAt(Date.now(), place).altitude)
  // A gauge that stands still says nothing more, and the sun sets without a word: somebody has to look at the clock.
  useEffect(() => {
    const i = setInterval(() => again((n) => n + 1), 60_000)
    return () => clearInterval(i)
  }, [])
  const home = useStore((s) => s.home)
  return useMemo(() => weatherNow(station && wholeStation(home, station, parts), area, altitude, dripping), [home, station, parts, area, altitude, dripping])
}
