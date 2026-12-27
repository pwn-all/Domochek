import { BatteryCharging, Building2, CarFront, House, Layers2, Minus, Plus, Sparkles, SquarePlus, Sun, Triangle, Warehouse } from 'lucide-react'
import { AnimatePresence, motion } from 'motion/react'
import { type ReactNode, useMemo, useRef, useState } from 'react'
import PlanEditor from '../editor/PlanEditor'
import { getLang, setLang, strings, type Lang } from '../i18n'
import { post, type Settings } from '../lib/api'
import { bindDemo, moveIn, settleHome, takeBack } from '../lib/demo'
import { assignRooms, same } from '../lib/geometry'
import { go } from '../lib/router'
import { sampleHome } from '../lib/sample'
import { starterHome, type StarterOptions } from '../lib/starter'
import { attempt, changeHome, connect, homeSaved, refreshStatus, saveHome, saveSettings, toast, useStore } from '../lib/store'
import type { Home } from '../lib/types'
import { Button, Confirm, IconButton, LanguageField, Segmented, Slider, TextField, spring } from '../ui'
import { Gate, HousePreview, Shape, Wave } from './Gate'
import { LocationField, TariffFields, touched } from './settings-fields'

const t = strings({
  en: {
    owner: 'Let’s set up your home', ownerText: 'Everything stays on this hub. Create the owner’s account first; you can add the family later.', name: 'Your name', password: 'Password', passwordHint: 'At least 8 characters', next: 'Continue', back: 'Back',
    type: 'What are we building?', house: 'House', houseText: 'Several floors, a roof, a garage and the land around it', apartment: 'Apartment', apartmentText: 'One or two floors inside a larger building', homeName: 'Name of the home', myHome: 'My home',
    shape: 'What does it consist of?', shapeText: 'This prepares the sheets for drawing. All of it can be changed in the editor.', floors: 'Floors', basement: 'Basement', attic: 'Attic', garage: 'Garage', annex: 'Annex', solar: 'Solar panels', battery: 'Home battery', ev: 'EV charger',
    demoRedraw: 'The demo house will replace the plan that is here now. Devices stay on the hub, virtual ones are removed.', keep: 'Go on with my plan', redraw: 'Draw anew', redrawText: 'The answers have changed, so a new sheet will replace what you have drawn.', start: 'Start from', outline: 'A ready outline', blank: 'An empty sheet', area: 'Floor area, m²', draw: 'Draw the plan', less: 'Fewer', more: 'More', roof: 'Roof', gable: 'Gable', flat: 'Flat',
    show: 'Show every alarm', showWeather: 'Show all the weather', showWork: 'Show everything at work', leakStop: 'Leak: shut the water', demo: 'Look around a demo house', demoText: 'Furnished, with virtual devices and two weeks of history. Your own can replace it at any time.', plan: 'Floor plan', planDone: 'The plan is ready',
    zonesChanged: 'Somebody else has changed the price periods meanwhile. Look at them and enter yours again.', money: 'Electricity and place', moneyText: 'The price turns kilowatt-hours into money. The location gives the 3D house real sunlight and lets automations use sunset. Both can wait.', finish: 'Enter the house', later: 'Later', unsaved: 'The hub does not have the plan yet. Try again in a moment.', step: 'Step {n} of 4',
  },
  ru: {
    owner: 'Настроим ваш дом', ownerText: 'Всё хранится только на этом хабе. Сначала создайте учётную запись владельца, семью можно добавить позже.', name: 'Ваше имя', password: 'Пароль', passwordHint: 'Не меньше 8 символов', next: 'Дальше', back: 'Назад',
    type: 'Что будем строить?', house: 'Дом', houseText: 'Несколько этажей, крыша, гараж и участок вокруг', apartment: 'Квартира', apartmentText: 'Один или два этажа внутри большого здания', homeName: 'Название', myHome: 'Мой дом',
    shape: 'Из чего он состоит?', shapeText: 'Подготовим листы для рисования. В редакторе всё это можно изменить.', floors: 'Этажи', basement: 'Подвал', attic: 'Чердак', garage: 'Гараж', annex: 'Пристройка', solar: 'Солнечные панели', battery: 'Аккумулятор', ev: 'Зарядка для авто',
    demoRedraw: 'Демо-дом заменит план, который есть сейчас. Устройства останутся на хабе, виртуальные будут удалены.', keep: 'Продолжить мой план', redraw: 'Нарисовать заново', redrawText: 'Ответы изменились: новая заготовка заменит нарисованное.', start: 'Начать', outline: 'С готового контура', blank: 'С чистого листа', area: 'Площадь этажа, м²', draw: 'Рисовать план', less: 'Меньше', more: 'Больше', roof: 'Крыша', gable: 'Двускатная', flat: 'Плоская',
    show: 'Показать все тревоги', showWeather: 'Показать всю погоду', showWork: 'Показать технику в работе', leakStop: 'Протечка: перекрыть воду', demo: 'Сначала посмотреть демо-дом', demoText: 'С мебелью, виртуальными устройствами и историей за две недели. Свой можно нарисовать в любой момент.', plan: 'План дома', planDone: 'План готов',
    zonesChanged: 'Тем временем периоды цен изменил кто-то другой. Проверьте их и внесите свои ещё раз.', money: 'Электричество и место', moneyText: 'По цене киловатт-часы превращаются в деньги. По координатам 3D-дом освещает настоящее солнце, а сценарии знают время заката. И то и другое можно отложить.', finish: 'Войти в дом', later: 'Позже', unsaved: 'Хаб ещё не получил план. Попробуйте ещё раз чуть позже.', step: 'Шаг {n} из 4',
  },
})

