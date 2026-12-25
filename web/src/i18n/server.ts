import { getLang, tr } from '.'
import { MAKERS_RU } from './makers'
import { table } from '../lib/table'

/** The hub, its adapters and plugins speak English; these are the sentences people meet. Others are shown as they are. */
const RU: Record<string, string> = table({
  // Accounts and data
  'wrong name or password': 'Неверное имя или пароль',
  'the password needs at least 8 characters': 'В пароле должно быть не меньше 8 символов',
  'the password is too long': 'Слишком длинный пароль',
  'the current password is wrong': 'Текущий пароль неверный',
  'this name is taken': 'Это имя уже занято',
  'names differ only in case': 'Имена отличаются только регистром букв',
  'enter a name of up to 60 characters': 'Введите имя, не длиннее 60 символов',
  'this hub already has an owner': 'У этого хаба уже есть владелец',
  'the last administrator cannot be removed': 'Нельзя удалить последнего администратора',
  'only an administrator can change this': 'Менять это может только администратор',
  'guards only watch the cameras': 'Охрана только смотрит камеры',
  // The public certificate
  "Let's Encrypt gives certificates only to those who accept its terms": "Let's Encrypt выдаёт сертификаты только тем, кто принял его условия",
  'enter the key of the DNS service': 'Введите токен службы DNS',
  'this is not a key of the DNS service': 'Это не похоже на токен службы DNS',
  'the hub is already getting a certificate': 'Хаб уже получает сертификат',
  "Let's Encrypt cannot be reached": "Let's Encrypt недоступен",
  "Let's Encrypt refuses: {}": "Let's Encrypt отказывает: $1",
  "Let's Encrypt did not answer in time": "Let's Encrypt не ответил вовремя",
  'the hub has no address in the home network': 'У хаба нет адреса в домашней сети',
  "Let's Encrypt offers no proof through DNS": "Let's Encrypt не предложил подтверждение через DNS",
  "Let's Encrypt did not find the proof in the DNS": "Let's Encrypt не нашёл подтверждение в DNS. Попробуйте ещё раз через несколько минут",
  'enter a name such as home.example.org': 'Введите имя вида home.example.org',
  'this service does not look after such a name': 'Эта служба не ведёт такие имена',
  'DuckDNS cannot be reached': 'DuckDNS недоступен',
  'DuckDNS does not know this name with this key': 'DuckDNS не знает такое имя с этим токеном',
  'Cloudflare cannot be reached': 'Cloudflare недоступен',
  'Cloudflare refuses this key. It needs the right to edit the DNS of this domain': 'Cloudflare не принимает этот токен. Ему нужно право менять DNS этого домена',
  'Cloudflare does not look after this domain, or the key is for another one': 'Cloudflare не обслуживает этот домен, или токен выдан для другого',
  'this name already leads somewhere else; take one of its own, such as home.example.org': 'Это имя уже ведёт в другое место. Возьмите отдельное, например home.example.org',
  'The certificate could not be renewed': 'Не удалось продлить сертификат',
  'please sign in': 'Войдите в систему',
  'the file is too large': 'Файл слишком большой',
  'this file is not a Domochek backup, or it comes from a newer version': 'Это не резервная копия Domochek, или она сделана в более новой версии',
  'the plan was changed on another device': 'План изменили на другом устройстве',
  'the hub could not complete this, see its log': 'Хаб не смог это выполнить, подробности в его журнале',
  'the weather service cannot be reached': 'Сервис погоды недоступен',
  'this phone is not in the home network of the hub': 'Этот телефон не в домашней сети хаба',
  'noticing arrivals by phone is switched off': 'Приход по телефону сейчас не отслеживается',
  'this link is not valid any more': 'Эта ссылка больше не действует',
  'tariff times must look like 23:00': 'Время тарифа пишется так: 23:00',
  'one attempt at a time, try again in a moment': 'По одной попытке за раз, повторите через мгновение',
  'the settings have changed, enter the password again': 'Настройки изменились, введите пароль ещё раз',
  'the address has changed, enter the password again': 'Адрес изменился, введите пароль ещё раз',
  'someone else has changed this automation, open it again': 'Этот сценарий изменил кто-то ещё, откройте его заново',
  // Faces
  'the recognition models could not be downloaded': 'Не удалось загрузить модели распознавания. Проверьте интернет: хаб повторит через минуту.',
  'switch on face recognition first': 'Сначала включите распознавание лиц',
  'this picture cannot be read': 'Этот снимок не удалось прочитать',
  'no face was found on this photo': 'На этом фото не найдено лицо',
  'there must be only one face on the photo': 'На фото должно быть только одно лицо',
  'the face is too small, come closer': 'Лицо слишком мелкое, снимите ближе',
  'ten photos are enough': 'Десяти фото достаточно',
  // Devices
  'this search has expired, search again': 'Результаты поиска устарели, повторите поиск',
  'the device did not answer in time': 'Устройство не ответило вовремя',
  'the integration is not running': 'Интеграция не запущена',
  'the camera did not answer': 'Камера не отвечает',
  'live video is not available for this camera': 'Живое видео для этой камеры недоступно',
  'Add a camera by address': 'Добавить камеру по адресу',
  'Add Shelly by address': 'Добавить Shelly по адресу',
  'RTSP stream or HTTP snapshot URL': 'Адрес RTSP-потока или HTTP-снимка',
  'IP address or hostname': 'IP-адрес или имя в сети',
  'ONVIF address': 'Адрес ONVIF',
  'Username': 'Имя пользователя',
  'prices must be numbers': 'Цена должна быть числом',
  'this device has no connection settings': 'У этого устройства нет настроек подключения',
  'Password': 'Пароль',
  'Shelly password': 'Пароль Shelly',
  'BTHome bind key (32 hex digits)': 'Ключ BTHome (32 шестнадцатеричных знака)',
  'Start go2rtc and check its address in Settings.': 'Запустите go2rtc и проверьте его адрес в настройках.',
  'Add an RTSP stream to use live video.': 'Для живого видео нужен RTSP-поток.',
  'Check the camera address, credentials and clock.': 'Проверьте адрес камеры, имя, пароль и время на ней.',
  'Check the network or enter the camera address manually.': 'Проверьте сеть или введите адрес камеры вручную.',
  'Enter the username and password in their separate fields.': 'Введите имя и пароль в отдельные поля, а не в адрес.',
  'Use a stream address on the same host as the camera.': 'Адрес потока должен быть на самой камере.',
  'Reduce the camera resolution.': 'Уменьшите разрешение камеры.',
  'Choose a camera with JPEG snapshots.': 'Нужна камера со снимками JPEG.',
  'Enter the Shelly IP address or hostname.': 'Введите IP-адрес или имя Shelly в сети.',
  'Check the Shelly address and network connection.': 'Проверьте адрес Shelly и сеть.',
  'Check the Shelly password.': 'Проверьте пароль Shelly.',
  'Check that this Shelly has a supported output or meter.': 'У этого Shelly нет поддерживаемого выхода или счётчика.',
  'The Shelly address changed. Search again.': 'Адрес Shelly изменился. Повторите поиск.',
  'Open the Domochek app on the hub: sensors need Android 12 or newer, Bluetooth switched on and your permission.': 'Откройте приложение Domochek на хабе: для датчиков нужны Android 12 или новее, включённый Bluetooth и ваше разрешение.',
  "Start BlueZ and turn on the hub's Bluetooth adapter.": 'Включите Bluetooth на хабе: служба BlueZ не отвечает.',
  'Wake the sensor and search again.': 'Разбудите датчик и повторите поиск.',
  "Enter the sensor's 32-digit hexadecimal BTHome bind key.": 'Введите ключ BTHome этого датчика: 32 шестнадцатеричных знака.',
  'Enter your MQTT broker in settings.': 'Укажите MQTT-брокер в настройках.',
  'Check the MQTT address and credentials in settings.': 'Проверьте адрес, имя и пароль MQTT в настройках.',
  'Reconnect the MQTT broker and search again.': 'Нет связи с MQTT-брокером. Проверьте его и повторите поиск.',
  'Reconnect the MQTT broker.': 'Нет связи с MQTT-брокером.',
  'Search for the MQTT device again.': 'Найдите это устройство заново.',
  'Enter the Home Assistant address and token in settings.': 'Укажите адрес и токен Home Assistant в настройках.',
  'Check the Home Assistant address and token, then try again.': 'Проверьте адрес и токен Home Assistant и повторите.',
  'Search for the Home Assistant device again.': 'Найдите это устройство заново.',
  // Heat pumps and water taps
  'Defrosting': 'Оттаивание',
  'Heat per electricity (COP)': 'Тепло на единицу электричества (COP)',
  'Lambda hot water': 'Горячая вода Lambda',
  'This JUDO appliance has no tap that the hub can close.': 'В этом приборе JUDO нет крана, который хаб может закрыть.',
  'Switch on the REST API of this appliance on app.watercryst.com first.': 'Сначала включите REST API этого прибора на app.watercryst.com.',
  // Plugins
  'Fill in the required plugin settings.': 'Заполните обязательные настройки плагина.',
  'Review and approve the plugin permissions.': 'Проверьте и одобрите права плагина.',
  'Install bubblewrap and enable user namespaces, or set DOMOCHEK_PLUGIN_SANDBOX=off only for trusted plugins.': 'Песочница для плагинов не запускается. Нужен bubblewrap (sudo apt install bubblewrap), и система должна разрешать ему пространства имён пользователей (user namespaces).',
  'Check plugin.json and upload a safe zip with at most 2,000 entries and 50 MiB unpacked.': 'Это не похоже на плагин: в ZIP-файле нужен корректный plugin.json.',
  'Check the fields in plugin.json.': 'Ошибка в plugin.json.',
  'Restart the plugin.': 'Плагин остановился. Выключите его и включите снова.',
  'The plugin stopped responding. Check its settings and try again.': 'Плагин не отвечает. Проверьте его настройки и повторите.',
  'The plugin could not complete the request. Check the device and settings.': 'Плагин не смог это выполнить. Проверьте устройство и настройки.',
  // Alarms
  'Water detected': 'Обнаружена вода',
  'Gas detected': 'Обнаружен газ',
  'Smoke detected': 'Обнаружен дым',
  'The programme has finished': 'Программа завершена',
  // The assistant, speech and keys
  'an administrator has not switched the assistant on': 'Администратор не включил управление голосом и текстом',
  'this sentence is too long': 'Слишком длинная фраза',
  'say or type something': 'Скажите или напишите что-нибудь',
  'this language is not downloaded yet': 'Этот язык ещё не загружен: Настройки → Голос и чат',
  'this recording is not usable': 'Эту запись не удалось прочитать',
  'I did not hear any words': 'Я не расслышал слов',
  'the hub is still listening to somebody else, try again in a moment': 'Хаб ещё слушает кого-то другого, повторите через мгновение',
  'another language is being downloaded': 'Сейчас загружается другой язык',
  'the hub has too little space for this language': 'На хабе не хватает места для этого языка',
  'the hub has too little free memory for speech': 'Хабу не хватает свободной памяти для распознавания речи',
  'the language could not be downloaded': 'Не удалось загрузить язык. Проверьте интернет и попробуйте ещё раз',
  'the downloaded model is damaged': 'Файл пришёл повреждённым или не тот, хаб его удалил. Попробуйте ещё раз',
  'enter a name of up to 40 characters': 'Введите название, не длиннее 40 символов',
  'there are too many keys already': 'Ключей уже слишком много, удалите ненужные',
  'this key is gone already': 'Этот ключ уже удалён',
  // Automations
  'give the automation a name of up to 80 characters': 'Назовите сценарий, не длиннее 80 символов',
  'this password is among the first ones anybody would try, choose another': 'Этот пароль подбирают одним из первых, выберите другой',
  'this device is signed out already': 'На этом устройстве выход уже выполнен',
  'type your password again': 'Нужно ещё раз ввести пароль',
  'set the hub up from the home network': 'Первую настройку можно сделать только из домашней сети',
  'A hub on Android cannot see which phones are in the Wi-Fi.': 'Хаб на Android не видит, какие телефоны есть в Wi-Fi.',
  'Plugins do not run on Android: there is no way to lock them in.': 'На Android плагины не запускаются: их там нельзя надёжно изолировать.',
  'this phone was linked from another account': 'Этот телефон привязали из другой учётной записи',
  'open the hub over HTTPS': 'Откройте хаб по защищённому адресу, https://',
  'open the hub over HTTPS first, then switch this on': 'Сначала откройте хаб по защищённому адресу, https://, потом включите это',
  'an administrator has switched this automation off': 'Администратор выключил этот сценарий',
  'The backup is in place': 'Копия восстановлена',
  'Accounts and passwords are those of the backup. Look through the list of accounts.': 'Учётные записи и пароли взяты из копии. Просмотрите список учётных записей.',
  'This page belongs to another attempt. Connect it again.': 'Эта страница от другой попытки. Подключите заново.',
  'This version comes from another author. Look through it before you switch it on.': 'У этой версии другой автор. Проверьте её, прежде чем включать.',
  'This device shows another certificate than before. If you have replaced, reset or updated it, connect it again.': 'Устройство показывает не тот сертификат, что раньше. Если вы его заменили, сбросили или обновили, подключите его заново.',
  'add at least one action': 'Добавьте хотя бы одно действие',
  'a pause can last a day at most': 'Пауза может длиться не больше суток',
  'It ran too many times within a minute. Check whether rules trigger each other in a circle.': 'Сработал слишком много раз за минуту. Проверьте, не запускают ли сценарии друг друга по кругу.',
  'Virtual device': 'Виртуальное устройство',
  // With something in the middle: `{}` here, `$1` there.
  'Heating circuit {}': 'Контур отопления $1',
  'Lambda hot water {}': 'Горячая вода Lambda $1',
  'too many wrong attempts, try again in {} min': 'Слишком много неверных попыток. Попробуйте снова через $1 мин',
  'It seems to be at another address now: {}. Connect it again there.': 'Похоже, устройство теперь по другому адресу: $1. Подключите его там заново.',
  'This version is older than {}. Switch it on if that is what you want.': 'Эта версия старее, чем $1. Включите её, если так и задумано.',
  'already added as “{}”': 'Уже добавлено: «$1»',
  'A virtual device cannot take the place of a real one.': 'Виртуальное устройство не может занять место настоящего.',
  '“{}” is required': 'Заполните поле «$1»',
  'enter “{}” again': 'Введите поле «$1» заново: данные перед ним изменились',
  '{} did not answer': '$1: нет ответа',
  'Camera {}': 'Камера $1',
  'the integration “{}” is not running': 'Интеграция «$1» не запущена',
  'Plugin {} stopped': 'Плагин $1 остановлен',
  'Automation “{}” was turned off': 'Автоматизация «$1» выключена',
})

