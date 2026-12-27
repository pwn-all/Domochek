import { ArrowLeft, Blocks, Check, ChevronRight, Database, Download, ExternalLink, HousePlus, Languages, LockKeyhole, LogOut, MapPin, MessageCircle, PencilRuler, PlugZap, Puzzle, Radio, RefreshCw, ShieldCheck, Smartphone, Trash2, Undo2, Upload, UserRoundPlus, Users as People, Video, Zap, type LucideIcon } from 'lucide-react'
import { AnimatePresence, motion } from 'motion/react'
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { Rooms, Walls } from '../editor/draw'
import { nameOf, setLang, strings } from '../i18n'
import { localize } from '../i18n/server'
import { del, get, post, put, request, type Settings, type User } from '../lib/api'
import { day, matches, price, time, unit } from '../lib/format'
import { same } from '../lib/geometry'
import { usePlugins, type Plugin } from '../lib/plugins'
import { go, link, usePath } from '../lib/router'
import { attempt, changeHome, saveSettings, signOut, toast, useStore } from '../lib/store'
import { setTheme, useTheme } from '../lib/theme'
import type { Home } from '../lib/types'
import { Button, Confirm, Dialog, IconButton, LanguageField, MANY, NumberField, SearchField, Segmented, Switch, SwitchRow, TextField, spring, useWide } from '../ui'
import { useMakers } from '../lib/makers'
import { Journal, SignedIn } from './access'
import { AssistantSection, McpSection } from './assistant'
import { CertificateCard, publicUrl } from './certificate'
import { MakerLinks } from './makers'
import { Avatar } from './people'
import { LocationField, TariffFields, touched } from './settings-fields'
import './settings.css'

