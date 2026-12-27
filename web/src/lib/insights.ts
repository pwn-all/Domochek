import { useEffect, useState } from 'react'
import { strings } from '../i18n'
import { get, type Insight } from './api'
import { ago, kwh, money, number, placeOf } from './format'
import { dangerOf, says } from './device-ui'
import { useStore } from './store'
import type { Device, Id } from './types'

const t = strings({
  en: {
    leak: 'Water detected: {name}', smoke: 'Smoke detected: {name}', gas_leak: 'Gas detected: {name}', offline: '{name} has not answered since {since}', battery_low: 'Replace the battery soon: {name}, {percent}%', battery_flag: 'Replace the battery soon: {name}', co2_high: 'Air the room: {name} shows {ppm} ppm CO₂',
    humidity_high: 'Humid for a whole day, mould can grow: {name}, {percent}%', open_while_heating: 'Heating while this is open: {name}', base_load: 'The house draws {watts} W while everyone sleeps, about {cost} a year',
    usage_high: '{percent}% more electricity than usual by this hour: {kwh} instead of {usual}', usage_low: '{percent}% less electricity than usual by this hour',
    soil_dry: 'Water the plant: {name}, soil moisture {percent}%', food_low: 'Put in more food: {name}, {percent}% left', litter_low: 'Top up the litter: {name}, {percent}% left', water_low: 'Fill up the water: {name}, {percent}% left', liquid_low: 'The liquid is running out: {name}, {percent}% left', beans_low: 'Add coffee beans: {name}, {percent}% left', empty_it: 'Time to empty it: {name} is {percent}% full', fault: '{name} reports a fault',
  },
  ru: {
    leak: 'Обнаружена вода: {name}', smoke: 'Обнаружен дым: {name}', gas_leak: 'Обнаружен газ: {name}', offline: '{name}: нет ответа, последний раз {since}', battery_low: 'Пора менять батарейку: {name}, {percent}%', battery_flag: 'Пора менять батарейку: {name}', co2_high: 'Проветрите: {name}, CO₂ {ppm} ppm',
    humidity_high: 'Влажно уже сутки, может появиться плесень: {name}, {percent}%', open_while_heating: 'Отопление работает, а здесь открыто: {name}', base_load: 'Пока все спят, дом потребляет {watts} Вт, это около {cost} в год',
    usage_high: 'К этому часу потрачено на {percent}% больше обычного: {kwh} вместо {usual}', usage_low: 'К этому часу потрачено на {percent}% меньше обычного',
    soil_dry: 'Пора полить: {name}, влажность почвы {percent}%', food_low: 'Досыпьте корм: {name}, осталось {percent}%', litter_low: 'Добавьте наполнитель: {name}, осталось {percent}%', water_low: 'Долейте воду: {name}, осталось {percent}%', liquid_low: 'Жидкость заканчивается: {name}, осталось {percent}%', beans_low: 'Досыпьте зёрна: {name}, осталось {percent}%', empty_it: 'Пора опустошить: {name}, заполнено на {percent}%', fault: '{name}: устройство сообщает о неисправности',
  },
})

export function insightText(i: Insight, devices: Record<Id, Device>, currency = 'EUR'): string {
  const v = i.values, d = i.deviceId ? devices[i.deviceId] : undefined, place = d && placeOf(useStore.getState().home, d)
  return t(i.code as 'leak', {
    name: d ? d.name + (place && ` (${place})`) : '', percent: number(v.percent ?? 0, 0), ppm: number(v.ppm ?? 0, 0), watts: number(v.watts ?? 0, 0),
    since: v.since ? ago(v.since) : '', cost: money(v.yearlyCost ?? 0, currency), kwh: kwh(v.kwh ?? 0), usual: kwh(v.usual ?? 0),
  })
}

/** Alarms arrive with device state, so this slower check only needs to run now and then. */
export function useInsights(): Insight[] {
  const [list, setList] = useState<Insight[]>([])
  const alarm = useStore((s) => Object.values(s.devices).flatMap((d) => { const what = dangerOf(d) ?? (says(d, 'contact') && 'contact'); return what ? [d.id + what] : [] }).join())
  const live = useStore((s) => s.link === 'live' && !s.user?.guard)
  useEffect(() => {
    if (!live) return
    // An answer from before the alarm must not take it back.
    let old = false
    const load = () => void get<Insight[]>('/insights').then((x) => old || setList(x), () => {})
    load()
    const i = setInterval(load, 5 * 60_000)
    return () => { old = true; clearInterval(i) }
  }, [alarm, live])
  return list
}
