import { tr } from '../i18n'
import { table } from './table'

/** The steps in the language of the page. */
export const stepsOf = ({ steps: { en, ru } }: { steps: { en: string[]; ru: string[] } }) => en.map((s, i) => tr(s, ru[i]!))

/** Where the answers come from: what to press on the device, or which page of the maker gives a key. */
export const HELP: Record<string, { url?: string; steps: { en: string[]; ru: string[] } }> = table({
  matter: {
    url: 'https://github.com/matter-js/matterjs-server/blob/main/docs/docker.md',
    steps: {
      en: ['Install the free Matter server beside the hub once; the page below and docs/SUPPORTED.md show the command.', 'Its address is already filled in if it runs on the same computer as the hub.', 'After that a device is added by the code printed on it, or by a code that its own app or another smart home shows under “Share”.'],
      ru: ['Один раз установите рядом с хабом бесплатный сервер Matter: команда есть на странице ниже и в docs/SUPPORTED.md.', 'Если он работает на том же компьютере, что и хаб, адрес уже заполнен.', 'Дальше прибор добавляется по коду, напечатанному на нём, или по коду, который показывает его приложение либо другой умный дом в разделе «Поделиться».'],
    },
  },
  hue: {
    steps: {
      en: ['Choose the bridge that was found, or type its address: the Hue app shows it under Settings, Bridge.', 'Press the round button on the bridge.', 'Within 30 seconds press “Connect” here.'],
      ru: ['Выберите найденный мост или введите его адрес: приложение Hue показывает его в «Настройки», «Мост».', 'Нажмите круглую кнопку на мосту.', 'В течение 30 секунд нажмите здесь «Подключить».'],
    },
  },
  homeconnect: {
    url: 'https://developer.home-connect.com/applications',
    steps: {
      en: ['Create a free developer account and register an application; as its flow choose “Device Flow”.', 'Copy the Client ID and the Client Secret here. A new application starts working after about 15 minutes.', 'Sign out of the developer page, press “Connect” here and allow the access with the account of your Home Connect app.', 'To start programmes from here, switch on remote start at the appliance.'],
      ru: ['Создайте бесплатную учётную запись разработчика и зарегистрируйте приложение; способ входа выберите «Device Flow».', 'Скопируйте сюда Client ID и Client Secret. Новое приложение начинает работать примерно через 15 минут.', 'Выйдите из кабинета разработчика, нажмите здесь «Подключить» и разрешите доступ под учётной записью из приложения Home Connect.', 'Чтобы запускать программы отсюда, включите на самом приборе дистанционный запуск.'],
    },
  },
  electrolux: {
    url: 'https://developer.electrolux.one',
    steps: {
      en: ['Open the page below and sign in with the e-mail and password of your Electrolux, AEG or Frigidaire app.', 'Open the Dashboard, create an API key and copy it here.', 'There, generate an access token and a refresh token and copy both here.', 'Use this pair of tokens only here: if another program uses it too, both lose access.'],
      ru: ['Откройте страницу ниже и войдите с почтой и паролем от приложения Electrolux, AEG или Frigidaire.', 'Откройте Dashboard, создайте API key и скопируйте его сюда.', 'Там же создайте access token и refresh token и скопируйте сюда оба.', 'Используйте эту пару токенов только здесь: если её возьмёт ещё одна программа, доступ пропадёт у обеих.'],
    },
  },
  liebherr: {
    steps: {
      en: ['Connect the appliance in the Liebherr SmartDevice app if you have not done so yet.', 'In the app open Settings, become a beta tester and switch on the HomeAPI beta.', 'Generate a new key there and copy it here at once: the app shows it only once.'],
      ru: ['Подключите прибор в приложении Liebherr SmartDevice, если ещё не сделали этого.', 'В приложении откройте настройки, станьте бета-тестером и включите бета-версию HomeAPI.', 'Создайте там новый ключ и сразу скопируйте его сюда: приложение показывает его только один раз.'],
    },
  },
  smartthings: {
    url: 'https://developer.smartthings.com/smartthingsapi',
    steps: {
      en: ['Samsung charges for this access: since 4 November 2026 it needs the Developer plan for $4.99 a month. Subscribe on the page below with the Samsung account that has your devices.', 'In the Developer Console open Service Integrations → Get Started and create an “API Access App” with the permissions r:devices:*, x:devices:* and sse. As its redirect URI enter the return address from this form.', 'Samsung accepts only return addresses that start with https://. If yours starts with http://, enter http://localhost here and there; after signing in, copy the address of the empty page into this form.', 'Copy the Client ID and the Client Secret here at once, the secret is shown only one time. Then press “Connect” and choose your home.'],
      ru: ['Samsung берёт за этот доступ деньги: с 4 ноября 2026 года нужен тариф Developer за 4,99 $ в месяц. Оформите его на странице ниже под тем аккаунтом Samsung, в котором ваши устройства.', 'В Developer Console откройте Service Integrations → Get Started и создайте «API Access App» с разрешениями r:devices:*, x:devices:* и sse. В поле redirect URI вставьте адрес возврата из этой формы.', 'Samsung принимает только адреса возврата, которые начинаются с https://. Если ваш начинается с http://, укажите и здесь, и там http://localhost, а после входа скопируйте в эту форму адрес открывшейся пустой страницы.', 'Сразу скопируйте сюда Client ID и Client Secret: секрет показывают только один раз. Затем нажмите «Подключить» и выберите свой дом.'],
    },
  },
  thinq: {
    url: 'https://connect-pat.lgthinq.com',
    steps: {
      en: ['Open the page below and sign in with the LG account you use in the ThinQ app.', 'Press ADD NEW TOKEN, enter any name, tick all permissions and press CREATE TOKEN.', 'Copy the token here and enter the country of your LG account as two letters, for example DE or US.', 'To start a washing machine, dryer or dishwasher from here, first switch on remote start on the appliance itself.'],
      ru: ['Откройте страницу ниже и войдите в аккаунт LG, которым пользуетесь в приложении ThinQ.', 'Нажмите ADD NEW TOKEN, введите любое название, отметьте все разрешения и нажмите CREATE TOKEN.', 'Скопируйте токен сюда и укажите страну своего аккаунта LG двумя буквами, например DE или US.', 'Чтобы запускать отсюда стиральную, сушильную или посудомоечную машину, сначала включите дистанционный запуск на самом приборе.'],
    },
  },
  smarthq: {
    url: 'https://developer.smarthq.com',
    steps: {
      en: ['Open the page below, sign in with your SmartHQ account and choose Apps → Add app. Pick the name with care, it cannot be changed later.', 'As the callback URL enter the return address from this form.', 'Open Credentials of the new app and copy the Client ID and the Client Secret here.', 'Press “Connect” and allow access. To start an appliance from here, first switch on remote start on the appliance itself.'],
      ru: ['Откройте страницу ниже, войдите в аккаунт SmartHQ и выберите Apps → Add app. Название выбирайте сразу: потом его не изменить.', 'В поле callback URL вставьте адрес возврата из этой формы.', 'Откройте раздел Credentials нового приложения и скопируйте сюда Client ID и Client Secret.', 'Нажмите «Подключить» и разрешите доступ. Чтобы запускать прибор отсюда, сначала включите дистанционный запуск на нём самом.'],
    },
  },
  ecovacs: {
    url: 'https://open.ecovacs.com',
    steps: {
      en: ['Open the page below and sign in with the account you use in the Ecovacs app. In mainland China the page is open.ecovacs.cn.', 'Choose the longest validity, create a service key (AK) and copy it here.', 'Give every robot its own name in the Ecovacs app: the key finds a robot only by its name.', 'When the key runs out, make a new one on the same page and enter it here.'],
      ru: ['Откройте страницу ниже и войдите в аккаунт, которым пользуетесь в приложении Ecovacs. Для материкового Китая страница другая: open.ecovacs.cn.', 'Выберите самый долгий срок действия, создайте сервисный ключ (AK) и скопируйте его сюда.', 'Дайте каждому роботу своё имя в приложении Ecovacs: по ключу робота можно найти только по имени.', 'Когда срок ключа закончится, создайте новый на той же странице и введите его здесь.'],
    },
  },
  tuya: {
    url: 'https://platform.tuya.com/',
    steps: {
      en: ['Open the page below, register for free and create a cloud project (Cloud, Development). As its data centre choose the one of the country set in your Smart Life or Tuya app.', 'In the project open Devices, “Link Tuya App Account”, “Add App Account” and scan the QR code with that app.', 'Copy the Access ID and the Access Secret from the overview of the project, and choose the same data centre here.', 'The free trial ends after a few months: extend it on the same page when the hub says so.'],
      ru: ['Откройте страницу ниже, бесплатно зарегистрируйтесь и создайте облачный проект (Cloud, Development). Дата-центр выберите тот, что соответствует стране в вашем приложении Smart Life или Tuya.', 'В проекте откройте Devices → «Link Tuya App Account» → «Add App Account» и отсканируйте QR-код этим приложением.', 'Скопируйте сюда Access ID и Access Secret со страницы проекта и укажите тот же дата-центр.', 'Бесплатный период длится несколько месяцев: когда хаб об этом напомнит, продлите его на той же странице.'],
    },
  },
  switchbot: {
    steps: {
      en: ['In the SwitchBot app open Profile, Preferences, About and tap “App Version” ten times.', 'Open “Developer Options” that appeared there and press “Get Token”.', 'Copy the token and the secret key here.', 'Bluetooth devices need a SwitchBot hub, and “Cloud Service” has to be on in the settings of each device.'],
      ru: ['В приложении SwitchBot откройте «Профиль» → «Настройки» → «О приложении» (Profile, Preferences, About) и десять раз нажмите на версию приложения (App Version).', 'Откройте появившийся пункт «Developer Options» и нажмите «Get Token».', 'Скопируйте сюда токен и секретный ключ.', 'Устройствам с Bluetooth нужен хаб SwitchBot, а в настройках каждого должна быть включена облачная служба (Cloud Service).'],
    },
  },
  yandex: {
    url: 'https://oauth.yandex.com/client/new/',
    steps: {
      en: ['Open the page below, sign in with the account of your Yandex smart home and create an application for access to an API.', 'Add the permissions iot:view and iot:control, and enter https://oauth.yandex.com/verification_code as its Redirect URI.', 'Copy the Client ID and the Client Secret here and press “Connect”.', 'Allow the access on the page that opens and copy the code it shows here within ten minutes.'],
      ru: ['Откройте страницу ниже, войдите в аккаунт, к которому подключён ваш умный дом Яндекса, и создайте приложение для доступа к API.', 'Добавьте права iot:view и iot:control, а в поле Redirect URI укажите https://oauth.yandex.com/verification_code.', 'Скопируйте сюда Client ID и Client Secret и нажмите «Подключить».', 'На открывшейся странице разрешите доступ и в течение десяти минут введите здесь показанный код.'],
    },
  },
  ewelink: {
    url: 'https://dev.ewelink.cc',
    steps: {
      en: ['Open the page below, register as a personal developer (free) and create an application. If it asks for a redirect URL, copy the return address from this form.', 'Copy the App ID and the App Secret here and press “Connect”.', 'Sign in with the account of your eWeLink app. If the page that follows does not close by itself, copy its whole address here at once: it works for half a minute only.', 'The App ID is valid for one year, then renew it on the same page.'],
      ru: ['Откройте страницу ниже, зарегистрируйтесь как частный разработчик (бесплатно) и создайте приложение. Если там спросят адрес перенаправления (Redirect URL), скопируйте адрес возврата из этой формы.', 'Скопируйте сюда App ID и App Secret и нажмите «Подключить».', 'Войдите в аккаунт приложения eWeLink. Если следующая страница не закроется сама, сразу скопируйте сюда её адрес целиком: он действует всего полминуты.', 'App ID выдаётся на год, потом его нужно продлить на той же странице.'],
    },
  },
  cube: {
    steps: {
      en: ['Open the page of the iHost in a browser, usually http://ihost.local, and leave it open.', 'Enter its IP address here and press “Connect”.', 'Press “Done” in the message that appears on the page of the iHost, then press “Connect” here again within 5 minutes.'],
      ru: ['Откройте в браузере страницу iHost, обычно это http://ihost.local, и не закрывайте её.', 'Введите здесь его IP-адрес и нажмите «Подключить».', 'На странице iHost появится сообщение: нажмите в нём «Done», а затем в течение 5 минут ещё раз нажмите здесь «Подключить».'],
    },
  },
  atomberg: {
    url: 'https://developer.atomberg-iot.com/overview',
    steps: {
      en: ['In the Atomberg Home app switch on Developer Mode.', 'Copy the API key and the refresh token that it shows here.', 'If the hub is in the same network as the fans, it controls them directly; otherwise it may ask the Atomberg cloud only 100 times a day.'],
      ru: ['В приложении Atomberg Home включите режим разработчика (Developer Mode).', 'Скопируйте сюда показанные там ключ API (API key) и токен обновления (refresh token).', 'Если хаб находится в одной сети с вентиляторами, он управляет ими напрямую. Иначе доступно только 100 обращений к облаку Atomberg в день.'],
    },
  },
  fronius: {
    steps: {
      en: ['Open the inverter\'s own page: type its IP address into a browser.', 'On a GEN24, open “Communication”, then “Solar API”, and switch it on.', 'Type the same IP address here.'],
      ru: ['Откройте страницу инвертора: введите его IP-адрес в браузере.', 'На GEN24 откройте «Communication», затем «Solar API», и включите его.', 'Введите тот же IP-адрес здесь.'],
    },
  },
  enphase: {
    url: 'https://entrez.enphaseenergy.com',
    steps: {
      en: ['Open the page and sign in with your Enphase account.', 'Choose your system and its gateway and create a token. It is valid for one year.', 'Copy the whole token and paste it here.', 'As the address, type the gateway\'s IP address from your router\'s list of devices, or envoy.local.'],
      ru: ['Откройте страницу и войдите со своей учётной записью Enphase.', 'Выберите свою систему и её шлюз и создайте токен. Он действует один год.', 'Скопируйте токен целиком и вставьте его здесь.', 'В качестве адреса введите IP-адрес шлюза из списка устройств роутера или envoy.local.'],
    },
  },
  homewizard: {
    steps: {
      en: ['In the HomeWizard app, open “Settings”, “Meters”, choose the device and switch on “Local API”.', 'Find its IP address in your router\'s list of devices and type it here.', 'The plug-in battery has no such switch: type its address, press the button on it, then connect.'],
      ru: ['В приложении HomeWizard откройте «Settings», «Meters», выберите устройство и включите «Local API».', 'Найдите IP-адрес устройства в списке подключённых устройств роутера и введите его здесь.', 'У аккумулятора такого переключателя нет: введите его адрес, нажмите кнопку на нём и подключите.'],
    },
  },
  goe: {
    steps: {
      en: ['In the go-e app, switch on “HTTP API v2” in the charger\'s settings.', 'Find its IP address in your router\'s list of devices and type it here.'],
      ru: ['В приложении go-e включите «HTTP API v2» в настройках зарядной станции.', 'Найдите IP-адрес устройства в списке подключённых устройств роутера и введите его здесь.'],
    },
  },
  sonnen: {
    steps: {
      en: ['Find the battery\'s IP address in your router\'s list of devices and type it here. That is enough for the readings.', 'To change the reserve from here, open that address in a browser and go to “Software-Integration”.', 'Create a token there, allow writing for the JSON API, and paste the token here.'],
      ru: ['Найдите IP-адрес аккумулятора в списке устройств роутера и введите его здесь. Для показаний этого достаточно.', 'Чтобы менять запас отсюда, откройте этот адрес в браузере и перейдите в «Software-Integration».', 'Создайте там токен, разрешите запись для JSON API и вставьте токен здесь.'],
    },
  },
  ez1: {
    steps: {
      en: ['By day, while the panels are working, stand near the inverter and connect to it over Bluetooth in the AP EasyPower app.', 'Open “Settings” and switch on “Local Mode”.', 'Find its IP address in your router\'s list of devices and type it here.'],
      ru: ['Днём, пока панели работают, подойдите к инвертору и подключитесь к нему по Bluetooth в приложении AP EasyPower.', 'Откройте «Settings» и включите «Local Mode».', 'Найдите IP-адрес устройства в списке подключённых устройств роутера и введите его здесь.'],
    },
  },
  zendure: {
    steps: {
      en: ['In the Zendure app, add HEMS to the device and leave it again: that switches on the local access.', 'Find its IP address in your router\'s list of devices and type it here.'],
      ru: ['В приложении Zendure добавьте для устройства HEMS и выйдите из него: так включается локальный доступ.', 'Найдите IP-адрес устройства в списке подключённых устройств роутера и введите его здесь.'],
    },
  },
  marstek: {
    steps: {
      en: ['In the Marstek app, open the battery and switch on “Local API”. Keep port 30000.', 'Find its IP address in your router\'s list of devices and type it here.', 'If you chose another port, type it after the address, such as 192.168.1.11:49200.'],
      ru: ['В приложении Marstek откройте аккумулятор и включите «Local API». Порт оставьте 30000.', 'Найдите IP-адрес устройства в списке подключённых устройств роутера и введите его здесь.', 'Если вы выбрали другой порт, допишите его после адреса, например 192.168.1.11:49200.'],
    },
  },
  sunspec: {
    steps: {
      en: ['Open the settings of the inverter (its own page or the installer\'s app) and switch on Modbus TCP. If there is a choice of formats, take SunSpec.', 'Copy the IP address of the inverter from its network settings or from your router and enter it here.', 'If its Modbus settings show a unit number (also called device ID or slave ID) other than 1, enter that too. If the meter has a number of its own, enter both with a comma.'],
      ru: ['Откройте настройки инвертора (его страницу или приложение установщика) и включите Modbus TCP. Если предлагают выбрать формат, выберите SunSpec.', 'Найдите IP-адрес инвертора в его сетевых настройках или в роутере и введите его здесь.', 'Если в настройках Modbus указан номер устройства (Unit ID, Device ID или Slave ID) не 1, введите и его. Если у счётчика свой номер, введите оба через запятую.'],
    },
  },
  victron: {
    steps: {
      en: ['On the GX device (Cerbo, Venus) open Settings, Services and switch on Modbus TCP.', 'Copy its IP address from the network settings of the GX device or from your router and enter it here.'],
      ru: ['На устройстве GX (Cerbo, Venus) откройте Settings, затем Services и включите Modbus TCP.', 'Найдите его IP-адрес в сетевых настройках устройства GX или в роутере и введите его здесь.'],
    },
  },
  keba: {
    steps: {
      en: ['Ask an electrician to set the DIP switch DSW1.3 inside the charger to ON: it allows control over Modbus TCP.', 'Do not control the charger over UDP from another program at the same time.', 'Copy the IP address of the charger from your router and enter it here.'],
      ru: ['Попросите электрика перевести DIP-переключатель DSW1.3 внутри станции в положение ON: он разрешает управление по Modbus TCP.', 'Не управляйте станцией одновременно из другой программы по UDP.', 'Найдите IP-адрес станции в роутере и введите его здесь.'],
    },
  },
  ocpp: {
    steps: {
      en: ['Find the charger ID in the OCPP settings of the charger\'s app, or make one up. Think of a password of at least 12 characters. Enter both here.', 'In the charger\'s app open the OCPP settings (Wallbox: Settings, External Management, OCPP) and enter the same ID, the same password and the address ws://ADDRESS/ocpp, where ADDRESS is what you type in the browser to open the hub, for example ws://192.168.1.10/ocpp or ws://192.168.1.10:8080/ocpp.', 'Save. The charger calls the hub by itself; until then it is shown here as offline.'],
      ru: ['Найдите ID станции в настройках OCPP в её приложении или придумайте его. Придумайте пароль не короче 12 символов. Введите то и другое здесь.', 'В приложении станции откройте настройки OCPP (у Wallbox: Settings, External Management, OCPP) и введите тот же ID, тот же пароль и адрес ws://АДРЕС/ocpp, где АДРЕС — то, что вы набираете в браузере, чтобы открыть хаб, например ws://192.168.1.10/ocpp или ws://192.168.1.10:8080/ocpp.', 'Сохраните. Станция сама подключится к хабу, а до этого она показана здесь как «не в сети».'],
    },
  },
  bravia: {
    steps: {
      en: ['On the TV open Settings, Network & Internet, Local network setup, IP control, and set Authentication to “Normal and Pre-Shared Key”.', 'Set a pre-shared key of 16 to 20 characters there and type the same key here.', 'In Settings, Network & Internet, Remote device settings switch on “Control remotely”.', 'So that changes show at once and the TV can be reached while it is off, switch on “Simple IP control” and “Remote start” as well.'],
      ru: ['На телевизоре откройте «Настройки» → «Сеть и Интернет» → «Настройка локальной сети» → «Управление по IP» и выберите в пункте «Аутентификация» обычный и общий ключ (Normal and Pre-Shared Key).', 'Там же задайте общий ключ (Pre-Shared Key) длиной 16–20 символов и введите его здесь.', 'В разделе «Сеть и Интернет» → «Настройки удалённых устройств» включите удалённое управление (Control remotely).', 'Чтобы изменения были видны сразу, а выключенный телевизор можно было включить отсюда, включите ещё Simple IP control и Remote start.'],
    },
  },
  webos: {
    steps: {
      en: ['Switch the TV on. It has to be in the same network as the hub.', 'Choose the TV that was found, or type its IP address, and press “Connect”.', 'Within 18 seconds accept the request on the TV screen with the remote control.'],
      ru: ['Включите телевизор. Он должен быть в одной сети с хабом.', 'Выберите найденный телевизор или введите его IP-адрес и нажмите «Подключить».', 'В течение 18 секунд подтвердите запрос на экране телевизора с пульта.'],
    },
  },
  heos: {
    steps: {
      en: ['Set up the speakers or the receiver in the HEOS app first.', 'Choose the device that was found, or type the IP address of any one of them: all the others come along.'],
      ru: ['Сначала настройте колонки или ресивер в приложении HEOS.', 'Выберите найденное устройство или введите IP-адрес любого из них: остальные добавятся вместе с ним.'],
    },
  },
  musiccast: {
    steps: {
      en: ['Bring the device into the home network with the MusicCast app first.', 'Choose the device that was found, or type its IP address.'],
      ru: ['Сначала подключите устройство к домашней сети в приложении MusicCast.', 'Выберите найденное устройство или введите его IP-адрес.'],
    },
  },
  roku: {
    steps: {
      en: ['Switch the Roku on and choose it from the list, or type its IP address.', 'Domochek shows whether it is on, which app is open and whether it plays. Roku does not let other systems control its devices.'],
      ru: ['Включите Roku и выберите его в списке или введите его IP-адрес.', 'Domochek покажет, включён ли он, какое приложение открыто и идёт ли воспроизведение. Управлять своими устройствами из других систем Roku не разрешает.'],
    },
  },
  upnp: {
    steps: {
      en: ['Switch the TV or speaker on. If its settings have DLNA, UPnP or “control by mobile devices”, switch that on too.', 'Choose the device that was found, or type its IP address.'],
      ru: ['Включите телевизор или колонку. Если в настройках есть DLNA, UPnP или «управление с мобильных устройств», включите и это.', 'Выберите найденное устройство или введите его IP-адрес.'],
    },
  },
  echonet: {
    steps: {
      en: ['In the appliance\'s own app or on its remote, allow control over the home network; it is often called “ECHONET Lite”.', 'Choose the appliance from those that were found, or type its IP address: your router shows it.'],
      ru: ['В приложении прибора или на его пульте разрешите управление по домашней сети; обычно этот пункт называется «ECHONET Lite».', 'Выберите прибор среди найденных или введите его IP-адрес: он виден в настройках роутера.'],
    },
  },
  gree: {
    steps: {
      en: ['Connect the air conditioner to your Wi-Fi in the Gree+ app.', 'Choose it from those that were found, or type its IP address: your router shows it.'],
      ru: ['Подключите кондиционер к домашнему Wi-Fi в приложении Gree+.', 'Выберите его среди найденных или введите его IP-адрес: он виден в настройках роутера.'],
    },
  },
  airzone: {
    steps: {
      en: ['Connect the Airzone Webserver or Aidoo Pro to your home network in its own app.', 'Choose it from those that were found, or type its IP address: your router shows it.'],
      ru: ['Подключите Airzone Webserver или Aidoo Pro к домашней сети в его приложении.', 'Выберите его среди найденных или введите его IP-адрес: он виден в настройках роутера.'],
    },
  },
  ecowitt: {
    steps: {
      en: ['Connect the weather station or its gateway to your Wi-Fi in its own app.', 'Choose it from those that were found, or type its IP address: your router shows it.'],
      ru: ['Подключите метеостанцию или её шлюз к домашнему Wi-Fi в её приложении.', 'Выберите её среди найденных или введите её IP-адрес: он виден в настройках роутера.'],
    },
  },
  netatmo: {
    url: 'https://dev.netatmo.com/apps',
    steps: {
      en: ['Sign in at dev.netatmo.com with your Netatmo account and create an app.', 'Copy the return address shown here into the app\'s redirect address there, then copy its Client ID and Client Secret here.', 'Press Connect and allow access on Netatmo\'s page.'],
      ru: ['Войдите на dev.netatmo.com со своей учётной записью Netatmo и создайте приложение.', 'Скопируйте показанный здесь адрес возврата в поле адреса перенаправления (redirect) на той странице, а Client ID и Client Secret оттуда — сюда.', 'Нажмите «Подключить» и разрешите доступ на странице Netatmo.'],
    },
  },
  sensibo: {
    url: 'https://home.sensibo.com/me/api',
    steps: {
      en: ['Open the page and sign in with your Sensibo account.', 'Create an API key and copy it here.'],
      ru: ['Откройте страницу и войдите со своей учётной записью Sensibo.', 'Создайте ключ API и скопируйте его сюда.'],
    },
  },
  tado: {
    steps: {
      en: ['Press Connect: tado\'s page opens.', 'Sign in there with your tado° account and confirm the code.', 'This is for devices up to V3+; tado° X joins the hub over Matter.'],
      ru: ['Нажмите «Подключить»: откроется страница tado.', 'Войдите там со своей учётной записью tado° и подтвердите код.', 'Подходит для устройств до V3+ включительно; tado° X подключается к хабу по Matter.'],
    },
  },
  daikin: {
    url: 'https://developer.cloud.daikineurope.com',
    steps: {
      en: ['Sign in at the Daikin developer portal with your Onecta account and create an app.', 'Copy the return address shown here into the app\'s redirect address there, then copy its Client ID and Client Secret here.', 'The address has to begin with https:// and must not be “localhost”. If yours begins with http://, change that in both places.', 'Press Connect and allow access. If the last page does not open, copy its address from the browser and paste it here.'],
      ru: ['Войдите на портал разработчиков Daikin со своей учётной записью Onecta и создайте приложение.', 'Скопируйте показанный здесь адрес возврата в поле адреса перенаправления (redirect) на той странице, а Client ID и Client Secret оттуда — сюда.', 'Адрес должен начинаться с https:// и не может быть «localhost». Если ваш начинается с http://, исправьте это в обоих местах.', 'Нажмите «Подключить» и разрешите доступ. Если последняя страница не откроется, скопируйте её адрес из браузера и вставьте сюда.'],
    },
  },
  lifx: {
    steps: {
      en: ['Connect the lamp to your Wi-Fi in the LIFX app.', 'Choose it from the lamps that were found, or type its IP address: your router shows it.'],
      ru: ['Подключите лампу к домашнему Wi-Fi в приложении LIFX.', 'Выберите её среди найденных или введите её IP-адрес: он виден в настройках роутера.'],
    },
  },
  yeelight: {
    steps: {
      en: ['Connect the lamp to your Wi-Fi in the Yeelight app.', 'Open the lamp\'s settings in the app and switch on “LAN Control”.', 'Choose the lamp from those that were found, or type its IP address.'],
      ru: ['Подключите лампу к домашнему Wi-Fi в приложении Yeelight.', 'Откройте в приложении настройки лампы и включите «LAN Control».', 'Выберите лампу среди найденных или введите её IP-адрес.'],
    },
  },
  nanoleaf: {
    steps: {
      en: ['Hold the on/off button of the panels for 5 to 7 seconds until the light flashes.', 'If there is no button (Skylight, Essentials), open the device\'s settings in the Nanoleaf app and press “Connect to API”.', 'Press Connect here within 30 seconds.'],
      ru: ['Удерживайте кнопку включения на панелях 5–7 секунд, пока не замигает индикатор.', 'Если кнопки нет (Skylight, Essentials), откройте настройки устройства в приложении Nanoleaf и нажмите «Connect to API».', 'В течение 30 секунд нажмите здесь «Подключить».'],
    },
  },
  govee: {
    steps: {
      en: ['Open the lamp\'s settings in the Govee Home app and switch on “LAN Control”. If there is no such switch, this model cannot do it.', 'Choose the lamp from those that were found, or type its IP address.'],
      ru: ['Откройте настройки лампы в приложении Govee Home и включите «LAN Control». Если такого переключателя нет, эта модель так не умеет.', 'Выберите лампу среди найденных или введите её IP-адрес.'],
    },
  },
  sonoff: {
    steps: {
      en: ['Hold the button on the device for 5 seconds; if it was used with the eWeLink app before, do it twice. It then leaves the app and works in DIY mode.', 'Join the Wi-Fi network “ITEAD-…” with your phone, the password is 12345678.', 'Open http://10.10.7.1/ in the browser and enter the name and password of your home Wi-Fi.', 'Go back to your home Wi-Fi and choose the device from those that were found, or type its IP address.'],
      ru: ['Удерживайте кнопку на устройстве 5 секунд; если оно уже работало с приложением eWeLink, сделайте это дважды. После этого устройство пропадёт из приложения и перейдёт в режим DIY.', 'Подключите телефон к сети Wi-Fi «ITEAD-…», пароль 12345678.', 'Откройте в браузере http://10.10.7.1/ и введите название и пароль домашнего Wi-Fi.', 'Вернитесь в домашний Wi-Fi и выберите устройство среди найденных или введите его IP-адрес.'],
    },
  },
  nuki: {
    steps: {
      en: ['You need a Nuki Bridge. Type its IP address: your router shows it.', 'Leave the token empty, press Connect and then, within 20 seconds, the button on the bridge.', 'Or switch on the HTTP API of the bridge in the Nuki app and copy the token from there.'],
      ru: ['Нужен Nuki Bridge. Введите его IP-адрес: он виден в настройках роутера.', 'Оставьте токен пустым, нажмите «Подключить» и в течение 20 секунд нажмите кнопку на мосте.', 'Или включите HTTP API моста в приложении Nuki и скопируйте токен оттуда.'],
    },
  },
  tedee: {
    steps: {
      en: ['You need a tedee Bridge. In the tedee app open Bridge > Settings > API.', 'Switch the API on.', 'Copy the IP address and the token from the same screen.'],
      ru: ['Нужен tedee Bridge. Откройте в приложении tedee: Bridge > Settings > API.', 'Включите API.', 'Скопируйте с этого же экрана IP-адрес и токен.'],
    },
  },
  somfy: {
    steps: {
      en: ['In the TaHoma app open the parameters of your installation and tap the PIN of the box (like 2001-1234-5678) seven times.', 'In the Developer Mode menu that appears, create a token and copy it at once: it is shown only one time.', 'Choose the box from those that were found, or type its IP address, and paste the token.'],
      ru: ['В приложении TaHoma откройте параметры установки и семь раз нажмите на PIN-код блока (вида 2001-1234-5678).', 'В появившемся меню «Developer Mode» создайте токен и сразу скопируйте его: он показывается только один раз.', 'Выберите блок среди найденных или введите его IP-адрес и вставьте токен.'],
    },
  },
  protect: {
    steps: {
      en: ['Open the page of your UniFi console in a browser and sign in as its administrator.', 'Go to Settings → Control Plane → Integrations and create an API key. Copy it at once and keep it like a password: it opens everything in Protect.', 'Enter the address of the console, for example 192.168.1.1, and the key here.'],
      ru: ['Откройте в браузере страницу вашей консоли UniFi и войдите как администратор.', 'Зайдите в Settings → Control Plane → Integrations и создайте ключ API. Сразу скопируйте его и храните как пароль: он открывает всё, что есть в Protect.', 'Введите здесь адрес консоли, например 192.168.1.1, и этот ключ.'],
    },
  },
  camera: {
    steps: {
      en: ['Reolink: in the camera\'s settings open Network → Advanced and switch on the HTTPS and RTSP ports, and ONVIF if it is there. Then enter the address, user and password of the camera.', 'Tapo: in the app open the camera → Device Settings → Advanced Settings → Camera Account and create a user and password. They are not those of your Tapo login.', 'DoorBird: in the app give a user the “watch always” and “API operator” permissions. Then enter the address of the DoorBird and this user.', 'Dahua, Amcrest, Hikvision: enter the address of the camera and the user and password of its web page.'],
      ru: ['Reolink: в настройках камеры откройте «Сеть» → «Дополнительно» и включите порты HTTPS и RTSP, а также ONVIF, если он там есть. Затем введите адрес, имя и пароль камеры.', 'Tapo: в приложении откройте камеру → «Настройки устройства» → «Расширенные настройки» → «Аккаунт камеры» и придумайте имя и пароль. Это не те, с которыми вы входите в Tapo.', 'DoorBird: в приложении дайте пользователю права «watch always» и «API operator». Затем введите адрес DoorBird и этого пользователя.', 'Dahua, Amcrest, Hikvision: введите адрес камеры, а также имя и пароль от её веб-страницы.'],
    },
  },
  bluetooth: {
    steps: {
      en: ['Bring the sensor within a few metres of the hub and start the search: most sensors show up by themselves within a minute.', 'Aranet: in the Aranet app, turn on “Smart Home integrations” in the sensor\'s settings, otherwise it does not share its readings.', 'Victron: open the device in the VictronConnect app, turn on Instant Readout and copy the encryption key shown there: 32 characters.', 'An encrypted BTHome sensor asks for its bind key: copy it from the app the sensor was set up with.'],
      ru: ['Поднесите датчик к хабу на расстояние нескольких метров и начните поиск: большинство датчиков найдутся сами в течение минуты.', 'Aranet: в приложении Aranet включите в настройках датчика «Smart Home integrations», иначе он не передаёт показания.', 'Victron: откройте прибор в приложении VictronConnect, включите Instant Readout и скопируйте показанный там ключ шифрования: 32 знака.', 'Зашифрованный датчик BTHome попросит ключ: скопируйте его из приложения, в котором вы настраивали датчик.'],
    },
  },
  ecoflow: {
    url: 'https://developer-eu.ecoflow.com/',
    steps: {
      en: ['Open the page, sign in with your EcoFlow account and press “Become a Developer”. EcoFlow answers by email, that may take some days.', 'Then open “Security” there and create an AccessKey and a SecretKey.', 'Copy both here. The region is eu for Europe and us for America; if one refuses, try the other.'],
      ru: ['Откройте страницу, войдите со своей учётной записью EcoFlow и нажмите «Become a Developer». EcoFlow ответит письмом, это может занять несколько дней.', 'Затем откройте там «Security» и создайте AccessKey и SecretKey.', 'Скопируйте оба ключа сюда. Регион: eu для Европы, us для Америки; если один не подходит, попробуйте другой.'],
    },
  },
  foxcloud: {
    url: 'https://www.foxesscloud.com',
    steps: {
      en: ['Open the page and sign in with the account of your FoxCloud app.', 'Open your profile, then “API Management”, and generate a key.', 'Copy the key here. The region is us only if you sign in at portal.foxesscloud.us, otherwise eu.'],
      ru: ['Откройте страницу и войдите с учётной записью приложения FoxCloud.', 'Откройте свой профиль, затем «API Management», и создайте ключ.', 'Скопируйте ключ сюда. Регион us нужен, только если вы входите на portal.foxesscloud.us, в остальных случаях eu.'],
    },
  },
  teslafleet: {
    url: 'https://developer.tesla.com',
    steps: {
      en: ['Make two key files on a computer: openssl ecparam -name prime256v1 -genkey -noout -out private-key.pem, then openssl ec -in private-key.pem -pubout -out public-key.pem. Keep the first one to yourself.', 'Put the second one on a website of your own, so that it opens at https://YOUR-SITE/.well-known/appspecific/com.tesla.3p.public-key.pem, and leave it there. The hub itself need not be reachable from the internet.', 'Open the page, create an app with the energy scopes, and enter https://YOUR-SITE as its origin and https://YOUR-SITE/ as its redirect address. Under “Billing” add a card and set a limit: without them Tesla answers nothing.', 'Copy the Client ID and Client Secret here and press Connect. After you agree, your own site opens: copy its whole address from the browser and paste it here.'],
      ru: ['Создайте на компьютере два файла ключей: openssl ecparam -name prime256v1 -genkey -noout -out private-key.pem, затем openssl ec -in private-key.pem -pubout -out public-key.pem. Первый никому не показывайте.', 'Второй положите на свой сайт так, чтобы он открывался по адресу https://ВАШ-САЙТ/.well-known/appspecific/com.tesla.3p.public-key.pem, и не удаляйте его. Самому хабу быть доступным из интернета не нужно.', 'Откройте страницу, создайте приложение с разрешениями для энергии (energy) и укажите https://ВАШ-САЙТ как origin, а https://ВАШ-САЙТ/ как адрес перенаправления (redirect). В разделе «Billing» добавьте карту и задайте лимит: без них Tesla не отвечает.', 'Скопируйте Client ID и Client Secret сюда и нажмите «Подключить». Когда вы дадите согласие, откроется ваш сайт: скопируйте весь его адрес из браузера и вставьте сюда.'],
    },
  },
  tibber: {
    url: 'https://developer.tibber.com/settings/access-token',
    steps: {
      en: ['Open the page and sign in with your Tibber account.', 'Tick “user” and everything that begins with “home”, create an access token and copy it here.', 'Live readings need a Pulse or a Watty; without one you see the price.'],
      ru: ['Откройте страницу и войдите со своей учётной записью Tibber.', 'Отметьте «user» и всё, что начинается с «home», создайте токен доступа и скопируйте его сюда.', 'Для показаний в реальном времени нужен Pulse или Watty; без них видна только цена.'],
    },
  },
  easee: {
    steps: {
      en: ['Type the phone number with the country code, or the email, and the password of your Easee app.', 'Without the internet: the charger can call the hub itself over OCPP. For that choose OCPP instead of Easee.'],
      ru: ['Введите номер телефона с кодом страны или почту и пароль от приложения Easee.', 'Без интернета: зарядная станция может сама подключаться к хабу по OCPP. Для этого вместо Easee выберите OCPP.'],
    },
  },
  solaredge: {
    url: 'https://monitoring.solaredge.com',
    steps: {
      en: ['Open the page and sign in, then open “Admin”, “Site Access”, “Access Control”, “API Access”.', 'Accept the terms, press “Generate key” and save.', 'Copy the key and the site ID here. If there is no “Admin”, ask your installer for the key.'],
      ru: ['Откройте страницу, войдите и откройте «Admin», «Site Access», «Access Control», «API Access».', 'Примите условия, нажмите «Generate key» и сохраните.', 'Скопируйте сюда ключ и ID площадки (Site ID). Если раздела «Admin» нет, попросите ключ у своего установщика.'],
    },
  },
  soliscloud: {
    url: 'https://www.soliscloud.com/#/apiManage',
    steps: {
      en: ['Open the page and sign in. Under “Account”, “Basic Settings”, open “API Management” and switch it on.', 'If it is not there, ask Solis support to open API access for your account.', 'Copy the API ID and the API secret here.'],
      ru: ['Откройте страницу и войдите. В разделе «Account», «Basic Settings» откройте «API Management» и включите доступ.', 'Если такого раздела нет, попросите поддержку Solis открыть доступ к API для вашей учётной записи.', 'Скопируйте сюда API ID и API secret.'],
    },
  },
  growattcloud: {
    url: 'https://server.growatt.com',
    steps: {
      en: ['In the ShinePhone app, open “Me”, press your user name, then “API Token”. It has to be the main account, not a visitor\'s.', 'Or open the page and find “Settings”, “Account Management”, “API Key”.', 'Copy the token here. The region is that of the server you sign in to.'],
      ru: ['В приложении ShinePhone откройте «Me», нажмите на имя пользователя, затем «API Token». Нужна основная учётная запись, а не гостевая.', 'Или откройте страницу и найдите «Settings», «Account Management», «API Key».', 'Скопируйте токен сюда. Регион — тот, на сервере которого ваша учётная запись.'],
    },
  },
  deyecloud: {
    url: 'https://developer.deyecloud.com/app',
    steps: {
      en: ['Open the page, sign in with your DeyeCloud account and create an app.', 'Copy its AppId and AppSecret here.', 'Add the email and password of the same account. The region is that of its data centre: eu, us or india.'],
      ru: ['Откройте страницу, войдите со своей учётной записью DeyeCloud и создайте приложение.', 'Скопируйте сюда его AppId и AppSecret.', 'Введите почту и пароль той же учётной записи. Регион — тот, где находится её центр обработки данных: eu, us или india.'],
    },
  },
  inexogy: {
    steps: {
      en: ['Type the email and the password with which you sign in to the inexogy (Discovergy) portal.'],
      ru: ['Введите почту и пароль, с которыми вы входите на портал inexogy (Discovergy).'],
    },
  },
  viessmann: {
    url: 'https://developer.viessmann-climatesolutions.com',
    steps: {
      en: ['Sign in on the developer page with your ViCare account and open “Your clients” in the dashboard.', 'Add a client: give it any name and enter the return address shown here as its redirect URI.', 'Copy its Client ID here, press Connect and allow access on Viessmann\'s page.'],
      ru: ['Войдите на странице для разработчиков с учётной записью ViCare и откройте в личном кабинете раздел «Your clients».', 'Добавьте клиента: придумайте любое имя, а в поле redirect URI вставьте показанный здесь адрес возврата.', 'Скопируйте сюда его Client ID, нажмите «Подключить» и разрешите доступ на странице Viessmann.'],
    },
  },
  myuplink: {
    url: 'https://dev.myuplink.com/apps',
    steps: {
      en: ['Sign in on the page with your myUplink account and create a new application.', 'Enter the return address shown here as its Callback URL.', 'Copy its Client ID and Client Secret here, press Connect and allow access on the myUplink page.'],
      ru: ['Войдите на странице со своей учётной записью myUplink и создайте новое приложение.', 'В поле Callback URL вставьте показанный здесь адрес возврата.', 'Скопируйте сюда Client ID и Client Secret, нажмите «Подключить» и разрешите доступ на странице myUplink.'],
    },
  },
  danfoss: {
    url: 'https://developer.danfoss.com',
    steps: {
      en: ['Create an account on the page with exactly the same email as in the Danfoss Ally app, capital letters included.', 'Create an application and turn on the Ally API for it.', 'Copy its Consumer Key and Consumer Secret here.'],
      ru: ['Создайте на странице учётную запись точно с той же почтой, что и в приложении Danfoss Ally, вплоть до заглавных букв.', 'Создайте приложение и включите для него Ally API.', 'Скопируйте сюда Consumer Key и Consumer Secret.'],
    },
  },
  daikinone: {
    url: 'https://www.daikinone.com/openapi/documentation/index.html',
    steps: {
      en: ['In the SkyportHome app open SkyportCare, then “home integration”, and get an integration token.', 'To see the “developer” item, switch it on in the app\'s settings on an iPhone; on Android tap the text on the “home integration” page five times.', 'Open “developer”, accept Daikin\'s terms and request an API key.', 'Enter the token, the key and the email of your account here, with the same capital letters as in the app.'],
      ru: ['В приложении SkyportHome откройте SkyportCare, затем «home integration» и получите integration token.', 'Чтобы появился пункт «developer», на iPhone включите его в настройках приложения, а на Android пять раз нажмите на текст страницы «home integration».', 'Откройте «developer», примите условия Daikin и запросите ключ API.', 'Введите здесь токен, ключ и почту своей учётной записи — с теми же заглавными буквами, что и в приложении.'],
    },
  },
  gardena: {
    url: 'https://developer.husqvarnagroup.cloud/applications',
    steps: {
      en: ['Sign in on the page with your GARDENA smart system account and create an application; any redirect URL will do.', 'Press “Connect new API” and add the Authentication API and the GARDENA smart system API.', 'Copy the Application key and the Application secret here.'],
      ru: ['Войдите на странице с учётной записью GARDENA smart system и создайте приложение; адрес в поле Redirect URL может быть любым.', 'Нажмите «Connect new API» и добавьте Authentication API и GARDENA smart system API.', 'Скопируйте сюда Application key и Application secret.'],
    },
  },
  husqvarna: {
    url: 'https://developer.husqvarnagroup.cloud/applications',
    steps: {
      en: ['Sign in on the page with your Automower Connect account and create an application; any redirect URL will do.', 'Press “Connect new API” and add the Authentication API and the Automower Connect API.', 'Copy the Application key and the Application secret here.'],
      ru: ['Войдите на странице с учётной записью Automower Connect и создайте приложение; адрес в поле Redirect URL может быть любым.', 'Нажмите «Connect new API» и добавьте Authentication API и Automower Connect API.', 'Скопируйте сюда Application key и Application secret.'],
    },
  },
  rachio: {
    url: 'https://app.rach.io',
    steps: {
      en: ['Sign in to the Rachio app or its web page and open your profile.', 'Choose “API key”, copy it and enter it here.'],
      ru: ['Войдите в приложение Rachio или на его сайт и откройте свой профиль.', 'Выберите «API key», скопируйте ключ и вставьте его сюда.'],
    },
  },
  hydrawise: {
    url: 'https://app.hydrawise.com',
    steps: {
      en: ['Sign in at app.hydrawise.com and open “Account Details”.', 'Press “Generate API Key” and copy the key here.'],
      ru: ['Войдите на app.hydrawise.com и откройте раздел «Account Details».', 'Нажмите «Generate API Key» и скопируйте ключ сюда.'],
    },
  },
  opensprinkler: {
    steps: {
      en: ['Look up the IP address of the controller in its app or in your router.', 'Enter it here with the password of the controller, the one you use in its app.'],
      ru: ['Посмотрите IP-адрес контроллера в его приложении или в настройках роутера.', 'Введите его здесь вместе с паролем контроллера — тем же, что и в его приложении.'],
    },
  },
  ttlock: {
    url: 'https://euopen.ttlock.com',
    steps: {
      en: ['In the TTLock app switch on “Remote unlock” in the settings of the lock. The lock needs a TTLock gateway near it or a Wi-Fi of its own.', 'Open the page below, register as a developer and create an application. The free plan has 30,000 requests a month.', 'When the application is approved, copy its Client ID and Client Secret here.', 'Enter the name and the password of the TTLock app: of the account to which the lock was added, not of the developer page.'],
      ru: ['В приложении TTLock включите в настройках замка «Удалённое открытие». Рядом с замком нужен шлюз TTLock, если у замка нет своего Wi-Fi.', 'Откройте страницу ниже, зарегистрируйтесь как разработчик и создайте приложение. Бесплатно даётся 30 000 запросов в месяц.', 'Когда приложение одобрят, скопируйте сюда его Client ID и Client Secret.', 'Введите имя и пароль от приложения TTLock: от того аккаунта, к которому привязан замок, а не от страницы разработчика.'],
    },
  },
  nest: {
    url: 'https://console.nest.google.com/device-access',
    steps: {
      en: ['In Google Cloud (console.cloud.google.com) create a project, switch on the “Smart Device Management API” and create an OAuth client of the type “Web application” with the return address https://www.google.com. Then publish the consent screen: otherwise the access ends after 7 days.', 'Open the page below. Google asks 5 US dollars for it, once and without a refund. Create a project there with the Client ID from the first step, and copy the Project ID, the Client ID and the Client Secret here.', 'Only for cameras and doorbells: create a Pub/Sub topic in Google Cloud, let sdm-publisher@googlegroups.com publish to it, enter it in the project on the page below, add a pull subscription and copy its whole name here.', 'Press “Connect” and allow access. If Google warns about an unverified app, choose “Advanced” and go on. At the end the Google start page opens: copy its whole address and paste it here.'],
      ru: ['В Google Cloud (console.cloud.google.com) создайте проект, включите «Smart Device Management API» и создайте клиент OAuth типа «Web application» с адресом возврата https://www.google.com. Затем опубликуйте экран согласия (consent screen), иначе доступ закончится через 7 дней.', 'Откройте страницу ниже. Google берёт за неё 5 долларов США, один раз и без возврата. Создайте там проект с Client ID из первого шага и скопируйте сюда Project ID, Client ID и Client Secret.', 'Только для камер и звонков: создайте в Google Cloud тему Pub/Sub, разрешите sdm-publisher@googlegroups.com публиковать в неё, укажите её в проекте на странице ниже, добавьте подписку типа pull и скопируйте сюда её полное имя.', 'Нажмите «Подключить» и разрешите доступ. Если Google предупредит о непроверенном приложении, выберите «Дополнительные настройки» и продолжите. В конце откроется главная страница Google: скопируйте её полный адрес и вставьте сюда.'],
    },
  },
  anova: {
    url: 'https://developer.anovaculinary.com',
    steps: {
      en: ['Install the Anova Oven app, also if you only have a Precision Cooker, and sign in with your Anova account.', 'In the app open More → Developer → Personal Access Tokens and create a token.', 'Copy the token, which begins with “anova-”, and paste it here.', 'To start cooking, choose the temperature and the time first, then press start. Before you start an oven from afar, make sure that nothing was left in it.'],
      ru: ['Установите приложение Anova Oven, даже если у вас только су-вид Precision Cooker, и войдите в свой аккаунт Anova.', 'В приложении откройте More → Developer → Personal Access Tokens и создайте токен.', 'Скопируйте токен, он начинается с «anova-», и вставьте его сюда.', 'Чтобы начать готовить, сначала выберите температуру и время, затем нажмите «Старт». Прежде чем включать духовку издалека, убедитесь, что в ней ничего не забыто.'],
    },
  },
  aqara: {
    url: 'https://developer.aqara.com/',
    steps: {
      en: ['Open the page below, register and create a project under Console → Project Management. Aqara looks at every project first: wait until it is “approved”.', 'Open Key Management of the project and copy the App ID, the Key ID and the App Key here.', 'Enter the region and the e-mail or phone number of your account in the Aqara app and press “Connect”.', 'Aqara sends you a code by e-mail or SMS. Type it into the field here within 10 minutes; the page itself need not be opened.'],
      ru: ['Откройте страницу ниже, зарегистрируйтесь и создайте проект в разделе Console → Project Management. Aqara сначала проверяет каждый проект: дождитесь состояния «approved».', 'Откройте у проекта Key Management и скопируйте сюда App ID, Key ID и App Key.', 'Укажите регион и почту или телефон своего аккаунта в приложении Aqara и нажмите «Подключить».', 'Aqara пришлёт вам код по почте или в SMS. Введите его здесь в поле в течение 10 минут; саму страницу открывать не нужно.'],
    },
  },
  imou: {
    url: 'https://open.imoulife.com',
    steps: {
      en: ['Open the page below and sign in with the account of your Imou Life app.', 'In the console open My Apps, create an application and copy its App ID and App Secret here.', 'Under Basic Information → My Information look at the data centre and enter the region here: Europe, America or Asia.', 'For live video also add the camera from the home network: this way brings alarms, single pictures, sensors and locks.'],
      ru: ['Откройте страницу ниже и войдите с аккаунтом приложения Imou Life.', 'В консоли откройте My Apps, создайте приложение и скопируйте сюда его App ID и App Secret.', 'В разделе Basic Information → My Information посмотрите дата-центр и укажите здесь регион: Europe, America или Asia.', 'Для живого видео добавьте камеру ещё и из домашней сети: этот способ даёт тревоги, отдельные снимки, датчики и замки.'],
    },
  },
  nukiweb: {
    url: 'https://web.nuki.io',
    steps: {
      en: ['This is for locks with their own Wi-Fi and no Nuki Bridge. The lock has to be visible in your Nuki Web account.', 'Open the page below, sign in, go to Menu → API, accept the terms and activate the Nuki Web API.', 'Create an API token that may see and operate the devices, and copy it here.', 'The token has no end date, but it stops working when you change your Nuki Web password.'],
      ru: ['Это для замков со своим Wi-Fi, без Nuki Bridge. Замок должен быть виден в вашем аккаунте Nuki Web.', 'Откройте страницу ниже, войдите, перейдите в «Меню» → «API», примите условия и включите Nuki Web API.', 'Создайте токен API с правом видеть устройства и управлять ими и скопируйте его сюда.', 'Срока у токена нет, но он перестанет работать, если вы смените пароль Nuki Web.'],
    },
  },
  ezviz: {
    url: 'https://ieuopen.ezviz.com',
    steps: {
      en: ['Open the page below. It is the one for Europe; for America use iusopen.ezviz.com, for Asia isgpopen.ezviz.com.', 'Sign in with the account your cameras are in, create an application in the console and copy its AppKey and Secret here.', 'If a camera encrypts its pictures, switch that off in the EZVIZ app, in the settings of the camera: the hub cannot show encrypted ones.', 'Mind the price: the free plan covers 10 devices and ends after 120 days. If the camera has “LAN Live View”, add it from the home network instead, that is free.'],
      ru: ['Откройте страницу ниже. Она для Европы; для Америки — iusopen.ezviz.com, для Азии — isgpopen.ezviz.com.', 'Войдите с аккаунтом, в котором ваши камеры, создайте в консоли приложение и скопируйте сюда его AppKey и Secret.', 'Если камера шифрует изображение, отключите шифрование в приложении EZVIZ, в настройках камеры: зашифрованное хаб показать не может.', 'Обратите внимание на цену: бесплатный тариф рассчитан на 10 устройств и заканчивается через 120 дней. Если у камеры есть «LAN Live View», лучше добавьте её из домашней сети, это бесплатно.'],
    },
  },
  huawei: {
    steps: {
      en: ['Ask your installer to open the communication settings of the inverter with the installer account and to switch on Modbus TCP without restrictions.', 'Copy the IP address of the inverter or its SDongle from your router and enter it here.', 'Leave the unit number empty; enter it only if somebody changed it in the Modbus settings.'],
      ru: ['Попросите установщика войти в настройки связи инвертора под учётной записью установщика и включить Modbus TCP без ограничений.', 'Найдите IP-адрес инвертора или его модуля SDongle в роутере и введите его здесь.', 'Поле с номером устройства оставьте пустым; заполните его, только если номер меняли в настройках Modbus.'],
    },
  },
  sungrow: {
    steps: {
      en: ['Connect the network socket of the inverter to your router, or use its WiNet-S module with the latest firmware.', 'Copy the IP address of the inverter from your router and enter it here.', 'Leave the unit number empty; enter it only if somebody changed it in the Modbus settings.'],
      ru: ['Подключите сетевой разъём инвертора к роутеру или используйте модуль WiNet-S с последней прошивкой.', 'Найдите IP-адрес инвертора в роутере и введите его здесь.', 'Поле с номером устройства оставьте пустым; заполните его, только если номер меняли в настройках Modbus.'],
    },
  },
  growatt: {
    steps: {
      en: ['Connect the RS485 socket of the inverter to a gateway from RS485 to Modbus TCP, or have an electrician do it (9600 baud, unit number 1). Some of its own network modules speak Modbus TCP, too.', 'Copy the IP address of the gateway or module from your router and enter it here.', 'Leave the unit number empty; enter it only if somebody changed it in the Modbus settings.'],
      ru: ['Подключите разъём RS485 инвертора к шлюзу RS485 — Modbus TCP или попросите об этом электрика (9600 бод, номер устройства 1). Некоторые сетевые модули самого производителя тоже умеют Modbus TCP.', 'Найдите IP-адрес шлюза или модуля в роутере и введите его здесь.', 'Поле с номером устройства оставьте пустым; заполните его, только если номер меняли в настройках Modbus.'],
    },
  },
  goodwe: {
    steps: {
      en: ['Use the LAN module of the inverter if it speaks Modbus TCP, or a gateway from RS485 to Modbus TCP (9600 baud, unit number 247).', 'Copy the IP address of the module or gateway from your router and enter it here.', 'Leave the unit number empty; enter it only if somebody changed it in the Modbus settings.'],
      ru: ['Используйте модуль LAN инвертора, если он умеет Modbus TCP, или шлюз RS485 — Modbus TCP (9600 бод, номер устройства 247).', 'Найдите IP-адрес модуля или шлюза в роутере и введите его здесь.', 'Поле с номером устройства оставьте пустым; заполните его, только если номер меняли в настройках Modbus.'],
    },
  },
  solis: {
    steps: {
      en: ['Connect the RS485 socket of the inverter to a gateway from RS485 to Modbus TCP, or have an electrician do it (9600 baud, unit number 1). Some of its own network modules speak Modbus TCP, too.', 'Copy the IP address of the gateway or module from your router and enter it here.', 'Leave the unit number empty; enter it only if somebody changed it in the Modbus settings.'],
      ru: ['Подключите разъём RS485 инвертора к шлюзу RS485 — Modbus TCP или попросите об этом электрика (9600 бод, номер устройства 1). Некоторые сетевые модули самого производителя тоже умеют Modbus TCP.', 'Найдите IP-адрес шлюза или модуля в роутере и введите его здесь.', 'Поле с номером устройства оставьте пустым; заполните его, только если номер меняли в настройках Modbus.'],
    },
  },
  deye: {
    steps: {
      en: ['Connect the RS485 (Modbus) socket of the inverter to a gateway from RS485 to Modbus TCP, or have an electrician do it (9600 baud, unit number 1). The logger that came with the inverter mostly speaks another language.', 'Copy the IP address of the gateway from your router and enter it here.', 'Leave the unit number empty; enter it only if somebody changed it in the Modbus settings.'],
      ru: ['Подключите разъём RS485 (Modbus) инвертора к шлюзу RS485 — Modbus TCP или попросите об этом электрика (9600 бод, номер устройства 1). Штатный логгер обычно говорит на другом языке.', 'Найдите IP-адрес шлюза в роутере и введите его здесь.', 'Поле с номером устройства оставьте пустым; заполните его, только если номер меняли в настройках Modbus.'],
    },
  },
  sigenergy: {
    steps: {
      en: ['Ask your installer to switch on Modbus TCP. The mySigen app for owners does not have this setting.', 'Copy the IP address of the system from your router and enter it here.', 'Leave the unit number empty; enter it only if somebody changed it in the Modbus settings.'],
      ru: ['Попросите установщика включить Modbus TCP. В приложении mySigen для владельцев этой настройки нет.', 'Найдите IP-адрес системы в роутере и введите его здесь.', 'Поле с номером устройства оставьте пустым; заполните его, только если номер меняли в настройках Modbus.'],
    },
  },
  foxess: {
    steps: {
      en: ['Connect the LAN socket of the inverter to your router (H1), or its RS485 socket to a gateway from RS485 to Modbus TCP (unit number 247).', 'Copy the IP address of the inverter or gateway from your router and enter it here.', 'Leave the unit number empty; enter it only if somebody changed it in the Modbus settings.'],
      ru: ['Подключите разъём LAN инвертора к роутеру (H1) или разъём RS485 к шлюзу RS485 — Modbus TCP (номер устройства 247).', 'Найдите IP-адрес инвертора или шлюза в роутере и введите его здесь.', 'Поле с номером устройства оставьте пустым; заполните его, только если номер меняли в настройках Modbus.'],
    },
  },
  sma: {
    steps: {
      en: ['Open the page of the inverter in the browser as installer, find the Modbus settings and switch on the TCP server.', 'Copy the IP address of the inverter from your router and enter it here.', 'Leave the unit number empty; enter it only if somebody changed it in the Modbus settings.'],
      ru: ['Откройте страницу инвертора в браузере как установщик, найдите настройки Modbus и включите сервер TCP.', 'Найдите IP-адрес инвертора в роутере и введите его здесь.', 'Поле с номером устройства оставьте пустым; заполните его, только если номер меняли в настройках Modbus.'],
    },
  },
  eastron: {
    steps: {
      en: ['Connect the meter to a gateway from RS485 to Modbus TCP, or have an electrician do it.', 'Copy the IP address of the gateway from your router and enter it here.', 'If the meter shows an address other than 1 in its settings, enter it as the unit number.'],
      ru: ['Подключите счётчик к шлюзу RS485 — Modbus TCP или попросите об этом электрика.', 'Найдите IP-адрес шлюза в роутере и введите его здесь.', 'Если в настройках счётчика указан адрес не 1, введите его как номер устройства.'],
    },
  },
  anker: {
    steps: {
      en: ['In the Anker app open the device and its settings, then Three-Party Control Settings (for the charger: Integrations), and switch on Modbus TCP.', 'Copy the IP address that the app shows there and enter it here.'],
      ru: ['В приложении Anker откройте прибор и его настройки, затем Three-Party Control Settings (у зарядной станции — Integrations) и включите Modbus TCP.', 'Скопируйте IP-адрес, который там показан, и введите его здесь.'],
    },
  },
  stiebel: {
    steps: {
      en: ['Open the page of the ISG in the browser. If Diagnosis, System, ISG does not list Modbus TCP/IP, ask the Stiebel Eltron service for an update of the gateway.', 'Copy the IP address of the ISG from its Profile tab or from your router and enter it here.'],
      ru: ['Откройте страницу ISG в браузере. Если в разделе Diagnosis, System, ISG нет Modbus TCP/IP, попросите сервис Stiebel Eltron обновить шлюз.', 'Найдите IP-адрес ISG на вкладке Profile или в роутере и введите его здесь.'],
    },
  },
  lambda: {
    steps: {
      en: ['Connect the control unit of the heat pump to your home network with a cable.', 'Copy its IP address from your router and enter it here. Lambda allows Modbus TCP from the factory; the hub uses port 502.'],
      ru: ['Подключите блок управления теплового насоса кабелем к домашней сети.', 'Найдите его IP-адрес в роутере и введите его здесь. Modbus TCP у Lambda разрешён с завода, хаб использует порт 502.'],
    },
  },
  judo: {
    url: 'https://www.judo.eu/produkte-loesungen/judo-smart-home',
    steps: {
      en: ['Switch on the REST interface in the settings of the appliance itself, on its display.', 'Copy its IP address from your router and enter it here.', 'The user name is admin; from the factory the password is Connectivity. If somebody has changed it, enter the new one.'],
      ru: ['Включите интерфейс REST в настройках самого прибора, на его экране.', 'Найдите его IP-адрес в роутере и введите его здесь.', 'Имя пользователя — admin, пароль с завода — Connectivity. Если его меняли, введите новый.'],
    },
  },
  watercryst: {
    url: 'https://app.watercryst.com/',
    steps: {
      en: ['Sign in at app.watercryst.com, open the appliance and then its REST API tab.', 'Switch the interface on and copy the API key here. Each appliance has a key of its own: connect them one by one.'],
      ru: ['Войдите на app.watercryst.com, откройте прибор, а в нём вкладку REST API.', 'Включите интерфейс и скопируйте сюда ключ API. У каждого прибора свой ключ: подключайте их по одному.'],
    },
  },
  iammeter: {
    steps: {
      en: ['Connect the meter to your Wi-Fi with the IAMMETER app or its own page.', 'Copy the IP address of the meter from your router and enter it here.', 'If it measures all three phases of the house, switch on Net Metering in its settings, so that the phases are set off against each other.'],
      ru: ['Подключите счётчик к Wi-Fi через приложение IAMMETER или его собственную страницу.', 'Найдите IP-адрес счётчика в роутере и введите его здесь.', 'Если он измеряет все три фазы дома, включите в его настройках Net Metering: тогда фазы учитываются вместе.'],
    },
  },
  openwb: {
    steps: {
      en: ['Update the openWB to version 2.1.9 or newer; from 2.3 on the hub sees all charge points, before that only the first.', 'Copy its IP address from your router and enter it here. The user management of the openWB has to be off.'],
      ru: ['Обновите openWB до версии 2.1.9 или новее; начиная с 2.3 хаб видит все точки зарядки, до неё — только первую.', 'Найдите её IP-адрес в роутере и введите его здесь. Управление пользователями в openWB должно быть выключено.'],
    },
  },
  hubitat: {
    steps: {
      en: ['On the hub\'s own page open Apps, press “Add Built-In App” and choose “Maker API”.', 'Allow access in the home network, choose the devices the hub may show and press “Update”.', 'Maker API then shows addresses such as http://192.168.1.20/apps/api/38/devices?access_token=…: copy the number after /apps/api/ and what stands after access_token=.', 'Enter C or F, whichever is chosen in the hub\'s settings: Maker API sends temperatures without the unit.'],
      ru: ['На странице самого хаба откройте Apps, нажмите «Add Built-In App» и выберите «Maker API».', 'Разрешите доступ в домашней сети, отметьте устройства, которые можно показывать, и нажмите «Update».', 'Maker API покажет адреса вида http://192.168.1.20/apps/api/38/devices?access_token=…: скопируйте число после /apps/api/ и то, что стоит после access_token=.', 'Укажите C или F, как выбрано в настройках хаба: Maker API присылает температуру без единиц.'],
    },
  },
  fibaro: {
    steps: {
      en: ['On the Home Center\'s own page open the settings, “Access”, “Users” and add a user for Domochek.', 'Press “Manage Access” beside this user and allow the devices you want to see here.', 'Enter the hub\'s IP address and this user\'s name and local password. HTTPS and HTTP both work.'],
      ru: ['На странице самого Home Center откройте настройки, «Access», «Users» и добавьте пользователя для Domochek.', 'Рядом с ним нажмите «Manage Access» и разрешите устройства, которые хотите видеть здесь.', 'Введите IP-адрес хаба, имя этого пользователя и его локальный пароль. Подходит и HTTPS, и HTTP.'],
    },
  },
  powerview: {
    steps: {
      en: ['Set up the blinds in the PowerView app first.', 'Choose the gateway or hub from those that were found, or type its IP address: your router shows it. There is no password.', 'If there are several gateways of generation 3, connect only the main one: it knows all blinds.'],
      ru: ['Сначала настройте шторы в приложении PowerView.', 'Выберите шлюз или хаб среди найденных или введите его IP-адрес: он виден в настройках роутера. Пароля нет.', 'Если шлюзов третьего поколения несколько, подключите только главный: он знает все шторы.'],
    },
  },
  lutron: {
    steps: {
      en: ['RadioRA 2 and HomeWorks QS: use the integration user name and password that were set in the Lutron software. The list of devices comes by itself.', 'Caséta Pro: in the Lutron app open Settings, Advanced, Integration, switch on Telnet support and have the Integration Report sent to you. User name and password are usually lutron and integration.', 'Caséta Pro: type the devices with the numbers from the report: 5 = Kitchen; 7 = shade Bedroom; 9 = switch Porch.', 'The words are light (may be left out), switch, shade, motor and fan.'],
      ru: ['RadioRA 2 и HomeWorks QS: введите имя и пароль для интеграции, заданные в программе Lutron. Список устройств придёт сам.', 'Caséta Pro: в приложении Lutron откройте Settings, Advanced, Integration, включите Telnet support и отправьте себе Integration Report. Имя и пароль обычно lutron и integration.', 'Caséta Pro: перечислите устройства с номерами из отчёта: 5 = Кухня; 7 = shade Спальня; 9 = switch Крыльцо.', 'Слова для типа: light (можно не писать), switch — выключатель, shade — штора, motor — привод без положения, fan — вентилятор.'],
    },
  },
  velux: {
    steps: {
      en: ['Teach the KLF 200 your windows, blinds and shutters first, as its manual says.', 'Connect it to the router with a network cable.', 'Enter the Wi-Fi password printed on its back. It is not the password of its web page.'],
      ru: ['Сначала научите KLF 200 управлять вашими окнами и шторами, как описано в его инструкции.', 'Подключите его к роутеру сетевым кабелем.', 'Введите пароль Wi-Fi, напечатанный на задней стороне. Это не пароль от его веб-страницы.'],
    },
  },
  knx: {
    steps: {
      en: ['Enter the address of your KNX/IP interface or router. One of its connections has to be free: ETS takes one while it is open.', 'Take the group addresses from ETS and type them, one in a line, as address, type, name: 1/1/1 on Kitchen light. Lines with the same name are one device.', 'If the state has an address of its own, write it second: 1/1/1 1/4/1 on Kitchen light.', 'Types: on, brightness, color, color_temp, move, stop, position, temperature, target_temperature, humidity, illuminance, co2, power, energy, voltage, current, motion, contact, leak, smoke; or the number from ETS, such as 1.001 or 9.001.'],
      ru: ['Введите адрес KNX/IP-интерфейса или роутера. Одно его подключение должно быть свободно: открытая ETS занимает одно.', 'Возьмите групповые адреса из ETS и запишите по одному в строке: адрес, тип, название. Например, 1/1/1 on Свет на кухне. Строки с одинаковым названием — одно устройство.', 'Если у состояния свой адрес, напишите его вторым: 1/1/1 1/4/1 on Свет на кухне.', 'Типы: on — вкл/выкл, brightness — яркость, color и color_temp — цвет, move, stop, position — шторы, temperature, target_temperature, humidity, illuminance, co2, power, energy, voltage, current, motion, contact, leak, smoke; или номер из ETS, например 1.001 или 9.001.'],
    },
  },
  loxone: {
    steps: {
      en: ['In Loxone Config create a separate user for the hub, without two-step verification.', 'Give this user the rights to everything the hub should see and control, and save the program to the Miniserver.', 'Type the Miniserver\'s address in your home network, this user\'s name and password here.'],
      ru: ['В Loxone Config создайте для хаба отдельного пользователя без двухэтапной проверки.', 'Дайте ему права на всё, что хаб должен видеть и чем управлять, и сохраните программу в Miniserver.', 'Введите здесь адрес Miniserver в домашней сети, имя этого пользователя и пароль.'],
    },
  },
  gira: {
    steps: {
      en: ['Check the firmware: the X1 needs 2.4 or newer, the HomeServer and FacilityServer 4.10 or newer.', 'Type the address of the device in your home network, and the name and password of a user of this device.', 'The hub sees the functions that were set up for the Gira app in the Gira Project Assistant.'],
      ru: ['Проверьте прошивку: для X1 нужна версия 2.4 или новее, для HomeServer и FacilityServer 4.10 или новее.', 'Введите адрес устройства в домашней сети, имя и пароль пользователя этого устройства.', 'Хаб увидит функции, которые настроены для приложения Gira в Gira Project Assistant.'],
    },
  },
  homematic: {
    url: 'https://github.com/homematicip/connect-api',
    steps: {
      en: ['Open the page of the Home Control Unit in a browser: https://hcu1-XXXX.local, where XXXX are the last four digits of its SGTIN.', 'On the developer mode page switch the mode on, then switch on the Connect API WebSocket. Once the hub is connected, the mode cannot be switched off again.', 'Generate an activation key there and copy it. It works once and only for a short time.', 'Type the address of the unit and the key here. The PIN is needed only for a door lock that has one.'],
      ru: ['Откройте в браузере страницу Home Control Unit: https://hcu1-XXXX.local, где XXXX — последние четыре цифры её SGTIN.', 'На странице режима разработчика включите этот режим, затем включите WebSocket для Connect API. После подключения хаба выключить режим уже нельзя.', 'Создайте там ключ активации и скопируйте его. Он действует один раз и недолго.', 'Введите здесь адрес устройства и ключ. PIN нужен только для дверного замка, если он там задан.'],
    },
  },
  ccu: {
    steps: {
      en: ['Open the page of the CCU in a browser and find the firewall in its settings (Einstellungen → Systemsteuerung).', 'Allow the hub\'s address to use the XML-RPC interface.', 'Type the address of the CCU here. The name and password of an administrator are needed only if authentication is switched on there (Sicherheit → Authentifizierung).'],
      ru: ['Откройте в браузере страницу CCU и найдите в её настройках брандмауэр (Einstellungen → Systemsteuerung).', 'Разрешите адресу хаба доступ к интерфейсу XML-RPC.', 'Введите здесь адрес CCU. Имя и пароль администратора нужны, только если там включена проверка входа (Sicherheit → Authentifizierung).'],
    },
  },
  awair: {
    steps: {
      en: ['Connect the monitor to your Wi-Fi in the Awair app.', 'In the same app switch on “Local API” for this monitor (look under Awair+, Awair APIs).', 'Choose the monitor that was found, or type its IP address.'],
      ru: ['Подключите монитор к домашнему Wi-Fi в приложении Awair.', 'Там же включите для него «Local API» (ищите в разделе Awair+, пункт Awair APIs).', 'Выберите найденный монитор или введите его IP-адрес.'],
    },
  },
  airthings: {
    url: 'https://consumer-api-doc.airthings.com/dashboard',
    steps: {
      en: ['Open the page, sign in with your Airthings account and create an API client.', 'Copy its Client ID and Client Secret here.', 'Readings come every five minutes: Airthings limits the number of requests.'],
      ru: ['Откройте страницу, войдите со своей учётной записью Airthings и создайте клиент API.', 'Скопируйте сюда его Client ID и Client Secret.', 'Показания обновляются раз в пять минут: Airthings ограничивает число запросов.'],
    },
  },
  davis: {
    steps: {
      en: ['Connect the WeatherLink Live box to your network in the WeatherLink app.', 'Choose the box that was found, or type its IP address: your router shows it.'],
      ru: ['Подключите WeatherLink Live к домашней сети в приложении WeatherLink.', 'Выберите найденное устройство или введите его IP-адрес: он виден в настройках роутера.'],
    },
  },
  ambient: {
    url: 'https://ambientweather.net/account',
    steps: {
      en: ['Open the page and sign in with your Ambient Weather account.', 'Create an API key and an application key there, and copy both here.'],
      ru: ['Откройте страницу и войдите со своей учётной записью Ambient Weather.', 'Создайте там ключ API (API key) и ключ приложения (application key) и скопируйте сюда оба.'],
    },
  },
  intesis: {
    steps: {
      en: ['Connect the Intesis gateway to your home network with the maker\'s own app or tool. It has to speak the WMP protocol.', 'Leave the security of WMP (PIN) switched off: the hub cannot use it.', 'Choose the gateway that was found, or type its IP address.'],
      ru: ['Подключите шлюз Intesis к домашней сети в приложении или программе производителя. Он должен поддерживать протокол WMP.', 'Не включайте защиту WMP (PIN-код): с ней хаб работать не умеет.', 'Выберите найденный шлюз или введите его IP-адрес.'],
    },
  },
  kodi: {
    steps: {
      en: ['In Kodi open Settings, Services, Control and switch on “Allow remote control via HTTP”.', 'Type here the user name and the password that are set there.', 'So that changes show at once, also switch on “Allow remote control from applications on other systems”.', 'Choose the Kodi that was found, or type its IP address. If its port is not 8080, add it: 192.168.1.20:8081.'],
      ru: ['В Kodi откройте «Настройки» → «Службы» → «Управление» и разрешите удалённое управление по HTTP.', 'Введите здесь имя пользователя и пароль, которые заданы там.', 'Чтобы изменения были видны сразу, разрешите там же управление приложениям с других систем.', 'Выберите найденный Kodi или введите его IP-адрес. Если порт не 8080, допишите его: 192.168.1.20:8081.'],
    },
  },
  bluos: {
    steps: {
      en: ['Set the player up in its own app first.', 'Choose the player that was found, or type its IP address.', 'Several players in one box have ports of their own: add the port to the address, for example 192.168.1.20:11010.'],
      ru: ['Сначала настройте проигрыватель в его приложении.', 'Выберите найденное устройство или введите его IP-адрес.', 'Если в одном корпусе несколько проигрывателей, у каждого свой порт: допишите его к адресу, например 192.168.1.20:11010.'],
    },
  },
  beo: {
    steps: {
      en: ['Set the speaker up in the Bang & Olufsen app first.', 'Choose the speaker that was found, or type its IP address.', 'The hub can switch it off but not on: it wakes up when you choose a source.'],
      ru: ['Сначала настройте колонку в приложении Bang & Olufsen.', 'Выберите найденную колонку или введите её IP-адрес.', 'Хаб может её выключить, но не включить: она просыпается, когда вы выбираете источник.'],
    },
  },
  denon: {
    steps: {
      en: ['This is for AV receivers: power, volume and inputs. For streaming speakers and for what plays choose HEOS. A receiver that is connected both ways shows up twice.', 'In the receiver\'s menu open Network and set network control to “Always On”, or it cannot be switched on from here.', 'Choose the receiver that was found, or type its IP address.', 'It allows only one program of this kind at a time: close others that control it over telnet, such as Audyssey MultEQ.'],
      ru: ['Это для AV-ресиверов: питание, громкость и входы. Для сетевых колонок и для того, что сейчас играет, выберите HEOS. Ресивер, подключённый обоими способами, появится дважды.', 'В меню ресивера откройте раздел «Сеть» и включите управление по сети постоянно (Always On), иначе включить его отсюда не получится.', 'Выберите найденный ресивер или введите его IP-адрес.', 'Одновременно он работает только с одной такой программой: закройте другие, которые управляют им по telnet, например Audyssey MultEQ.'],
    },
  },
})