const t = strings({
  en: {
    title: 'Settings', look: 'Appearance', language: 'Language', theme: 'Theme', system: 'Auto', themeHint: 'Auto changes with the day and night mode of this device.', light: 'Light', dark: 'Dark', prices: 'Electricity prices', place: 'Location and weather', save: 'Save', saved: 'Saved', unsaved: 'Not saved yet', undo: 'Undo', find: 'Find a setting', nothing: 'No such setting', back: 'All settings', zonesChanged: 'Somebody else has changed the price periods meanwhile. Look at them and enter yours again.', notSet: 'Not set', none: 'None',
    lookText: 'The language is the same for the whole home, the theme only for this device.', placeText: 'For sunrise and sunset, the weather around the house and the forecast.', pricesText: 'The hub works out what the house costs. Every hour keeps the price it had.', connectionsText: 'Where the hub takes its devices from.', familyText: 'Who may open this house.', dataText: 'Everything stays on the hub, in your home.', keepFor: '{n} days', needsTrust: 'Has to be set up once', ready: 'Ready to install',
    words_plan: 'walls rooms floors furniture draw name', words_place: 'town city sun sunrise sunset forecast coordinates', words_prices: 'tariff money currency kWh night rate solar export', words_connections: 'zigbee z-wave zigbee2mqtt esphome tasmota frigate broker home assistant cameras go2rtc video account cloud bridge hue bosch lg samsung matter', words_plugins: 'integration zip', words_family: 'users password sign out administrator guard', words_look: 'language theme dark light', words_app: 'phone https certificate notifications pwa', words_data: 'backup restore history days', words_updates: 'version upgrade release github new',
    planText: 'Walls, rooms, furniture and energy equipment.', openPlan: 'Open the plan editor', plan: 'House plan', floors: 'floors: {n}', rooms: 'rooms: {n}', devices: 'devices: {n}', homeName: 'Name of the home',
    app: 'Install as an app', appText: 'Browsers install apps and show notifications only over a secure connection. Your hub signs its own certificate, so each device has to trust it once.', step1: 'Download the certificate', step2ios: 'iPhone, iPad: Settings → General → VPN & Device Management → install the profile, then General → About → Certificate Trust Settings → switch it on.', step2and: 'Android: Settings → Security → Encryption & credentials → Install a certificate → CA certificate.', step2win: 'Windows: open the file → Install Certificate → place it in “Trusted Root Certification Authorities”.', step2mac: 'Mac: open the file, find Domochek in Keychain Access, double-click it → Trust → Always Trust.', step2lin: 'Linux, and Firefox everywhere: in the browser\'s settings find Certificates → Authorities → Import.', publicOn: 'Every device accepts this address, with nothing to install. You sign in there once more.', byHand: 'If that address does not open: trust the hub by hand', noHands: 'An address that every device accepts at once: Settings → Access', step3: 'Open the secure address', appSafe: 'This authority can only vouch for .local names and home network addresses.', appOn: 'This connection is secure. Use “Install” or “Add to Home Screen” in the browser menu.', install: 'Install',
    connections: 'Connections', mqtt: 'MQTT broker', mqttText: 'For Zigbee2MQTT, Z-Wave JS UI, ESPHome, Tasmota and Frigate', host: 'Address', port: 'Port', user: 'User name', password: 'Password', prefix: 'Discovery prefix', ha: 'Home Assistant', haText: 'Uses the devices of an existing Home Assistant', url: 'Address', token: 'Long-lived access token', go2rtc: 'go2rtc address', go2rtcText: 'Turns camera streams into live video for the browser',
    assistant: 'Voice and chat', assistantText: 'Tell the house what to do, in writing or out loud.', words_assistant: 'assistant speech microphone language model recognition command', switchedOn: 'On', switchedOff: 'Off',
    mcp: 'MCP', mcpText: 'For Claude and other assistants on your computer.', words_mcp: 'claude ai model context protocol key token program api', mcpState: 'Claude and other assistants',
    plugins: 'Plugins', pluginsText: 'Extra integrations. Each one runs in its own sandbox with only the permissions you allow.', installPlugin: 'Install from a ZIP file', allow: 'Allow and switch on', perms: '“{name}” asks for', network: 'Use the internet, the home network and services on the hub', events: 'See what all devices report', control: 'Control other devices', notify: 'Send notifications', noPerms: 'It needs no special permissions.', running: 'Running', stopped: 'Off', failed: 'Failed', configure: 'Set up', removePlugin: 'Remove', removePluginText: '“{name}”, its settings and its devices will be deleted.', author: 'by {name}', trust: 'Install plugins only from people you trust.',
    family: 'Accounts', addUser: 'Add an account', name: 'Name', kind: 'What this person may do', admin: 'Administrator', adminHint: 'Uses the house and changes the plan, devices and settings.', member: 'Member', memberHint: 'Uses the whole house and changes nothing in its setup.', guard: 'Guard', guardHint: 'Only watches: cameras, recordings, doors and sensors. Opens nothing. The journal shows which recordings were watched.', removeUser: 'Remove {name}', removeUserText: '{name} will be signed out on all devices.', changePass: 'Change my password', old: 'Current password', new: 'New password', signOut: 'Sign out', passHint: 'At least 8 characters. You will be signed out everywhere.',
    security: 'Access', securityText: 'How people get in, and what was done here.', words_security: 'certificate domain letsencrypt duckdns cloudflare https encryption journal log audit safety protection sign-ins', httpsOnly: 'Only over an encrypted connection', httpsOnlyHint: 'Pages opened without encryption are sent to the secure address. First let every device trust the hub, see “Install as an app”.', httpsFirst: 'Open the hub at its secure address first, then this can be switched on.', onlyHttps: 'Encrypted only', httpToo: 'Encryption is optional', tls: 'Encrypted (TLS)', openMqtt: 'Without encryption everybody in the network can read this password.', openHa: 'Without https:// everybody in the network can read this token.', step1hint: 'Its SHA-256 fingerprint has to be the one the installer has shown at the end. To see it again on the hub: journalctl -u domochek | grep fingerprint', data: 'Data', keep: 'Keep measurements for', keepHint: 'Energy totals are kept forever.', backup: 'Download a backup', backupHint: 'Contains everything, passwords for devices included. Keep it safe.', restore: 'Restore from a backup', restoreHint: 'What is on the hub now is set aside, not deleted.', restoreText: 'The hub will restart with the data from “{name}”. What is there now is kept on the hub as before-restore.db.', restoring: 'The hub is restarting…', reset: 'Draw the plan again', resetHint: 'Start over with a new outline. Devices stay on the hub, virtual ones go.', resetText: 'The current plan will be replaced by a new one. Devices stay on the hub and can be placed again; virtual ones that the new plan does not have are removed.', days: 'days', signedIn: 'Signed in as {name}', signOutHint: 'Signing out affects this device only.', updates: 'Updates', updatesText: 'New versions of Domochek come from GitHub, and only when you want them.', check: 'Check now', never: 'Not checked yet', latest: 'The latest version. Checked {when}', newer: 'Version {v}', whatsNew: 'What is new', update: 'Update', updateText: 'The hub downloads version {v} from GitHub and starts again. For a moment automations and controls stand still. The plan, the devices and the history stay. To be on the safe side, download a backup first: Settings → Data.', updating: 'The update is being installed, this takes a few minutes. The page loads again by itself.', updateFailed: 'The update did not work. The reason is in the log of the hub: journalctl -u domochek-update', getApk: 'Download the app on the device that is your hub and install it over the old one.', getByHand: 'This hub was not set up by the installer. Install the new version the way you did it the first time.', daily: 'Check once a day', dailyHint: 'A new version is then told in the notifications. GitHub sees the address of your internet connection and nothing else.', startOver: 'Start over', change: 'Change', download: 'Download', chooseFile: 'Choose a file', passShort: 'Signs you out on every device.',
  },
  ru: {
    title: 'Настройки', look: 'Внешний вид', language: 'Язык', theme: 'Тема', system: 'Авто', themeHint: 'Авто меняется вместе с дневным и ночным режимом этого устройства.', light: 'Светлая', dark: 'Тёмная', prices: 'Цены на электричество', place: 'Местоположение и погода', save: 'Сохранить', saved: 'Сохранено', unsaved: 'Ещё не сохранено', undo: 'Отменить', find: 'Найти настройку', nothing: 'Такой настройки нет', back: 'Все настройки', zonesChanged: 'Тем временем периоды цен изменил кто-то другой. Проверьте их и внесите свои ещё раз.', notSet: 'Не указано', none: 'Нет',
    lookText: 'Язык общий для всего дома, тема только для этого устройства.', placeText: 'Для восхода и заката, погоды вокруг дома и прогноза.', pricesText: 'Хаб считает, во сколько обходится дом. Каждый час хранит свою цену.', connectionsText: 'Откуда хаб берёт устройства.', familyText: 'Кто может войти в этот дом.', dataText: 'Всё хранится на хабе, у вас дома.', keepFor: '{n} дн.', needsTrust: 'Нужно один раз настроить', ready: 'Можно установить',
    words_plan: 'стены комнаты этажи мебель нарисовать название', words_place: 'город солнце восход закат прогноз координаты', words_prices: 'тариф деньги валюта кВт ночной цена солнце отдача', words_connections: 'zigbee z-wave zigbee2mqtt esphome tasmota frigate брокер home assistant камеры go2rtc видео аккаунт облако мост hue bosch lg samsung matter', words_plugins: 'интеграция zip', words_family: 'пользователи пароль выйти администратор охрана жилец', words_look: 'язык тема тёмная светлая', words_app: 'телефон https сертификат уведомления pwa', words_data: 'резервная копия восстановить история дни', words_updates: 'версия обновить выпуск релиз github новая',
    planText: 'Стены, комнаты, мебель и энергетика.', openPlan: 'Открыть редактор плана', plan: 'План дома', floors: 'этажей: {n}', rooms: 'комнат: {n}', devices: 'устройств: {n}', homeName: 'Название',
    app: 'Установить как приложение', appText: 'Браузеры устанавливают приложения и показывают уведомления только по защищённому соединению. Хаб сам подписывает свой сертификат, поэтому каждое устройство должно один раз ему довериться.', step1: 'Скачать сертификат', step2ios: 'iPhone, iPad: Настройки → Основные → VPN и управление устройством → установите профиль, затем Основные → Об этом устройстве → Доверие сертификатам → включите.', step2and: 'Android: Настройки → Безопасность → Шифрование и учётные данные → Установить сертификат → Сертификат ЦС.', step2win: 'Windows: откройте файл → «Установить сертификат» → поместите его в «Доверенные корневые центры сертификации».', step2mac: 'Mac: откройте файл, найдите Domochek в «Связке ключей», дважды нажмите на него → «Доверие» → «Всегда доверять».', step2lin: 'Linux, а также Firefox в любой системе: в настройках браузера найдите «Сертификаты» → «Центры сертификации» → «Импортировать».', publicOn: 'Этот адрес принимают все устройства, устанавливать ничего не нужно. Там понадобится войти ещё раз.', byHand: 'Если этот адрес не открывается: довериться хабу вручную', noHands: 'Адрес, который все устройства принимают сразу: «Настройки → Доступ»', step3: 'Открыть защищённый адрес', appSafe: 'Этот центр сертификации может подтверждать только имена .local и адреса домашней сети.', appOn: 'Соединение защищено. Выберите в меню браузера «Установить» или «На экран „Домой“».', install: 'Установить',
    connections: 'Подключения', mqtt: 'MQTT-брокер', mqttText: 'Для Zigbee2MQTT, Z-Wave JS UI, ESPHome, Tasmota и Frigate', host: 'Адрес', port: 'Порт', user: 'Имя пользователя', password: 'Пароль', prefix: 'Префикс обнаружения', ha: 'Home Assistant', haText: 'Использует устройства из вашего Home Assistant', url: 'Адрес', token: 'Долгосрочный токен доступа', go2rtc: 'Адрес go2rtc', go2rtcText: 'Превращает потоки камер в живое видео для браузера',
    assistant: 'Голос и чат', assistantText: 'Скажите дому, что сделать: словами или голосом.', words_assistant: 'ассистент помощник речь микрофон язык модель распознавание команда', switchedOn: 'Включено', switchedOff: 'Выключено',
    mcp: 'MCP', mcpText: 'Для Claude и других ассистентов на вашем компьютере.', words_mcp: 'claude клод ии нейросеть model context protocol ключ токен программа api коннектор', mcpState: 'Claude и другие ассистенты',
    plugins: 'Плагины', pluginsText: 'Дополнительные интеграции. Каждая работает в своей песочнице и только с разрешёнными вами правами.', installPlugin: 'Установить из ZIP-файла', allow: 'Разрешить и включить', perms: '«{name}» запрашивает', network: 'Выходить в интернет, домашнюю сеть и к службам на самом хабе', events: 'Видеть показания всех устройств', control: 'Управлять другими устройствами', notify: 'Отправлять уведомления', noPerms: 'Особых прав не требуется.', running: 'Работает', stopped: 'Выключен', failed: 'Ошибка', configure: 'Настроить', removePlugin: 'Удалить', removePluginText: '«{name}», его настройки и устройства будут удалены.', author: 'автор: {name}', trust: 'Ставьте плагины только от тех, кому доверяете.',
    family: 'Учётные записи', addUser: 'Добавить', name: 'Имя', kind: 'Что можно этому человеку', admin: 'Администратор', adminHint: 'Пользуется домом и меняет план, устройства и настройки.', member: 'Жилец', memberHint: 'Пользуется всем домом, но не меняет его устройство.', guard: 'Охрана', guardHint: 'Только смотрит: камеры, записи, двери и датчики. Ничего не открывает. Какие записи просмотрены, видно в журнале.', removeUser: 'Удалить: {name}', removeUserText: '{name}: выход будет выполнен на всех устройствах.', changePass: 'Сменить мой пароль', old: 'Текущий пароль', new: 'Новый пароль', signOut: 'Выйти', passHint: 'Не меньше 8 символов. Выход будет выполнен на всех устройствах.',
    security: 'Доступ', securityText: 'Как сюда входят и что здесь делали.', words_security: 'сертификат домен letsencrypt duckdns cloudflare https шифрование журнал лог аудит безопасность защита входы', httpsOnly: 'Только по защищённому соединению', httpsOnlyHint: 'Страницы, открытые без шифрования, перейдут на защищённый адрес. Сначала каждое устройство должно довериться хабу, смотрите «Установить как приложение».', httpsFirst: 'Сначала откройте хаб по защищённому адресу, тогда это можно будет включить.', onlyHttps: 'Только с шифрованием', httpToo: 'Шифрование по желанию', tls: 'Шифрование (TLS)', openMqtt: 'Без шифрования этот пароль может прочитать любой в сети.', openHa: 'Без https:// этот токен может прочитать любой в сети.', step1hint: 'Его отпечаток SHA-256 должен совпасть с тем, что в конце показал установщик. Посмотреть ещё раз на хабе: journalctl -u domochek | grep fingerprint', data: 'Данные', keep: 'Хранить измерения', keepHint: 'Итоги по энергии хранятся бессрочно.', backup: 'Скачать резервную копию', backupHint: 'В ней всё, включая пароли устройств. Храните её в надёжном месте.', restore: 'Восстановить из копии', restoreHint: 'То, что на хабе сейчас, будет отложено, а не удалено.', restoreText: 'Хаб перезапустится с данными из «{name}». Текущие данные останутся на хабе в файле before-restore.db.', restoring: 'Хаб перезапускается…', reset: 'Нарисовать план заново', resetHint: 'Начать с нового контура. Устройства останутся на хабе, виртуальные удалятся.', resetText: 'Текущий план будет заменён новым. Устройства останутся на хабе, их можно будет расставить снова; виртуальные, которых нет на новом плане, будут удалены.', days: 'дней', signedIn: 'Вы вошли как {name}', signOutHint: 'Выход подействует только на этом устройстве.', updates: 'Обновления', updatesText: 'Новые версии Domochek приходят с GitHub, и только когда вы этого хотите.', check: 'Проверить', never: 'Ещё не проверялось', latest: 'Последняя версия. Проверено {when}', newer: 'Версия {v}', whatsNew: 'Что нового', update: 'Обновить', updateText: 'Хаб скачает версию {v} с GitHub и перезапустится. На короткое время сценарии и управление остановятся. План, устройства и история сохранятся. Для надёжности сначала скачайте резервную копию: «Настройки → Данные».', updating: 'Обновление устанавливается, это займёт несколько минут. Страница откроется заново сама.', updateFailed: 'Обновить не удалось. Причина записана в журнале хаба: journalctl -u domochek-update', getApk: 'Скачайте приложение на устройстве, которое служит хабом, и установите поверх старого.', getByHand: 'Этот хаб ставили не установщиком. Поставьте новую версию так же, как в первый раз.', daily: 'Проверять раз в день', dailyHint: 'О новой версии сообщит уведомление. GitHub видит адрес вашего подключения к интернету и больше ничего.', startOver: 'Начать заново', change: 'Сменить', download: 'Скачать', chooseFile: 'Выбрать файл', passShort: 'Выход будет выполнен на всех устройствах.',
  },
})