type Step = 'owner' | 'type' | 'shape' | 'plan' | 'money'
const ORDER: Step[] = ['type', 'shape', 'plan', 'money']
/** The day passes while the home is being set up: morning, noon, and dusk when it comes to electricity. */
const SUN: Record<Step, { azimuth: number; altitude: number }> = {
  owner: { azimuth: 118, altitude: 17 }, type: { azimuth: 150, altitude: 34 }, shape: { azimuth: 205, altitude: 42 }, plan: { azimuth: 205, altitude: 42 }, money: { azimuth: 262, altitude: 4 },
}

/** What stands next to the questions: a furnished example first, then the home as answered so far, in the end the drawn one. */
function usePreview(step: Step, o: StarterOptions, home: Home | null) {
  const example = useMemo(() => {
    const house = sampleHome(), bare = house.levels.map((l) => ({ ...l, placements: [] }))
    if (o.kind === 'house' || step === 'owner') return { ...house, levels: bare }
    const flat = bare[1]!
    return { ...house, kind: o.kind, roof: 'none' as const, levels: [{ ...flat, elevation: 0, items: flat.items.filter((i) => i.kind !== 'solar') }] }
  }, [o.lang, o.kind, step === 'owner'])
  const answered = useMemo(() => starterHome(o), [o])
  return step === 'shape' ? answered : step === 'money' && home ? home : example
}