/** Only sentences of the hub have details after a colon that can be left out; "Lock: open" is about a device called Lock. */
const SENTENCES = new Set(Object.keys(RU))
for (const [en, ru] of Object.entries(MAKERS_RU)) RU[en] ??= ru
/** Sentences with a gap: `{}` in English, `$1` for the first one in the translation. */
const GAPS: [RegExp, string][] = Object.keys(RU).filter((en) => en.includes('{}'))
  .map((en) => [new RegExp(`^${en.split('{}').map((part) => part.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('(.+)')}$`), en])

export function localize(message: string): string {
  const own = (en: string) => (RU[en] ? tr(en, RU[en]) : en)
  const plain = message.charAt(0).toUpperCase() + message.slice(1)
  if (getLang() === 'en') return plain
  const head = message.split(':')[0]!
  for (const en of [message, ...(SENTENCES.has(head) ? [head] : [])]) if (own(en) !== en) return own(en)
  // Inside a sentence the hub quotes labels, and those have a translation too.
  for (const [re, en] of GAPS) if (re.test(message)) return message.replace(re, (_, ...names: string[]) => {
    // A sentence that a language file lacks stays English, with `{}` for its gaps.
    let gap = 0
    return own(en).replace(/\$(\d)|\{\}/g, (_, n?: string) => own(names[n ? +n - 1 : gap++]!))
  })
  return getLang() === 'ru' ? message : plain
}