type Key = 'plan' | 'place' | 'prices' | 'connections' | 'assistant' | 'mcp' | 'plugins' | 'family' | 'security' | 'look' | 'app' | 'data' | 'updates'
const SECTIONS: readonly [Key, LucideIcon][] = [['plan', PencilRuler], ['place', MapPin], ['prices', Zap], ['connections', PlugZap], ['assistant', MessageCircle], ['mcp', Blocks], ['plugins', Puzzle], ['family', People], ['security', LockKeyhole], ['look', Languages], ['app', Smartphone], ['data', Database], ['updates', RefreshCw]]
/** What people without administrator rights may set. */
const OWN: Key[] = ['family', 'look', 'app']
const LEAD = { plan: 'planText', place: 'placeText', prices: 'pricesText', connections: 'connectionsText', assistant: 'assistantText', mcp: 'mcpText', plugins: 'pluginsText', family: 'familyText', security: 'securityText', look: 'lookText', app: 'appText', data: 'dataText', updates: 'updatesText' } as const
const EDITS: Partial<Record<Key, (keyof Settings)[]>> = { prices: ['tariff', 'currency'], place: ['location', 'forecast'], connections: ['mqtt', 'homeassistant', 'go2rtcUrl'], data: ['historyDays'] }


/** A list of sections beside the one that is open; on a phone the list comes first and a section fills the screen. */
export default function SettingsPage() {
  const { settings, user, home, status } = useStore()
  const theme = useTheme()
  const plugins = usePlugins()
  const [makers] = useMakers()
  const both = useWide('(min-width: 960px)')
  const path = usePath()
  const [query, setQuery] = useState('')
  /** Only the fields touched here: what others save meanwhile shows up in the rest. */
  const [edits, setEdits] = useState<Omit<Partial<Settings>, 'tariff' | 'mqtt'> & { tariff?: Partial<Settings['tariff']>; mqtt?: Partial<NonNullable<Settings['mqtt']>> | null }>({})
  const [busy, setBusy] = useState(false)
  /** The periods as they were when the first of them was changed here. */
  const zones = useRef<Settings['tariff']['zones']>(undefined)
  /** The broker as it was last: somebody may switch it off elsewhere while its fields are being changed here. */
  const broker = useRef<Settings['mqtt']>(null)
  if (settings?.mqtt) broker.current = settings.mqtt
  const asked = path.split('/')[2]
  useEffect(() => { document.querySelector('main')?.scrollTo(0, 0) }, [asked])
  if (!settings || !user) return null
  // The prices are several fields that the hub keeps as one, and so is the broker.
  const draft: Settings = { ...settings, ...edits, tariff: { ...settings.tariff, ...edits.tariff }, mqtt: edits.mqtt ? { ...broker.current, ...edits.mqtt } as Settings['mqtt'] : edits.mqtt === null ? null : settings.mqtt }
  const setDraft = (next: Settings) => {
    const tariff = touched(next.tariff, settings.tariff)
    if (!edits.tariff?.zones) zones.current = settings.tariff.zones
    const mqtt = next.mqtt && settings.mqtt ? touched(next.mqtt, settings.mqtt) : next.mqtt
    setEdits({ ...touched({ ...next, tariff: settings.tariff, mqtt: settings.mqtt }, settings), ...(Object.keys(tariff).length && { tariff }), ...((mqtt ? Object.keys(mqtt).length : settings.mqtt) && { mqtt }) })
  }
  const save = async () => {
    // They are kept as one list, so ours would undo what somebody else has saved in it.
    if (edits.tariff?.zones && !same(zones.current, settings.tariff.zones)) {
      setDraft({ ...draft, tariff: { ...draft.tariff, zones: settings.tariff.zones } })
      return toast(t('zonesChanged'), 'error')
    }
    setBusy(true)
    if (await saveSettings({ ...edits, tariff: edits.tariff && draft.tariff, mqtt: edits.mqtt && draft.mqtt })) toast(t('saved')), zones.current = draft.tariff.zones, setEdits((now) => Object.fromEntries(Object.entries(now).filter(([k, v]) => !same(v, edits[k as keyof Settings]))))
    setBusy(false)
  }
  const secure = !!status?.https || isSecureContext
  const state = (key: Key): string => {
    switch (key) {
      case 'plan': return home?.name ?? ''
      case 'place': return settings.location ? settings.location.name || `${settings.location.lat}, ${settings.location.lon}` : t('notSet')
      case 'prices': return `${price(settings.tariff.price, settings.currency)} / ${unit('kWh')}`
      case 'connections': return [settings.mqtt && 'MQTT', settings.homeassistant && 'Home Assistant', ...makers.filter((m) => m.links.length).map((m) => m.name)].filter(Boolean).join(', ') || t('none')
      case 'assistant': return t(settings.assistant ? 'switchedOn' : 'switchedOff')
      case 'mcp': return t('mcpState')
      case 'plugins': return plugins.filter((p) => p.enabled).map((p) => p.name).join(', ') || t('none')
      case 'family': return user.name
      case 'security': return t(settings.httpsOnly ? 'onlyHttps' : 'httpToo')
      case 'look': return `${nameOf(settings.lang)}, ${t(theme).toLowerCase()}`
      case 'app': return t(secure ? 'ready' : 'needsTrust')
      case 'data': return t('keepFor', { n: settings.historyDays })
      case 'updates': return `Domochek ${status?.version ?? ''}`
    }
  }
  const mine = SECTIONS.filter(([key]) => (user.admin ? key !== 'plan' || home : OWN.includes(key)) && (key !== 'app' || !matchMedia('(display-mode: standalone)').matches))
  const open = mine.find(([key]) => key === asked) ?? (both ? mine[0] : undefined)
  const found = mine.filter(([key]) => matches(query, `${t(key)} ${t(LEAD[key])} ${t(`words_${key}`)} ${state(key)}`))
  const body = (key: Key): ReactNode => {
    switch (key) {
      case 'plan': return <PlanSection home={home!} />
      case 'place': return <div className="card"><LocationField value={draft} onChange={setDraft} /></div>
      case 'prices': return <div className="card"><TariffFields value={draft} onChange={setDraft} /></div>
      case 'connections': return <Connections draft={draft} saved={settings} onChange={setDraft} />
      case 'assistant': return <AssistantSection />
      case 'mcp': return <McpSection />
      case 'plugins': return <Plugins list={plugins} />
      case 'family': return <Accounts me={user} />
      case 'security': return (
        <>
          <div className="card"><SwitchRow label={t('httpsOnly')} hint={t(status?.https ? 'httpsOnlyHint' : 'httpsFirst')} disabled={!status?.https} checked={settings.httpsOnly} onChange={(httpsOnly) => void saveSettings({ httpsOnly })} /></div>
          <CertificateCard />
          <Journal />
        </>
      )
      case 'look': return (
        <div className="card set-rows">
          {user.admin && <Row title={t('language')}><LanguageField label={t('language')} value={settings.lang} onChange={(lang) => (void setLang(lang), void saveSettings({ lang }))} /></Row>}
          <Row title={t('theme')} hint={t('themeHint')}><Segmented label={t('theme')} value={theme} options={[['system', t('system')], ['light', t('light')], ['dark', t('dark')]]} onChange={setTheme} /></Row>
        </div>
      )
      case 'app': return <Install secure={secure} />
      case 'data': return <Data draft={draft} onChange={setDraft} />
      case 'updates': return <Updates daily={settings.updates} />
    }
  }
  return (
    <div className="page-in settings" data-both={both}>
      {(both || !open) && (
        <div className="set-side">
          <h1>{t('title')}</h1>
          {mine.length > MANY && <SearchField label={t('find')} value={query} onChange={setQuery} onEnter={() => query.trim() && found[0] && go('/settings/' + found[0][0])} />}
          <nav className="set-nav" aria-label={t('title')}>
            {found.map(([key, Icon]) => (
              <a key={key} {...link('/settings/' + key)} aria-current={open?.[0] === key ? 'page' : undefined}>
                {open?.[0] === key && <motion.span layoutId="set-now" className="set-now" transition={spring} />}
                <i><Icon size={20} strokeWidth={1.75} aria-hidden /></i>
                <span><b>{t(key)}</b><small>{state(key)}</small></span>
                {EDITS[key]?.some((k) => k in edits) ? <em title={t('unsaved')} /> : !both && <ChevronRight size={18} aria-hidden />}
              </a>
            ))}
            {!found.length && <p className="hint" role="status">{t('nothing')}</p>}
          </nav>
        </div>
      )}
      {open && (
        <div className="set-main">
          <motion.section key={open[0]} aria-label={t(open[0])} initial={{ opacity: 0, y: 10 }} animate={{ opacity: 1, y: 0 }} transition={{ duration: 0.2 }}>
            <header>
              {!both && <IconButton label={t('back')} onClick={() => go('/settings')}><ArrowLeft size={22} /></IconButton>}
              <h2>{t(open[0])}</h2>
              {(open[0] !== 'app' || !secure) && <p>{t(LEAD[open[0]])}</p>}
            </header>
            {body(open[0])}
          </motion.section>
          <AnimatePresence>
            {Object.keys(edits).length > 0 && (
              <motion.div className="set-save" role="status" initial={{ opacity: 0, y: 30 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: 30 }} transition={spring}>
                <span>{t('unsaved')}</span>
                <Button tone="quiet" icon={<Undo2 size={18} />} onClick={() => setEdits({})}>{t('undo')}</Button>
                <Button className="lit" icon={<Check size={18} />} busy={busy} onClick={() => void save()}>{t('save')}</Button>
              </motion.div>
            )}
          </AnimatePresence>
        </div>
      )}
    </div>
  )
}