const NO_EXTRAS: StarterOptions['extras'] = { basement: false, attic: false, garage: false, annex: false, solar: false, battery: false, ev: false }
export default function Setup() {
  const { status, home, settings } = useStore()
  const [step, setStep] = useState<Step>(status?.needsSetup ? 'owner' : 'type')
  const [lang, pickLang] = useState<Lang>(getLang())
  const [busy, setBusy] = useState(false)
  const [owner, setOwner] = useState({ name: '', password: '' })
  const [o, setO] = useState<StarterOptions>({
    kind: 'house', name: '', lang, floors: 1, area: 80, roof: 'gable',
    extras: NO_EXTRAS,
  })
  const preview = usePreview(step, o, home)
  const [levelId, setLevel] = useState('l0')
  const [draft, setDraft] = useState<Settings | null>(null)
  /** The settings as they were when the first of them was shown here. */
  const given = useRef<Settings | null>(null)

  const language = async (l: Lang) => {
    await setLang(l)
    pickLang(l)
    setO((o) => ({ ...o, lang: l }))
    if (settings) void saveSettings({ lang: l })
  }
  async function createOwner(e: React.FormEvent) {
    e.preventDefault()
    setBusy(true)
    const ok = await attempt(post('/setup', { ...owner, lang }))
    // The account is there: without an answer to this the page has to begin anew, with the sign-in.
    if (ok && !(await attempt(refreshStatus()))) return location.reload()
    if (ok) connect(), setStep('type')
    setBusy(false)
  }
  /** The sheet the current answers gave, and those answers: coming back with the same ones keeps the drawing. */
  const [made, setMade] = useState<{ from: string; sheet: Home } | null>(null)
  const [redraw, setRedraw] = useState(false)
  // After a reload nobody remembers the sheet, but the plan may be hours of work.
  const drawn = made ? !same(made.sheet, home) : !!home
  function startPlan(sure = false) {
    const from = JSON.stringify({ ...o, lang: null })
    if (made?.from !== from) {
      if (!sure && drawn) return setRedraw(true)
      const sheet = assignRooms(starterHome({ ...o, name: o.name.trim() || t('myHome') }))
      setMade({ from, sheet })
      changeHome(sheet)
      // The old plan is gone, so its virtual devices go now: whoever closes the page in the middle never reaches the end.
      void attempt(settleHome())
      setLevel('l0')
    }
    setStep('plan')
  }
  async function demo(sure = false) {
    if (!sure && drawn) return setRedraw(true)
    setBusy(true)
    await homeSaved()
    const { rev } = useStore.getState(), next = await attempt(bindDemo(sampleHome()))
    // Somebody else has saved a plan while the virtual devices were being connected.
    if (next && useStore.getState().rev !== rev) {
      await attempt(takeBack(next))
      setRedraw(true)
    } else if (next) {
      await attempt(moveIn(next, t('show'), t('showWeather'), t('showWork'), t('leakStop')))
      go('/')
    }
    setBusy(false)
  }
  async function finish(save: boolean) {
    if (save && draft) {
      setBusy(true)
      // Only what was filled in here: somebody else may have set the rest meanwhile.
      const mine = touched(draft, given.current!), prices = touched(draft.tariff, given.current!.tariff), tariff = mine.tariff && { ...settings!.tariff, ...prices }
      // They are kept as one list, so ours would undo what somebody else has saved in it.
      if (prices.zones && ![given.current!, draft].some((x) => same(x.tariff.zones, settings!.tariff.zones))) {
        given.current = { ...given.current!, tariff: { ...given.current!.tariff, zones: settings!.tariff.zones } }
        setDraft({ ...draft, tariff: { ...draft.tariff, zones: settings!.tariff.zones } })
        setBusy(false)
        return toast(t('zonesChanged'), 'error')
      }
      // What was typed stays for whoever has to correct it.
      if (Object.keys(mine).length && !(await saveSettings({ ...mine, ...(tariff && { tariff }) }))) return setBusy(false)
    }
    setBusy(true)
    // The virtual devices of the plan before go once the new one is saved.
    if (!(await homeSaved())) return setBusy(false), toast(t('unsaved'), 'error')
    if (made) await attempt(settleHome())
    go('/')
  }

  if (step === 'plan' && home)
    return (
      <div className="full">
        <header><h1>{t('plan')}</h1><Button onClick={() => setStep('shape')}>{t('back')}</Button><Button tone="primary" onClick={() => (void saveHome(), given.current = settings, setDraft(settings), setStep('money'))}>{t('planDone')}</Button></header>
        <div><PlanEditor home={home} onChange={changeHome} levelId={home.levels.some((l) => l.id === levelId) ? levelId : home.levels[0]!.id} onLevel={setLevel} firstRun /></div>
      </div>
    )

  const extra = (key: keyof StarterOptions['extras'], icon: ReactNode) => (
    <button key={key} type="button" role="checkbox" aria-checked={o.extras[key]} className="pick" onClick={() => setO({ ...o, extras: { ...o.extras, [key]: !o.extras[key] } })}><Shape on={o.extras[key]}>{icon}</Shape>{t(key)}</button>
  )
  const actions = {
    owner: <Button key="owner" type="submit" form="owner" tone="primary" busy={busy}>{t('next')}</Button>,
    type: <>{home && drawn && <Button disabled={busy} onClick={() => setStep('plan')}>{t('keep')}</Button>}<Button key="type" tone="primary" disabled={busy} onClick={() => setStep('shape')}>{t('next')}</Button></>,
    shape: <><Button onClick={() => setStep('type')}>{t('back')}</Button><Button tone="primary" onClick={() => startPlan()}>{t('draw')}</Button></>,
    money: <><Button onClick={() => void finish(false)}>{t('later')}</Button><Button tone="primary" busy={busy} onClick={() => void finish(true)}>{t('finish')}</Button></>,
    plan: null,
  }[step]
  const at = ORDER.indexOf(step) + 1

  return (
    <Gate step={step} actions={actions}
      stage={<HousePreview home={preview} sun={SUN[step]} fallback={<Shape on bumps={9}><House size={64} strokeWidth={1.5} /></Shape>} />}
      head={<>{at > 0 && <Wave value={at / 4} label={t('step', { n: at })} />}<LanguageField label="Language" value={lang} onChange={(l) => void language(l)} /></>}>
      <AnimatePresence mode="wait" initial={false}>
        <motion.div key={step} className="gate-step" initial={{ opacity: 0, y: 36 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: -20, transition: { duration: 0.12 } }} transition={spring}>
          {step === 'owner' && (
            <>
              <h1>{t('owner')}</h1>
              <p>{t('ownerText')}</p>
              <form id="owner" className="stack" onSubmit={createOwner}>
                <TextField label={t('name')} value={owner.name} onChange={(name) => setOwner({ ...owner, name })} autoComplete="username" autoCapitalize="words" required maxLength={60} />
                <TextField label={t('password')} hint={t('passwordHint')} type="password" value={owner.password} onChange={(password) => setOwner({ ...owner, password })} autoComplete="new-password" required minLength={8} />
              </form>
            </>
          )}

          {step === 'type' && (
            <>
              <h1>{t('type')}</h1>
              <div className="picks" role="radiogroup" aria-label={t('type')}>
                {([['house', House], ['apartment', Building2]] as const).map(([kind, Icon]) => (
                  <button key={kind} type="button" role="radio" aria-checked={o.kind === kind} className="pick" onClick={() => o.kind !== kind && setO({ ...o, kind, area: kind === 'house' ? 80 : 55, ...(kind === 'apartment' && { extras: { ...NO_EXTRAS, battery: o.extras.battery } }) })}>
                    <Shape on={o.kind === kind}><Icon size={26} /></Shape><span><b>{t(kind)}</b><small>{t(`${kind}Text`)}</small></span>
                  </button>
                ))}
              </div>
              <TextField label={t('homeName')} placeholder={t('myHome')} value={o.name} onChange={(name) => setO({ ...o, name })} maxLength={60} />
              <button type="button" className="pick" disabled={busy} aria-busy={busy} onClick={() => void demo()}>
                <Shape bumps={6}>{busy ? <span className="spin" /> : <Sparkles size={26} />}</Shape><span><b>{t('demo')}</b><small>{t('demoText')}</small></span>
              </button>
              {redraw && <Confirm title={t('demo')} text={t('demoRedraw')} action={t('demo')} onClose={() => setRedraw(false)} onYes={() => void demo(true)} />}
            </>
          )}

          {step === 'shape' && (
            <>
              <h1>{t('shape')}</h1>
              <p>{t('shapeText')}</p>
              <div className="big-counter">
                <h2>{t('floors')}</h2>
                <div>
                  <IconButton label={t('less')} disabled={o.floors <= 1} onClick={() => setO({ ...o, floors: o.floors - 1 })}><Minus size={24} /></IconButton>
                  <output>{o.floors}</output>
                  <IconButton label={t('more')} disabled={o.floors >= 6} onClick={() => setO({ ...o, floors: o.floors + 1 })}><Plus size={24} /></IconButton>
                </div>
              </div>
              <Segmented label={t('start')} value={o.area ? 'outline' : 'blank'} options={[['outline', t('outline')], ['blank', t('blank')]]} onChange={(v) => setO({ ...o, area: v === 'blank' ? 0 : o.area || 80 })} />
              {o.area > 0 && <Slider label={t('area')} value={o.area} min={20} max={300} step={5} onChange={(area) => setO({ ...o, area })} />}
              {o.kind === 'house' && (
                <>
                  <h2>{t('roof')}</h2>
                  <div className="picks two" role="radiogroup" aria-label={t('roof')}>
                    {(['gable', 'flat'] as const).map((roof) => (
                      <button key={roof} type="button" role="radio" aria-checked={o.roof === roof} className="pick" onClick={() => setO({ ...o, roof })}><Shape on={o.roof === roof}><RoofIcon kind={roof} /></Shape><b>{t(roof)}</b></button>
                    ))}
                  </div>
                </>
              )}
              <div className="picks many">
                {o.kind === 'house' && <>{extra('basement', <Layers2 size={24} />)}{extra('attic', <Triangle size={24} />)}{extra('garage', <Warehouse size={24} />)}{extra('annex', <SquarePlus size={24} />)}{extra('solar', <Sun size={24} />)}</>}
                {extra('battery', <BatteryCharging size={24} />)}{o.kind === 'house' && extra('ev', <CarFront size={24} />)}
              </div>
              {redraw && <Confirm title={t('redraw')} text={t('redrawText')} action={t('redraw')} onClose={() => setRedraw(false)} onYes={() => startPlan(true)} />}
            </>
          )}

          {step === 'money' && draft && (
            <>
              <h1>{t('money')}</h1>
              <p>{t('moneyText')}</p>
              <TariffFields value={draft} onChange={setDraft} compact />
              <LocationField value={draft} onChange={setDraft} />
            </>
          )}
        </motion.div>
      </AnimatePresence>
    </Gate>
  )
}

const RoofIcon = ({ kind }: { kind: 'gable' | 'flat' }) => (
  <svg viewBox="0 0 24 24" width="26" height="26" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
    <path d={kind === 'gable' ? 'M2.5 12.5L12 5l9.5 7.5M5 11v9h14v-9' : 'M3 7h18v3H3zM5 10v10h14V10'} />
  </svg>
)