/** What it is on the left, the control on the right. */
const Row = ({ title, hint, children }: { title: string; hint?: ReactNode; children: ReactNode }) => (
  <div className="set-row"><div><b>{title}</b>{hint && <p className="hint">{hint}</p>}</div>{children}</div>
)

function PlanSection({ home }: { home: Home }) {
  const count = useStore((s) => Object.keys(s.devices).length)
  const [name, setName] = useState(home.name)
  useEffect(() => setName(home.name), [home.name])
  const [reset, setReset] = useState(false)
  // All floors at one scale, side by side, and no taller than a glance needs.
  const drawn = home.levels.filter((l) => l.walls.length).map((level) => {
    const at = level.walls.flatMap((w) => [w.a, w.b]), xs = at.map((p) => p.x), ys = at.map((p) => p.y)
    const x = Math.min(...xs) - 0.3, y = Math.min(...ys) - 0.3
    return { level, x, y, w: Math.max(...xs) + 0.3 - x, h: Math.max(...ys) + 0.3 - y }
  })
  const width = (290 * drawn.reduce((sum, d) => sum + d.w, 0)) / Math.max(1, ...drawn.map((d) => d.h))
  return (
    <>
      <div className="plan-card">
        {drawn.length > 0 && <div className="plan-levels" style={{ maxWidth: width + 40 * (drawn.length - 1) }} aria-hidden>{drawn.map(({ level, x, y, w, h }) => <svg key={level.id} viewBox={`${x} ${y} ${w} ${h}`} style={{ flex: `${w} 1 0` }}><Rooms level={level} /><Walls level={level} /></svg>)}</div>}
        <div>
          <span><b>{home.name}</b><small>{[t('floors', { n: home.levels.length }), t('rooms', { n: home.levels.flatMap((l) => l.rooms).length }), t('devices', { n: count })].join(' · ')}</small></span>
          <Button className="lit" icon={<PencilRuler size={18} />} onClick={() => go('/editor')}>{t('openPlan')}</Button>
        </div>
      </div>
      <div className="card set-rows">
        <Row title={t('homeName')}><TextField label={t('homeName')} value={name} maxLength={60} onChange={setName} onKeyDown={(e) => e.key === 'Enter' && e.currentTarget.blur()} onBlur={() => { const next = name.trim(); if (next && next !== home.name) changeHome({ ...home, name: next }); else setName(home.name) }} /></Row>
        <Row title={t('reset')} hint={t('resetHint')}><Button onClick={() => setReset(true)}>{t('startOver')}</Button></Row>
      </div>
      {reset && <Confirm title={t('reset')} text={t('resetText')} onClose={() => setReset(false)} onYes={() => go('/setup')} />}
    </>
  )
}
function Install({ secure }: { secure: boolean }) {
  const status = useStore((s) => s.status)
  const admin = useStore((s) => s.user?.admin), offer = useStore((s) => s.install)
  if (secure) return <div className="card"><p>{t('appOn')}</p>{offer && <Button className="start" tone="primary" icon={<Smartphone size={18} />} onClick={() => { void offer.prompt(); useStore.setState({ install: null }) }}>{t('install')}</Button>}</div>
  const steps = (
    <>
      <ol className="how">
        <li><div className="how-on"><a className="btn" href="/ca.crt" download><Download size={18} />{t('step1')}</a><p className="hint">{t('step1hint')}</p></div></li>
        <li><div className="how-on"><p>{t('step2ios')}</p><p>{t('step2and')}</p><p>{t('step2win')}</p><p>{t('step2mac')}</p><p>{t('step2lin')}</p></div></li>
        <li><a className="btn" href={publicUrl(location.hostname, status?.httpsPort)}><ExternalLink size={18} />{t('step3')}</a></li>
      </ol>
      <p className="hint"><ShieldCheck size={14} aria-hidden /> {t('appSafe')}</p>
    </>
  )
  if (!status?.publicName) return <div className="card stack">{admin && <a className="hint" {...link('/settings/security')}>{t('noHands')}</a>}{steps}</div>
  return (
    <div className="card stack">
      <a className="btn primary start" href={publicUrl(status.publicName, status.httpsPort)}><ExternalLink size={18} />{status.publicName}</a>
      <p>{t('publicOn')}</p>
      <details className="fine"><summary>{t('byHand')}</summary>{steps}</details>
    </div>
  )
}

function Connections({ draft, saved, onChange }: { draft: Settings; /** What comes back when a switch is touched by mistake. */ saved: Settings; onChange: (s: Settings) => void }) {
  const { mqtt, homeassistant: ha } = draft
  const setM = (patch: Partial<NonNullable<Settings['mqtt']>>) => onChange({ ...draft, mqtt: { ...mqtt!, ...patch } })
  const setH = (patch: Partial<NonNullable<Settings['homeassistant']>>) => onChange({ ...draft, homeassistant: { ...ha!, ...patch } })
  return (
    <>
      <Source icon={<Radio size={20} />} title={t('mqtt')} hint={t('mqttText')} on={!!mqtt} onSwitch={(on) => onChange({ ...draft, mqtt: on ? saved.mqtt ?? { host: '127.0.0.1', port: 1883, username: '', password: '', prefix: 'homeassistant', tls: false } : null })}>
        {mqtt && <><TextField label={t('host')} value={mqtt.host} onChange={(host) => setM({ host })} autoCapitalize="none" /><NumberField label={t('port')} value={mqtt.port} onChange={(port) => setM({ port: Math.max(1, Math.min(65535, Math.round(port))) })} /><TextField label={t('user')} value={mqtt.username} onChange={(username) => setM({ username })} autoComplete="off" autoCapitalize="none" /><TextField label={t('password')} type="password" value={mqtt.password} onChange={(password) => setM({ password })} autoComplete="new-password" /><TextField label={t('prefix')} value={mqtt.prefix} onChange={(prefix) => setM({ prefix })} autoCapitalize="none" /><SwitchRow label={t('tls')} hint={!mqtt.tls && mqtt.password && !/^(localhost|127\.|\[?::1)/.test(mqtt.host) && t('openMqtt')} checked={mqtt.tls} onChange={(tls) => setM({ tls, ...(mqtt.port === (tls ? 1883 : 8883) && { port: tls ? 8883 : 1883 }) })} /></>}
      </Source>
      <Source icon={<HousePlus size={20} />} title={t('ha')} hint={t('haText')} on={!!ha} onSwitch={(on) => onChange({ ...draft, homeassistant: on ? saved.homeassistant ?? { url: 'http://homeassistant.local:8123', token: '' } : null })}>
        {ha && <><TextField label={t('url')} type="url" value={ha.url} onChange={(url) => setH({ url })} /><TextField label={t('token')} type="password" value={ha.token} onChange={(token) => setH({ token })} autoComplete="off" hint={ha.token && /^http:\/\/(?!localhost|127\.|\[::1)/i.test(ha.url) ? t('openHa') : undefined} /></>}
      </Source>
<MakerLinks />
      <Source icon={<Video size={20} />} title="go2rtc" hint={t('go2rtcText')}>
        <TextField label={t('go2rtc')} type="url" value={draft.go2rtcUrl} onChange={(go2rtcUrl) => onChange({ ...draft, go2rtcUrl })} />
      </Source>
    </>
  )
}
const Source = ({ icon, title, hint, on, onSwitch, children }: { icon: ReactNode; title: string; hint: string; on?: boolean; onSwitch?: (on: boolean) => void; children: ReactNode }) => (
  <div className="card source" data-on={on}>
    <header><i aria-hidden>{icon}</i><div><b>{title}</b><p className="hint">{hint}</p></div>{onSwitch && <Switch label={title} checked={!!on} onChange={onSwitch} />}</header>
    {children && <div className="source-fields">{children}</div>}
  </div>
)

function Plugins({ list }: { list: Plugin[] }) {
  const file = useRef<HTMLInputElement>(null)
  const [busy, setBusy] = useState(false)
  const [ask, setAsk] = useState<Plugin | null>(null)
  const [remove, setRemove] = useState<Plugin | null>(null)
  const [configure, setConfigure] = useState<Plugin | null>(null)
  async function install(f: File | undefined) {
    if (!f) return
    setBusy(true)
    // Asked for the password before a large file sets out, not after.
    const p = await attempt(get('/confirm').then(() => request<Plugin>('POST', '/plugins', f)))
    setBusy(false)
    if (p && !p.enabled) setAsk(p)
  }
  return (
    <>
      {list.map((p) => (
        <div key={p.id} className="card source" data-on={p.enabled}>
          <header><i aria-hidden><Puzzle size={20} /></i><div><b>{p.name} <small>{p.version}</small></b><p className="hint">{p.description}</p></div><Switch label={p.name} checked={p.enabled} onChange={(on) => (on ? setAsk(p) : void attempt(post(`/plugins/${p.id}/disable`)))} /></header>
          <footer><small data-tone={p.status}>{t(p.status)}{p.error && `: ${localize(p.error)}`}</small>{p.settings.length > 0 && <Button tone="quiet" onClick={() => setConfigure(p)}>{t('configure')}</Button>}<Button tone="quiet" onClick={() => setRemove(p)}>{t('removePlugin')}</Button></footer>
        </div>
      ))}
      <input ref={file} type="file" accept=".zip,application/zip" hidden onChange={(e) => (void install(e.target.files?.[0]), (e.target.value = ''))} />
      <button type="button" className="set-add" disabled={busy} aria-busy={busy} onClick={() => file.current?.click()}>{busy ? <span className="spin" /> : <Upload size={20} aria-hidden />}<b>{t('installPlugin')}</b><small>{t('trust')}</small></button>
      {ask && (
        <Dialog title={ask.name} onClose={() => setAsk(null)} footer={<Button tone="primary" onClick={() => void attempt(post(`/plugins/${ask.id}/enable`, { permissions: ask.permissions })).then((ok) => ok && setAsk(null))}>{t('allow')}</Button>}>
          <div className="stack">
            {/* Another author, or an older version than the one that is here. */}
            {ask.error && <p className="notice" role="alert">{localize(ask.error)}</p>}
            <p>{ask.description} {ask.author && <span className="hint">{t('author', { name: ask.author })}</span>}</p>
            {ask.permissions.length ? <div><h3>{t('perms', { name: ask.name })}</h3><ul className="perms">{ask.permissions.map((x) => <li key={x}>{t(x)}</li>)}</ul></div> : <p>{t('noPerms')}</p>}
            <p className="hint">{t('trust')}</p>
          </div>
        </Dialog>
      )}
      {remove && <Confirm title={t('removePlugin')} text={t('removePluginText', { name: remove.name })} action={t('removePlugin')} onClose={() => setRemove(null)} onYes={() => void attempt(del(`/plugins/${remove.id}`))} />}
      {configure && <PluginSettings plugin={configure} onClose={() => setConfigure(null)} />}
    </>
  )
}
function PluginSettings({ plugin, onClose }: { plugin: Plugin; onClose: () => void }) {
  const [v, setV] = useState(Object.fromEntries(plugin.settings.map((s) => [s.id, String(plugin.values[s.id] ?? '')])))
  return (
    <Dialog title={plugin.name} onClose={onClose} footer={<Button tone="primary" onClick={() => void attempt(put(`/plugins/${plugin.id}/settings`, v)).then((ok) => ok && onClose())}>{t('save')}</Button>}>
      <div className="stack">{plugin.settings.map((s) => <TextField key={s.id} label={s.label} type={s.secret ? 'password' : 'text'} autoComplete="off" value={v[s.id] ?? ''} onChange={(x) => setV({ ...v, [s.id]: x })} />)}{plugin.logs.length > 0 && <pre className="plugin-log">{plugin.logs.join('\n')}</pre>}</div>
    </Dialog>
  )
}

const KINDS = ['member', 'guard', 'admin'] as const
type Kind = (typeof KINDS)[number]

function Accounts({ me }: { me: User }) {
  const [list, setList] = useState<User[]>([])
  const [adding, setAdding] = useState<{ name: string; password: string; kind: Kind } | null>(null)
  const [remove, setRemove] = useState<User | null>(null)
  const [password, setPassword] = useState(false)
  const load = () => { if (me.admin) void get<User[]>('/users').then(setList, () => {}) }
  useEffect(load, [useStore((s) => s.link === 'live')])
  return (
    <>
      {me.admin && (
        <div className="card set-rows">
          {list.map((u, i) => (
            <div key={u.id} className="set-user"><Avatar person={{ name: u.name, color: i, home: true }} size={44} /><span className="two-line"><b>{u.name}</b><small>{t(KINDS.find((k) => k !== 'member' && u[k]) ?? 'member')}</small></span>{u.id !== me.id && <IconButton label={t('removeUser', { name: u.name })} onClick={() => setRemove(u)}><Trash2 size={18} /></IconButton>}</div>
          ))}
          <button type="button" className="set-user" onClick={() => setAdding({ name: '', password: '', kind: 'member' })}><i aria-hidden><UserRoundPlus size={20} /></i><b>{t('addUser')}</b></button>
        </div>
      )}
      <div className="card set-rows">
        <Row title={t('changePass')} hint={t('passShort')}><Button onClick={() => setPassword(true)}>{t('change')}</Button></Row>
        <Row title={t('signedIn', { name: me.name })} hint={t('signOutHint')}><Button icon={<LogOut size={18} />} onClick={() => void signOut()}>{t('signOut')}</Button></Row>
      </div>
      <SignedIn admin={me.admin} />
      {password && <ChangePassword onClose={() => setPassword(false)} />}
      {adding && (
        <Dialog title={t('addUser')} onClose={() => setAdding(null)} footer={<Button tone="primary" onClick={() => void attempt(post('/users', { ...adding, admin: adding.kind === 'admin', guard: adding.kind === 'guard' })).then((ok) => ok && (setAdding(null), load()))}>{t('save')}</Button>}>
          <div className="stack"><TextField label={t('name')} value={adding.name} onChange={(name) => setAdding({ ...adding, name })} autoComplete="off" /><TextField label={t('password')} type="password" value={adding.password} onChange={(password) => setAdding({ ...adding, password })} autoComplete="new-password" /><fieldset className="may"><legend>{t('kind')}</legend>{KINDS.map((k) => <label key={k}><input type="radio" name="kind" checked={adding.kind === k} onChange={() => setAdding({ ...adding, kind: k })} /><span><b>{t(k)}</b><small>{t(`${k}Hint`)}</small></span></label>)}</fieldset></div>
        </Dialog>
      )}
      {remove && <Confirm title={t('removeUser', { name: remove.name })} text={t('removeUserText', { name: remove.name })} onClose={() => setRemove(null)} onYes={() => void attempt(del(`/users/${remove.id}`)).then(load)} />}
    </>
  )
}
function ChangePassword({ onClose }: { onClose: () => void }) {
  const [v, setV] = useState({ old: '', new: '' })
  return (
    <Dialog title={t('changePass')} onClose={onClose} footer={<Button tone="primary" onClick={() => void attempt(post('/password', v)).then((ok) => ok && void signOut(false))}>{t('save')}</Button>}>
      <div className="stack"><TextField label={t('old')} type="password" autoComplete="current-password" value={v.old} onChange={(old) => setV({ ...v, old })} /><TextField label={t('new')} hint={t('passHint')} type="password" autoComplete="new-password" value={v.new} onChange={(x) => setV({ ...v, new: x })} /></div>
    </Dialog>
  )
}

interface Versions { current: string; latest: string; newer: boolean; at: number; how: 'here' | 'android' | 'hand'; step: '' | 'running' | 'failed' }
function Updates({ daily }: { daily: boolean }) {
  const [now, setNow] = useState<Versions | null>(null), [busy, setBusy] = useState(false), [sure, setSure] = useState(false)
  const from = useRef(''), running = now?.step === 'running'
  useEffect(() => {
    let live = true, timer: ReturnType<typeof setTimeout>
    const look = () => void get<Versions>('/updates').then((v) => {
      if (!live) return
      // This page still is the one of the old version.
      if (from.current && from.current !== v.current) return location.reload()
      from.current = v.current
      setNow(v)
    }, () => {}).then(() => { if (live && running) timer = setTimeout(look, 2000) })
    look()
    return () => { live = false; clearTimeout(timer) }
  }, [running])
  const check = async () => {
    setBusy(true)
    const v = await attempt(post<Versions>('/updates'))
    if (v) setNow(v)
    setBusy(false)
  }
  if (!now) return null
  const page = 'https://github.com/pwn-all/Domochek/releases/latest'
  return (
    <div className="card set-rows">
      <Row title={`Domochek ${now.current}`} hint={!now.newer && (now.at ? t('latest', { when: `${day(now.at)}, ${time(now.at)}` }) : t('never'))}><Button icon={<RefreshCw size={18} />} disabled={busy || running} onClick={() => void check()}>{t('check')}</Button></Row>
      {now.newer && (
        <Row title={t('newer', { v: now.latest })} hint={<>{now.how !== 'here' && <>{t(now.how === 'android' ? 'getApk' : 'getByHand')} </>}<a href={page} target="_blank" rel="noreferrer">{t('whatsNew')}<ExternalLink size={13} aria-hidden /></a></>}>
          {now.how === 'here' ? <Button tone="primary" icon={<Download size={18} />} disabled={running} onClick={() => setSure(true)}>{t('update')}</Button> : <a className="btn primary" href={page} target="_blank" rel="noreferrer"><Download size={18} aria-hidden />{t('download')}</a>}
        </Row>
      )}
      {now.newer && running && <p role="status" className="cert-now set-row"><span className="spin" aria-hidden />{t('updating')}</p>}
      {now.newer && now.step === 'failed' && <p role="alert" className="hint set-row">{t('updateFailed')}</p>}
      <SwitchRow label={t('daily')} hint={t('dailyHint')} checked={daily} onChange={(updates) => void saveSettings({ updates })} />
      {sure && <Confirm title={`${t('update')}: Domochek ${now.latest}`} text={t('updateText', { v: now.latest })} action={t('update')} onClose={() => setSure(false)} onYes={() => void attempt(post('/updates/install')).then((ok) => ok && setNow({ ...now, step: 'running' }))} />}
    </div>
  )
}

function Data({ draft, onChange }: { draft: Settings; onChange: (s: Settings) => void }) {
  const file = useRef<HTMLInputElement>(null)
  const [restore, setRestore] = useState<File | null>(null)
  /** The hub starts anew, and until it listens there is only the browser's own page to be seen. */
  const back = () => void get('/status').then(() => location.assign('/'), () => setTimeout(back, 1000))
  return (
    <div className="card set-rows">
      <Row title={t('keep')} hint={t('keepHint')}><span className="set-number"><NumberField label={t('keep')} value={draft.historyDays} onChange={(d) => onChange({ ...draft, historyDays: Math.max(1, Math.min(3650, Math.round(d))) })} />{t('days')}</span></Row>
      <Row title={t('backup')} hint={t('backupHint')}><Button icon={<Download size={18} />} onClick={() => void attempt(get('/confirm')).then((ok) => ok && location.assign('/api/backup'))}>{t('download')}</Button></Row>
      <Row title={t('restore')} hint={t('restoreHint')}><Button icon={<Upload size={18} />} onClick={() => file.current?.click()}>{t('chooseFile')}</Button></Row>
      <input ref={file} type="file" accept=".db" hidden onChange={(e) => (setRestore(e.target.files?.[0] ?? null), (e.target.value = ''))} />
      {restore && <Confirm title={t('restore')} text={t('restoreText', { name: restore.name })} action={t('restore')} onClose={() => setRestore(null)} onYes={() => void attempt(get('/confirm').then(() => request('POST', '/restore', restore))).then((ok) => { if (ok) { toast(t('restoring')); setTimeout(back, 5000) } })} />}
    </div>
  )
}
