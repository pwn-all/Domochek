# Что поддерживается

[English](SUPPORTED.md)

По состоянию на 25 декабря 2026 года. В таблицах сказано, как хаб добирается до марки (лучший способ первым) и где это описывает сам производитель. В приложении это знать не нужно: в окне *Добавить устройство* есть поиск по марке, а каждая форма по шагам объясняет, откуда взять ответы.

| Подключение | Что это значит |
|---|---|
| **Домашняя сеть** | Wi-Fi или кабель, напрямую к прибору. Работает без интернета. |
| **Интернет** | Через облако производителя с вашим аккаунтом или ключом. Без интернета или при сбое у производителя эти приборы не отвечают. |
| **Bluetooth** | Датчики, которые сами передают показания, если хаб их слышит. |
| **Matter** | Общий стандарт, работает в домашней сети. Рядом с хабом нужен [небольшой бесплатный сервер](#сервер-matter). Ищите знак на коробке: он есть не у каждой модели марки. |
| **MQTT** | Zigbee и Z-Wave через Zigbee2MQTT или Z-Wave JS UI, а также открытые прошивки. |
| **Home Assistant** | Производитель ничего не публикует для владельцев, или у хаба пока нет своего коннектора. Если прибор знает ваш [Home Assistant](https://www.home-assistant.io/integrations/), хаб возьмёт его оттуда. |
| — | Способа не нашлось. |

**Что проверено.** Коннекторы написаны по документам производителей, а где их нет, по открытым проектам, и проверены на записанных ответах и имитаторах приборов. Matter проверен с настоящим сервером и имитаторами приборов. С живыми приборами и аккаунтами не проверялся ни один: если у вас что-то ведёт себя иначе, пожалуйста, сообщите.

Марка не обещает, что подойдёт каждая модель. Хаб показывает то, что умеет, по его собственным словам, сам прибор.

## Кухня и стирка

Посудомоечные, стиральные и сушильные машины, духовки, плиты, вытяжки, холодильники, кофемашины.

| Марка | Подключение | Где описано | Полезно знать |
|---|---|---|---|
| Bosch, Siemens, Neff, Gaggenau, Thermador, Balay, Constructa, Pitsos, Profilo | Интернет · Matter | [Home Connect API](https://api-docs.home-connect.com/) | Свои бесплатные ключи, 1000 запросов в день. Программа запускается, только если на приборе включён дистанционный запуск. По условиям не действует в России и Беларуси. Новые холодильники и роботы-пылесосы умеют и Matter. |
| Electrolux, AEG, Frigidaire | Интернет | [Electrolux Group API](https://developer.electrolux.one/documentation/reference) | Бесплатный ключ, 5000 запросов в день. |
| Liebherr | Интернет | [SmartDevice Home API](https://home-api.smartdevice.liebherr.com/v3/api-docs/homeapi) | Холодильники и морозильники, бета. Ключ создаётся в приложении Liebherr. |
| Samsung | Интернет | [SmartThings API](https://developer.smartthings.com/docs/api/public) | Всё, что есть в приложении SmartThings. С ноября 2026 года Samsung берёт за доступ через API 4,99 $ в месяц. |
| LG | Интернет | [ThinQ Connect](https://smartsolution.developer.lge.com/en/apiManage/thinq_connect) | Бесплатный личный токен. Подходит и для тепловых насосов «воздух — вода». |
| GE Appliances, GE Profile, Café, Monogram | Интернет | [SmartHQ](https://docs.smarthq.com/) | США. Свои бесплатные ключи. Духовки и плиты производитель почти не открывает. |
| Midea, Comfee, Little Swan | Matter · Home Assistant | — | Новые стиральные и сушильные машины и одна посудомоечная умеют Matter; остальные модели работают в домашней сети через Home Assistant. |
| Haier, Candy, Hoover | Home Assistant | — | Облако hOn закрыто, а открытые проекты для него Haier однажды потребовал удалить. Есть интеграция сообщества. |
| Whirlpool, Maytag, KitchenAid, Brastemp, Consul | Home Assistant | — | Ничего не опубликовано. Home Assistant через закрытое облако видит стиральные и сушильные машины, духовки и холодильники, а к посудомоечным пути не нашлось. |
| Beko, Grundig, Arçelik, Bauknecht | Home Assistant | — | HomeWhiz ничего не публикует; интеграция сообщества работает по Bluetooth или через облако. |
| Hisense, Gorenje, ASKO, ATAG | Home Assistant | — | ConnectLife ничего не публикует, есть интеграция сообщества. Кондиционеры Hisense — в разделе «Климат». |
| V-ZUG | Home Assistant | — | Работает в домашней сети через интеграцию сообщества. |
| De'Longhi, Jura, Nespresso | Home Assistant | — | Ничего не опубликовано; интеграции сообщества по Wi-Fi или Bluetooth. |
| Anova | Интернет | [Anova developer platform](https://developer.anovaculinary.com) | Су-виды и духовки с Wi-Fi, только для личного пользования. Anova не публикует, что духовка сообщает о себе, поэтому хаб не знает точно, включена ли она. |
| Fisher & Paykel, Smeg, Vestel, Weissgauff, Defy, Mabe, Haceb, Thermomix | — | — | Опубликованного способа не нашлось. Умная розетка с измерением мощности (Shelly, Tapo, Tuya) покажет, что машина работает и что она закончила. |

## Роботы-пылесосы

| Марка | Подключение | Где описано | Полезно знать |
|---|---|---|---|
| Roborock, Dreame, Narwal, eufy, iRobot | Matter · Home Assistant | — | Новые модели умеют Matter (Roborock Saros и Qrevo, Dreame X50 и Aqua10, eufy S1 и E35, Narwal Flow, Roomba Combo 10 Max…), остальные — через Home Assistant. |
| Ecovacs | Интернет · Matter | [Ecovacs open platform](https://open.ecovacs.com) | Производитель открывает четыре вещи: список, состояние, уборка, на базу. |
| Tapo robots, SwitchBot robots, DJI | Matter | — |  |
| Xiaomi, Mijia, Roidmi, Viomi | Home Assistant | — | Xiaomi разрешает свой интерфейс только внутри Home Assistant. |

## Климат, воздух и погода

Кондиционеры, тепловые насосы, термостаты, очистители, метеостанции.

| Марка | Подключение | Где описано | Полезно знать |
|---|---|---|---|
| Daikin | Интернет · Домашняя сеть · Home Assistant | [Onecta cloud API](https://developer.cloud.daikineurope.com/) | Европа: Onecta, включая тепловые насосы Altherma, бесплатно, 200 запросов в день. Северная Америка: термостаты Daikin One со [своими ключами](https://www.daikinone.com/openapi/documentation/index.html), показания раз в 3 минуты. Япония: ECHONET Lite в домашней сети. В других странах — через Home Assistant. |
| Panasonic | Matter · Домашняя сеть · Home Assistant | [ECHONET Lite](https://echonet.jp/spec_g/) | Кондиционеры с Matter; в Японии ECHONET Lite. Тепловые насосы Aquarea: с открытым модулем [HeishaMon](https://github.com/heishamon/HeishaMon) и его любительской интеграцией для Home Assistant. |
| Mitsubishi Electric, Hitachi, Toshiba, Sharp, Fujitsu | Домашняя сеть · Home Assistant | [ECHONET Lite](https://echonet.jp/spec_g/) | Модели с ECHONET Lite, обычные для Японии; часто его надо включить в приложении производителя. В других странах, а также для тепловых насосов Ecodan — через Home Assistant. |
| Gree | Домашняя сеть | — | Работает в домашней сети. Gree ничего не публикует: протокол известен из открытых проектов. Те же блоки продают многие другие марки (приложение Gree+). |
| Hisense, TCL, Midea | Matter · Home Assistant | — | Многие кондиционеры и осушители последних лет умеют Matter. |
| Airzone | Домашняя сеть | [Local API](https://developers.airzonecloud.com/docs/local-api/) |  |
| Sensibo | Интернет | [Sensibo API](https://support.sensibo.com/api/) | Управляет любым кондиционером, у которого есть инфракрасный пульт. |
| tado° | Интернет · Matter | [Limits of the API](https://help.tado.com/en/articles/12165739-limitation-for-rest-api-usage) | Без подписки 100 запросов в день, поэтому показания бывают двадцатиминутной давности. У tado° X есть Matter: лучше выбрать его. |
| Netatmo | Интернет | [Netatmo Connect](https://dev.netatmo.com/) | Метеостанция, термостат, головки радиаторов. |
| Google Nest | Matter · Интернет · Home Assistant | [Smart Device Management API](https://developers.google.com/nest/device-access) | Google один раз берёт за доступ 5 долларов США. Термостаты полностью; камеры и звонки только сообщают о движении, людях и звонках. |
| Honeywell Home, Resideo | Matter · Home Assistant | [Resideo developer site](https://developer.honeywellhome.com/) | На сайте производителя больше нельзя зарегистрироваться, а запросы на ключ, по словам владельцев, остаются без ответа. Новые термостаты умеют Matter, а модели с Wi-Fi и HomeKit работают в домашней сети через Home Assistant. |
| Lennox, Carrier, Mill, Warmup | Matter · Home Assistant | — | Новые термостаты и обогреватели умеют Matter. |
| ecobee, Voltas, Blue Star, Lloyd | Home Assistant | — | Для владельцев ничего не опубликовано. |
| Dyson | Matter · Home Assistant | — | Новые очистители и роботы умеют Matter. |
| Ecowitt, Froggit | Домашняя сеть | [TCP protocol](https://oss.ecowitt.net/uploads/20260112/TCP%20API%20Interface%20Communication%20Protocol%20V1.7.0.pdf) | Метеостанции и их шлюзы. |
| Ambient Weather | Интернет | [Ambient Weather API](https://github.com/ambient-weather/api-docs) | Свои бесплатные ключи, показания раз в минуту. |
| Davis Instruments | Домашняя сеть | [WeatherLink Live local API](https://weatherlink.github.io/weatherlink-live-local-api/) | Метеостанции Vantage с устройством WeatherLink Live. |
| Awair | Домашняя сеть | [Awair Local API](https://docs.developer.getawair.com/) | Мониторы качества воздуха в домашней сети. Сначала включите для монитора «Local API» в приложении Awair. |
| IQAir | Home Assistant | — | Бесплатный ключ даёт только данные ближайшего города, и условия не разрешают этого однозначно. Формат данных собственного монитора публично не описан. |
| Intesis (HMS Networks) | Домашняя сеть | [WMP protocol](https://www.hms-networks.com/docs/default-source/products/intesis/other-files/wmp-protocol-specs-v1-9.pdf) | Шлюзы с протоколом WMP, которые подключают к домашней сети кондиционеры многих марок. PIN-код на шлюзе должен быть отключён. |
| Viessmann | Интернет | [Viessmann Climate Solutions API](https://developer.viessmann-climatesolutions.com/) | Котлы, тепловые насосы, термостаты для радиаторов и датчики ViCare. Свой бесплатный ключ, 1450 запросов в день; часть данных производитель может отдавать только на платном тарифе. |
| NIBE | Интернет | [myUplink API](https://api.myuplink.com/swagger/index.html) | Тепловые насосы из приложения myUplink, нужны свои бесплатные ключи. Для изменения настроек может понадобиться подписка myUplink. |
| Stiebel Eltron, Tecalor | Домашняя сеть | [Modbus TCP/IP for the ISG (copy)](https://www.heizungsdiscount24.de/pdf/Stiebel-Eltron-Internet-Service-Gateway-ISG-Connect-Software-Dokumentation.pdf) | Тепловые насосы со шлюзом ISG: температуры, режим, энергия. «Выкл» оставляет горячую воду включённой. |
| Lambda | Домашняя сеть | [Modbus-Protokoll (на немецком)](https://www.lambda-wp.com/fileadmin/userdaten/docs/downloads/regler/1_0_0_Modbusprotokoll_2026.pdf) | Тепловые насосы с контурами отопления и баками горячей воды: температуры, режим, мощность, эффективность. |
| Vaillant | Home Assistant · MQTT | — | Котлы и тепловые насосы. Для владельцев ничего не опубликовано. С адаптером на проводе eBUS показания передаёт по MQTT и открытый [ebusd](https://github.com/john30/ebusd), если запустить его с файлом для Home Assistant. |
| Ariston | Home Assistant | — | Котлы и тепловые насосы. Для владельцев ничего не опубликовано. |
| Wolf, iDM, Kermi, Alpha Innotec, Novelan | Home Assistant | — | Тепловые насосы. Wolf входит в состав Home Assistant; для остальных есть любительские интеграции, к которым ни производители, ни мы не имеем отношения. Своего коннектора у хаба нет. |
| Danfoss Ally, Danfoss Icon2 | Интернет | [Danfoss Ally API](https://developer.danfoss.com/) | Термостаты для радиаторов, комнатные термостаты и датчики за шлюзом Ally. Свои ключи, бесплатно для личного использования. |
| Danfoss Zigbee, Moes | MQTT | — | Радиаторные головки Zigbee через Zigbee2MQTT. |

## Перекрытие воды

Краны с приводом для воды во всём доме. Ни один из них не закроется оттого, что воду нашло другое устройство: создайте для этого сценарий и один раз проверьте его.

Кран для полива показан как полив, а кран газа или радиатора — как выключатель, чтобы никто не принял его за главный кран воды. Чаще всего их можно различить только по имени, поэтому назовите кран по тому, что он перекрывает, ещё до добавления.

| Марка | Подключение | Где описано | Полезно знать |
|---|---|---|---|
| JUDO | Домашняя сеть | [JUDO REST-API (на немецком)](https://www.judo.eu/produkte-loesungen/judo-smart-home) | i-soft PRO с защитой от протечек, ZEWA i-SAFE и PROM-i-SAFE. Сначала интерфейс REST надо включить на самом приборе. Показания раз в минуту: производитель просит не слать много запросов. Другие умягчители подключить нельзя. |
| WATERCryst BIOCAT | Интернет | [myBIOCAT REST-API](https://appapi.watercryst.com/api-v1.yaml) | Приборы с защитой от протечек открывают и закрывают воду, остальные только показывают измерения. Свой ключ, 200 запросов за 15 минут. |
| Краны с Zigbee и Matter | MQTT · Matter | — | SONOFF SWV, краны марок Tuya, Aqara Valve Controller T1 и другие, через Zigbee2MQTT или Matter. Краны из приложений eWeLink, Aqara, Tuya, SmartThings, Hubitat и Яндекса работают и через эти коннекторы. |
| Moen Flo, Elexa Guardian, YoLink, Watergate | Home Assistant | — | Входят в состав Home Assistant. |
| Neptun, SYR, Hansgrohe Pontos, Grohe Sense Guard | Home Assistant | — | Любительские интеграции, к которым ни производители, ни мы не имеем отношения. |

## Свет, розетки и выключатели

| Марка | Подключение | Где описано | Полезно знать |
|---|---|---|---|
| Philips Hue | Домашняя сеть · Matter | [CLIP API v2](https://developers.meethue.com/) |  |
| LIFX | Домашняя сеть · Matter | [LAN protocol](https://lan.developer.lifx.com/) |  |
| Yeelight | Домашняя сеть · Matter | [LAN specification](https://www.yeelight.com/download/Yeelight_Inter-Operation_Spec.pdf) | Включите в приложении «LAN Control». |
| Nanoleaf | Домашняя сеть · Matter | [OpenAPI](https://nanoleaf.atlassian.net/wiki/spaces/nlapid/overview) |  |
| Govee | Домашняя сеть · Matter | [LAN guide](https://app-h5.govee.com/user-manual/wlan-guide) | Включите «LAN Control» у каждой лампы. |
| SONOFF, eWeLink | Домашняя сеть · Интернет · Matter · MQTT | [DIY mode](https://help.sonoff.tech/docs/DIY-MODE-API-PROTOCOL) | В режиме DIY или через iHost (NSPanel Pro) — в домашней сети, иначе через аккаунт eWeLink; модели Zigbee — через Zigbee2MQTT. |
| Shelly | Домашняя сеть · Matter | [Shelly API](https://shelly-api-docs.shelly.cloud/) | Gen1 и более новые поколения. |
| WLED | Плагин | [JSON API](https://kno.wled.ge/interfaces/json-api/) | Через `plugin-wled.zip` из [выпуска](https://github.com/pwn-all/Domochek/releases/latest), он добавляется в *Настройки → Плагины*. |
| Tuya, Smart Life | Интернет · Matter | [Tuya OpenAPI](https://developer.tuya.com/en/docs/cloud) | Тысячи марок. Без платного плана 50 устройств, из них управлять можно десятью, и месячный запас запросов. |
| TP-Link Tapo, Kasa | Matter · Home Assistant | — | Новые розетки, лампы и выключатели умеют Matter, прежние — через Home Assistant. |
| IKEA | Matter · MQTT | — | Новые приборы и хаб DIRIGERA — через Matter; Zigbee — через Zigbee2MQTT. |
| Aqara | Matter · Интернет · MQTT | [Aqara Open API](https://opendoc.aqara.cn/en/) | Хабы открывают свои устройства через Matter. Облако тоже работает, но Aqara сначала должна одобрить ваш проект; замки там только для чтения. |
| WiZ, LEDVANCE, Eve, Meross, Leviton, GE Cync, Feit, AiDot, Sengled | Matter | — | Новые модели. |
| Atomberg | Интернет | [Atomberg API](https://developer.atomberg-iot.com/overview) | Индия: потолочные вентиляторы. В одной сети с хабом — напрямую, иначе через облако, 100 запросов в день. |
| Tasmota, ESPHome | MQTT | [Tasmota](https://tasmota.github.io/docs/Commands/) | Открытые прошивки, находятся по MQTT сами. |

## Системы для всего дома

Одна коробочка или одна шина на весь дом: хаб забирает всё, что за ней стоит.

| Марка | Подключение | Где описано | Полезно знать |
|---|---|---|---|
| Bosch Smart Home | Matter · Home Assistant | [Terms of the local API](https://github.com/BoschSmartHome/bosch-shc-api-docs#terms-and-conditions) | Второй контроллер открывает свои устройства через Matter. Собственный локальный интерфейс Bosch разрешает только частным некоммерческим проектам, поэтому хаб им не пользуется. |
| Homematic IP | Домашняя сеть · Home Assistant | [Homematic IP Connect API](https://github.com/homematicip/connect-api) | Нужна Home Control Unit с прошивкой 1.4.7 или новее в режиме разработчика либо CCU3. У маленькой Access Point местного интерфейса нет. Она работает через Home Assistant. |
| Homematic CCU3, RaspberryMatic, OpenCCU | Домашняя сеть | [HomeMatic XML-RPC API](https://www.eq-3.de/downloads/download/homematic/hm_web_ui_doku/HM_XmlRpc_API.pdf) | Устройства Homematic и Homematic IP, если брандмауэр CCU пропускает хаб. Устройства приходят с моделью и серийным номером вместо имён, заданных в CCU. |
| Loxone | Домашняя сеть | [Communicating with the Miniserver](https://www.loxone.com/enen/kb/api/) | Miniserver версии 11.2 или новее, для хаба нужен отдельный пользователь. Световые сцены, охранная сигнализация и музыка не переносятся. |
| Gira | Домашняя сеть | [Gira IoT REST API v2](https://download.gira.com/data3/Gira_IoT_REST_API_v2_EN.pdf) | X1 с прошивкой 2.4 или HomeServer и FacilityServer с 4.10 и новее. Изменения, сделанные в другом месте, видны через несколько секунд; сцены и музыка не переносятся. |
| KNX | Домашняя сеть | [KNX specifications](https://support.knx.org/hc/en-us/articles/360000040999-KNX-Specifications) | Через KNX/IP-интерфейс или роутер со свободным подключением; групповые адреса вы вводите сами. Интерфейсы, которые принимают только KNX Secure, не подходят. |
| Lutron | Домашняя сеть | [Integration Protocol (040249)](https://assets.lutron.com/a/documents/040249.pdf) | RadioRA 2, HomeWorks QS и Caséta Pro по telnet, без шифрования. RadioRA 3, HomeWorks QSX и обычный мост Caséta используют протокол, который Lutron не публикует. |
| Hubitat | Домашняя сеть | [Maker API](https://docs2.hubitat.com/en/apps/maker-api) | Всё, что подключено к хабу и отмечено в его приложении Maker API. Изменения, сделанные в другом месте, видны в течение десяти секунд. |
| Fibaro, Nice Yubii, Zooz Z-Box | Домашняя сеть | [Home Center 3 manual](https://www.taloon.com/media/attachments/heatit/fibaro_home_center_3_manual.pdf) | Home Center 3, с отдельным пользователем на хабе; у Home Center 2, Yubii Home и Z-Box Hub такой же интерфейс. Сцены не переносятся. |
| Legrand, BTicino | Интернет | [Netatmo Connect, Home + Control](https://dev.netatmo.com/) | Home + Control и Smarther: свет, шторы, розетки, счётчики и термостаты, с теми же ключами, что и Netatmo. Если Netatmo уже подключён, подключите его ещё раз. |
| Schneider Wiser | Matter · Home Assistant | — | Wiser Hub открывает свои устройства через Matter. Больше для владельцев ничего не опубликовано. |

## Замки, шторы, ворота

| Марка | Подключение | Где описано | Полезно знать |
|---|---|---|---|
| Nuki | Домашняя сеть · Matter · MQTT · Интернет | [Nuki Web API](https://api.nuki.io/) | С Nuki Bridge по домашней сети. Замки со своим Wi-Fi через Matter или Nuki Web. |
| TTLock | Интернет | [TTLock Cloud API](https://euopen.ttlock.com/document) | И замки других марок, которые работают с приложением TTLock; нужен шлюз TTLock или свой Wi-Fi у замка. Свои бесплатные ключи, 30 000 запросов в месяц. |
| tedee | Домашняя сеть · Matter | [Bridge API](https://docs.tedee.com/bridge-api) |  |
| Yale, August, Schlage, Kwikset, Ultraloq, Lockin | Matter · Home Assistant | — | Новые модели умеют Matter (Yale Linus L2 и Assure, Schlage Sense Pro, Kwikset Halo Select, Aqara U200…). |
| SwitchBot | Интернет · Matter · Bluetooth | [SwitchBot API](https://github.com/OpenWonderLabs/SwitchBotAPI) | Нажиматели, шторы, замки, пылесосы; датчики — и по Bluetooth без хаба. |
| Somfy | Домашняя сеть | [TaHoma Developer Mode](https://github.com/Somfy-Developer/Somfy-TaHoma-Developer-Mode) | Рольставни, маркизы, ворота и гаражные двери за TaHoma. |
| VELUX | Домашняя сеть | [KLF 200 API 3.18](https://github.com/Julius2342/pyvlx/tree/master/spec) | Окна, шторы, рольставни, маркизы и другие устройства io-homecontrol через KLF 200. У более нового KLF 150 интерфейса в домашней сети нет. |
| Hunter Douglas PowerView, Luxaflex | Домашняя сеть | [PowerView Hub API](https://github.com/sander76/aio-powerview-api/blob/master/PowerView_Hub_REST_API.pdf) | Шлюз третьего поколения и хаб второго. Старый хаб не замечает, что штору сдвинули рукой или пультом. |
| Zemismart, Eve MotionBlinds, SmartWings, WAREMA | Matter | — |  |
| Chamberlain, LiftMaster, myQ | MQTT | [ratgdo](https://github.com/ratgdo/esphome-ratgdo) | Производитель блокирует всех остальных. Открытая плата ratgdo на приводе подключает его через MQTT. |
| Hörmann, Nice, BFT, CAME, FAAC | Домашняя сеть | — | Для владельцев ничего не опубликовано. Реле Shelly на кнопочном входе привода открывает и закрывает ворота, датчик открытия показывает их состояние. |

## Камеры и звонки

| Марка | Подключение | Где описано | Полезно знать |
|---|---|---|---|
| Reolink | Домашняя сеть | [CGI guide (copy)](https://github.com/mnpg/Reolink_api_documentations) | События: человек, машина, животное, звонок. Моделям на батарее нужен Reolink Home Hub. |
| Dahua, Amcrest, Lorex | Домашняя сеть | [HTTP API (copy)](https://cdn.shopify.com/s/files/1/0747/5383/5293/files/HTTP_API_3.26.pdf) | Собственные события: человек, машина, пересечение линии. |
| Imou | Домашняя сеть · Интернет | [Imou Open Platform](https://open.imoulife.com/book/) | Живое видео по домашней сети, если добавить камеру по её адресу; облако добавляет снимки, тревоги, датчики, розетки и замки, в том числе для камер на батарейках. Сколько запросов бесплатно, Imou не публикует. |
| Hikvision, Annke | Домашняя сеть | [ONVIF](https://www.onvif.org/conformant-products/) | Тоже с собственными событиями. Полное описание открыто только партнёрам. |
| Axis, Uniview, Hanwha Vision, VIGI, Tapo cameras, Foscam, Ajax, CP Plus, Intelbras, ABUS | Домашняя сеть | [ONVIF](https://www.onvif.org/conformant-products/) | Любая камера с ONVIF или RTSP. В некоторых его надо включить и завести отдельного пользователя (Tapo: «Camera Account»). |
| Ubiquiti UniFi Protect | Домашняя сеть | [Protect API](https://developer.ui.com/protect) | Ключ из консоли. |
| DoorBird | Домашняя сеть | [LAN API](https://www.doorbird.com/downloads/api_lan.pdf) |  |
| eufy cameras | Домашняя сеть · Home Assistant | — | Несколько моделей отдают RTSP: в приложении «Хранилище → RTSP/NAS». |
| Google Nest cameras | Интернет · Home Assistant | [Smart Device Management API](https://developers.google.com/nest/device-access) | Движение, люди и звонки; без снимков и живого видео. |
| Ring, Arlo, Blink, Wyze, SimpliSafe | Home Assistant | — | Только через облако производителя, ничего местного не опубликовано. Если выбор ещё открыт, берите камеру с ONVIF. |
| EZVIZ | Домашняя сеть · Интернет · Home Assistant | [EZVIZ Open Platform](https://open.ys7.com/help/en/473) | Некоторые камеры отвечают по RTSP в домашней сети: включите «LAN Live View», пароль — код с наклейки. Для остальных живое видео, снимки и тревоги приносит облако, но бесплатный тариф заканчивается через 120 дней. Изображение, которое камера шифрует, доступно только в приложении EZVIZ. |
| Xiaomi cameras, Jooan | Home Assistant | — | Ничего не опубликовано. |

## Телевизоры и звук

| Марка | Подключение | Где описано | Полезно знать |
|---|---|---|---|
| LG TV | Домашняя сеть | — | Телевизоры webOS в домашней сети. Протокол LG показывает только в своём открытом SDK. |
| Samsung TV | Интернет | [SmartThings API](https://developer.smartthings.com/docs/api/public) | Через аккаунт SmartThings. |
| Sony BRAVIA | Домашняя сеть | [REST API](https://pro-bravia.sony.net/remote-display-control/rest-api/guide/) |  |
| Roku | Домашняя сеть | [External Control Protocol](https://developer.roku.com/dev/docs/external-control-api) | Показывает, что идёт. Отправлять команды Roku другим запрещает. |
| Denon, Marantz | Домашняя сеть | [AVR control protocol](https://assets.denon.com/documentmaster/uk/avrx2000_e400_protocol%281010%29_v03.pdf) | HEOS — для колонок и того, что играет; для AV-ресиверов — подключение, которое управляет питанием и входами. Для каждого ресивера выберите что-то одно, иначе он появится дважды. |
| Yamaha | Домашняя сеть | [Extended Control (copy)](https://unpkg.com/node-red-contrib-musiccast@4.5.2/resources/Yamaha%20YXC%20Advanced%20API.pdf) | Ресиверы и колонки MusicCast. |
| Sonos | Домашняя сеть | [UPnP AV](https://openconnectivity.org/developer/specifications/upnp-resources/upnp/) | Громкость и воспроизведение в домашней сети. |
| Bang & Olufsen | Домашняя сеть | [Mozart Open API](https://github.com/bang-olufsen/mozart-open-api) | Устройства платформы Mozart: Beosound A5, A9 (5-го поколения), Balance, Emerge, Level, Theatre, Beolab 8 и 28 и другие. Включить их хаб не может, их будит выбор источника. |
| Bluesound, NAD | Домашняя сеть | [BluOS Custom Integration API](https://bluos.io/wp-content/uploads/2025/06/BluOS-Custom-Integration-API_v1.7.pdf) | Проигрыватели, работающие с BluOS: громкость и воспроизведение. Источник выбирается в приложении производителя. |
| Kodi | Домашняя сеть | [Kodi JSON-RPC API](https://kodi.wiki/view/JSON-RPC_API) | Сначала разрешите в настройках Kodi удалённое управление по HTTP. |
| Hisense TV, TCL TV, Philips TV, Panasonic TV, DLNA | Домашняя сеть · Home Assistant | [UPnP AV](https://openconnectivity.org/developer/specifications/upnp-resources/upnp/) | То, что прибор умеет как проигрыватель UPnP; остальное — через Home Assistant. |
| Apple TV, HomePod, Chromecast, Google Home, Amazon Echo | Home Assistant | — |  |
| Yandex | Интернет | [Smart Home API](https://yandex.ru/dev/dialogs/smart-home/doc/en/concepts/platform-protocol) | Всё, что есть в доме Яндекса, включая привязанные к нему приборы других марок. Важно для России: там у Яндекса большинство умных колонок. |

## Энергия

Солнечные панели, домашние аккумуляторы, зарядки для авто, счётчики.

| Марка | Подключение | Где описано | Полезно знать |
|---|---|---|---|
| Fronius | Домашняя сеть | [Solar API V1](https://www.fronius.com/~/downloads/Solar%20Energy/Operating%20Instructions/42%2C0410%2C2012.pdf) |  |
| Enphase | Домашняя сеть | [IQ Gateway local API](https://enphase.com/download/iq-gateway-access-using-local-apis-or-local-ui-token-based-authentication-tech-brief) | Токен надо обновлять раз в год. |
| SMA | Домашняя сеть | [SMA Modbus general information](https://files.sma.de/downloads/SMA-Modbus-general-TI-en-10.pdf) | С аккумулятором или счётчиком SMA выбирайте SMA, иначе хватит и SunSpec. Включите в инверторе сервер Modbus TCP. |
| SolarEdge | Домашняя сеть · Интернет | [Registers in evcc](https://github.com/evcc-io/evcc/blob/master/templates/definition/meter/solaredge-hybrid.yaml) | Инвертор, счётчик и один аккумулятор с мощностью и счётчиками энергии. Включите в инверторе Modbus TCP. Через облако: свой ключ, 300 запросов в день, поэтому показания бывают старше пяти минут. |
| Kostal, Fimer | Домашняя сеть | [SunSpec Modbus](https://github.com/sunspec/models) | Включите в инверторе Modbus TCP; иногда это может сделать только установщик. |
| Victron Energy | Домашняя сеть · Bluetooth | [Modbus TCP register list](https://github.com/victronenergy/dbus_modbustcp/blob/master/attributes.csv) | Устройства GX в сети; SmartSolar, SmartShunt и другие по Bluetooth с их ключом. |
| sonnen | Домашняя сеть | — | Описание лежит на самом аккумуляторе, по адресу /api/doc.html. |
| APsystems | Домашняя сеть | [Local API](https://github.com/SonnenladenGmbH/APsystems-EZ1-API/tree/main/assets/apsystems-documentation) | Микроинверторы EZ1. |
| Zendure | Домашняя сеть | [zenSDK](https://github.com/Zendure/zenSDK) |  |
| Marstek | Домашняя сеть | [Device Open API](https://static-eu.marstekcloud.com/ems/resource/agreement/MarstekDeviceOpenApi.pdf) |  |
| HomeWizard | Домашняя сеть | [Local API](https://api-documentation.homewizard.com/docs/introduction) | Счётчики P1, кВт·ч и воды, розетки, аккумулятор. Не для заработка на этом. |
| go-e | Домашняя сеть | [HTTP API v2](https://github.com/goecharger/go-eCharger-API-v2) |  |
| KEBA | Домашняя сеть | [Modbus TCP](https://a.storyblok.com/f/40131/x/44932c2bc8/kecontactp30modbustcp_pgen.pdf) |  |
| Easee | Домашняя сеть · Интернет | [Easee developer documentation](https://developer.easee.com/docs) | По OCPP зарядная станция сама подключается к хабу. Или через облако с учётной записью приложения Easee: только свои станции и только для личного использования. |
| openWB | Домашняя сеть | [simpleAPI](https://wiki.openwb.de/doku.php?id=openwb:vc:2.3.x:simpleapi) | Версия 2.1.9 или новее: точки зарядки, счётчики, аккумулятор, солнечные панели. Только с выключенным управлением пользователями. |
| Wallbox, ABB, Zaptec, Alfen, Webasto | Домашняя сеть | [OCPP 1.6](https://openchargealliance.org/protocols/open-charge-point-protocol/) | Зарядка сама звонит хабу: в её настройках указывается адрес хаба. OCPP умеет почти любая зарядная станция. |
| Huawei | Домашняя сеть | [Solar Inverter Modbus Interface Definitions (copy)](https://forum.iobroker.net/assets/uploads/files/1699119419919-solar-inverter-modbus-interface-definitions-v5.pdf) | SUN2000 с аккумулятором и счётчиком, только чтение. Modbus TCP включает установщик. |
| Sungrow | Домашняя сеть | [Registers in evcc](https://github.com/evcc-io/evcc/blob/master/templates/definition/meter/sungrow-hybrid.yaml) | Инверторы SH и SG, только чтение, через разъём LAN или модуль WiNet-S с последней прошивкой. |
| Growatt | Домашняя сеть · Интернет | [Registers in evcc](https://github.com/evcc-io/evcc/blob/master/templates/definition/meter/growatt-hybrid.yaml) | Только чтение. По Modbus TCP, чаще всего через шлюз на разъёме RS485. Через облако: бесплатный токен из приложения ShinePhone. MIN, TL-X и SPH — полностью, у остальных моделей только выработка панелей; раз в 5 минут, только показания. |
| GoodWe | Домашняя сеть | [Registers in evcc](https://github.com/evcc-io/evcc/blob/master/templates/definition/meter/goodwe-hybrid.yaml) | Только чтение. По Modbus TCP, чаще всего через шлюз на разъёме RS485. |
| Solis, Ginlong | Домашняя сеть · Интернет | [RS485 MODBUS Protocol (copy)](https://www.scss.tcd.ie/brian.coghlan/Elios4you/RS485_MODBUS-Hybrid-BACoghlan-201811228-1854.pdf) | Только чтение. По Modbus TCP, чаще всего через шлюз на разъёме RS485. Через облако: свой бесплатный ключ, иногда его приходится просить у поддержки Solis. Только показания, новые каждые 5 минут. |
| Deye, Sunsynk | Домашняя сеть · Интернет | [Registers in evcc](https://github.com/evcc-io/evcc/blob/master/templates/definition/meter/deye-hybrid-3p.yaml) | Только чтение, через шлюз RS485 — Modbus TCP. Микроинверторы не поддерживаются. Через облако: своё бесплатное приложение в DeyeCloud. Только показания, раз в 5 минут. |
| Fox ESS | Домашняя сеть · Интернет | [Registers in evcc](https://github.com/evcc-io/evcc/blob/master/templates/definition/meter/fox-ess-h3.yaml) | H1, H3, H3 Pro и Smart, только чтение; серия KH не поддерживается. Через облако: свой бесплатный ключ, 1440 запросов в день на инвертор. Только показания, раз в 3 минуты. |
| Sigenergy | Домашняя сеть | [Registers in evcc](https://github.com/evcc-io/evcc/blob/master/templates/definition/meter/sigenergy.yaml) | Вся система целиком, только чтение. Modbus TCP включает установщик. |
| Anker SOLIX | Домашняя сеть | [Modbus protocol of Solarbank and XE](https://support.ankersolix.com/s/downloads?location=/000039871/en_US/000039871.pdf) | Solarbank Max и 4, XE, X1, счётчики: только чтение. Зарядной станцией V1 и розеткой можно управлять. |
| EcoFlow | Интернет | [EcoFlow developer platform](https://developer-eu.ecoflow.com/us/document/introduction) | Бесплатные ключи, после того как EcoFlow одобрит вас как разработчика. DELTA, RIVER и STREAM, PowerStream (только панели) и умные розетки; у DELTA Pro, DELTA 2, RIVER 2 и STREAM можно включать розетки. |
| Tesla Powerwall | Интернет | [Tesla Fleet API](https://developer.tesla.com/docs/fleet-api) | Нужны своё приложение, сайт с его ключом и банковская карта у Tesla. Один дом, опрашиваемый раз в 9½ минут, укладывается в 10 $ в месяц, которые Tesla даёт бесплатно. Два дома опрашиваются раз в 19 минут: мощность видна, энергия не считается. |
| BYD | Home Assistant | — | Виден вместе со своим инвертором: Fronius, SMA, GoodWe и другие сообщают и об аккумуляторе. |
| Eastron | Домашняя сеть | [SDM630 Modbus protocol](https://www.eastroneurope.com/images/uploads/products/protocol/SDM630_MODBUS_Protocol.pdf) | SDM630 через шлюз RS485 — Modbus TCP. |
| IAMMETER | Домашняя сеть | [Local API](https://www.iammeter.com/newsshow/blog-fw-features) | Счётчик целиком и каждая фаза отдельно; добавляйте что-то одно. |
| Tibber | Интернет | [Tibber API](https://developer.tibber.com/docs/overview) | Свой бесплатный токен. Цена на каждые четверть часа, а с Pulse или Watty — и показания в реальном времени. |
| inexogy (Discovergy) | Интернет | [inexogy API](https://api.inexogy.com/docs/) | Германия. Умные счётчики электричества и газа, с учётной записью портала. |
| Hoymiles, TSUN | MQTT | [OpenDTU](https://www.opendtu.solar) | С открытой коробочкой OpenDTU, которая сообщает всё по MQTT. |

## Сад, растения и животные

| Марка | Подключение | Где описано | Полезно знать |
|---|---|---|---|
| Gardena | Интернет | [GARDENA smart system API](https://developer.husqvarnagroup.cloud/apis/gardena-smart-system-api) | Клапаны, косилки, датчики почвы и розетки smart system, но не приборы с Bluetooth. Свои бесплатные ключи; косилку можно запустить и отправить на базу, но не поставить на паузу. |
| Husqvarna Automower | Интернет | [Automower Connect API](https://developer.husqvarnagroup.cloud/apis/automower-connect-api) | Косилки с Automower Connect. Свои бесплатные ключи; «Пуск» включает косьбу на три часа, затем снова действует расписание косилки. |
| Rachio | Интернет | [Rachio API](https://rachio.readme.io/) | Контроллеры полива и таймеры для шланга, 3500 запросов в день. Выключение одной зоны останавливает весь контроллер. |
| Hunter Hydrawise | Интернет | [Hydrawise API](https://www.hunterirrigation.com/support/hydrawise-api-information) | Состояние зон обновляется раз в минуту, их можно включать и выключать. Ключ создаётся в вашей учётной записи. |
| OpenSprinkler | Домашняя сеть | [OpenSprinkler API](https://opensprinklershop.github.io/2.2.1/221_4_api/) | Работает в домашней сети, без облака. Нужен только пароль контроллера. |
| Rain Bird | Home Assistant | — | Для владельцев ничего не опубликовано. |
| Petkit, Petlibro, Catlink, Litter-Robot | Home Assistant | — | Кормушки и туалеты для животных. Ничего не опубликовано. Те, что в приложении Smart Life, работают через Tuya. |

## Датчики Bluetooth

Их слышно напрямую, без хаба производителя. Хаб на Android тоже слышит большинство из них, начиная с Android 12: [чем он отличается](guide.ru.md#хаб-на-android).

| Марка | Подключение | Где описано | Полезно знать |
|---|---|---|---|
| Ruuvi | Bluetooth | [Data formats](https://docs.ruuvi.com/communication/bluetooth-advertisements) |  |
| Airthings | Интернет · Bluetooth | [Airthings consumer API](https://consumer-api-doc.airthings.com/) | Свои бесплатные ключи, показания раз в 5 минут; очистителем Renew можно управлять. Датчики Wave работают и по Bluetooth без интернета. |
| Shelly BLU, BTHome | Bluetooth | [BTHome](https://bthome.io/) | Датчик с шифрованием, который начал считать сообщения заново, нужно удалить и добавить снова: старые сообщения второй раз не принимаются. |
| Aranet, Govee sensors, Inkbird, ThermoPro, Mopeka | Bluetooth | — | Известны из открытых проектов, сами производители ничего не публикуют. |
| Combustion, ELA, Teltonika | Bluetooth | [Combustion](https://github.com/combustion-inc/combustion-documentation) |  |
| Xiaomi sensors | Bluetooth | [pvvx firmware](https://github.com/pvvx/ATC_MiThermometer) | С открытой прошивкой ATC или pvvx. |

## Что покупают на разных континентах

Это доли всех проданных в 2025 или 2026 году приборов, умных и обычных: долю умных никто не публикует. В последнем столбце сказано, как до марки добирается хаб; если её там нет, она не проверялась. † Число встретилось только в выдаче поиска или в пересказе, а не на самой странице источника.

### Северная Америка

| Страна | Что | Кто впереди | В хабе |
|---|---|---|---|
| США | посудомоечные | [GE (Haier) 31 %, Whirlpool 31 %](https://www.euromonitor.com/dishwashers-in-the-us/report) | GE: Интернет; Whirlpool: способа нет |
| США | стиральные и сушильные | [Whirlpool и GE, 57 % вместе](https://www.euromonitor.com/home-laundry-appliances-in-the-us/report) | Whirlpool: Home Assistant; GE: Интернет |
| США | духовки и плиты | [GE (Haier) 33 %, Whirlpool 20 %](https://www.euromonitor.com/large-cooking-appliances-in-the-us/report) | GE: Интернет; Whirlpool: Home Assistant |
| США | вся крупная техника | [LG 19,6 %, GE 17,1 %, Whirlpool 12,5 %, Samsung 11,4 %](https://openbrand.com/newsroom/blog/us-major-appliance-industry-market-share-trends-rankings-infographic) | LG: Интернет; GE: Интернет; Whirlpool: Home Assistant; Samsung: Интернет |
| США | солнечные инверторы | [Enphase 31,7 %, SolarEdge 31,3 %, Tesla 29,6 %†](https://www.woodmac.com/news/opinion/the-us-solar-industry-navigated-unprecedented-change-in-20253/) | Enphase: Домашняя сеть; SolarEdge: Домашняя сеть |
| США | камеры (опрос владельцев) | [Ring 43 %, ADT 10 %, Google Nest 7 %, Wyze 6 %](https://www.safehome.org/resources/home-security-industry-annual/) | Ring: Home Assistant; Google Nest: Интернет; Wyze: Home Assistant |
| Канада | стиральные и сушильные | [Whirlpool 32 %, Samsung 24 %, LG 23 %](https://www.euromonitor.com/home-laundry-appliances-in-canada/report) | Whirlpool: Home Assistant; Samsung: Интернет; LG: Интернет |

### Южная и Центральная Америка

| Страна | Что | Кто впереди | В хабе |
|---|---|---|---|
| Бразилия | посудомоечные | [Electrolux 37 %, Whirlpool (Brastemp) 34 %, Midea 17 %](https://www.euromonitor.com/dishwashers-in-brazil/report) | Electrolux: Интернет; Whirlpool: способа нет; Midea: Home Assistant |
| Мексика | стиральные | [Whirlpool 24 %, Mabe 20 %, Koblenz 14 %](https://www.euromonitor.com/home-laundry-appliances-in-mexico/report) | Whirlpool: Home Assistant; Mabe: способа нет |
| Аргентина | стиральные | [Mabe (Drean) 50 %](https://www.euromonitor.com/home-laundry-appliances-in-argentina/report) | Mabe: способа нет |
| Чили | кондиционеры | [Midea 29 %, TCL 8 %, Samsung 8 %](https://www.euromonitor.com/air-conditioners-in-chile/report) | Midea: Matter; TCL: Matter; Samsung: Интернет |
| Колумбия | стиральные | [Haceb 20 %, Samsung 20 %, LG 15 %](https://www.euromonitor.com/home-laundry-appliances-in-colombia/report) | Haceb: способа нет; Samsung: Интернет; LG: Интернет |

### Европа

| Страна | Что | Кто впереди | В хабе |
|---|---|---|---|
| Германия | посудомоечные | [BSH (Bosch, Siemens, Neff) 38 %, Bauknecht 9 %, Electrolux 8 %†](https://www.euromonitor.com/dishwashers-in-germany/report) | BSH: Интернет; Bauknecht: Home Assistant; Electrolux: Интернет |
| Великобритания | стиральные и сушильные | [Indesit 21 %, Beko 17 %](https://www.euromonitor.com/home-laundry-appliances-in-the-united-kingdom/report) | Beko: Home Assistant |
| Италия | посудомоечные | [Beko 20 %, BSH 19 %†](https://www.euromonitor.com/dishwashers-in-italy/report) | Beko: Home Assistant; BSH: Интернет |
| Испания | духовки и плиты | [BSH 29 %, Teka 23 %](https://www.euromonitor.com/large-cooking-appliances-in-spain/report) | BSH: Интернет |
| Швеция | посудомоечные | [BSH 42 %, Electrolux 17 %, IKEA 15 %](https://www.euromonitor.com/dishwashers-in-sweden/report) | BSH: Интернет; Electrolux: Интернет |
| Польша | духовки и плиты | [Amica 27 %, Beko 16 %](https://www.euromonitor.com/large-cooking-appliances-in-poland/report) | Beko: Home Assistant |
| Норвегия | кондиционеры | [Mitsubishi Electric 33 %, Panasonic 30 %](https://www.euromonitor.com/air-conditioners-in-norway/report) | Mitsubishi Electric: Home Assistant; Panasonic: Matter |
| Германия | домашние аккумуляторы | [BYD 16,5 %, Sungrow 9 %, Huawei 7,8 %, Anker 6,9 %](https://www.pv-magazine.de/2026/06/26/strukturwandel-im-heimspeichermarkt-2025-marktanteile-der-hersteller-zeigen-hohe-dynamik/) | BYD: Home Assistant; Sungrow: Домашняя сеть; Huawei: Домашняя сеть; Anker: Домашняя сеть |
| Россия | крупная техника | [Weissgauff, Haier, Gorenje, Indesit, LG†](https://new-retail.ru/novosti/retail/prodazhi_krupnoy_bytovoy_tekhniki_v_rf_uvelichilis_pochti_na_8/) | Weissgauff: способа нет; Haier: Home Assistant; Gorenje: Home Assistant; LG: Интернет |
| Россия | умные колонки | [Yandex 86 %†](https://hi-tech.mail.ru/news/130752-v-rossii-zafiksirovali-rekordnye-prodazhi-umnyh-kolonok/) | Yandex: Интернет |

### Турция и Ближний Восток

| Страна | Что | Кто впереди | В хабе |
|---|---|---|---|
| Турция | стиральные и сушильные | [Beko (Arçelik) 47 %, BSH 34 %](https://www.euromonitor.com/home-laundry-appliances-in-turkey/report) | Beko: Home Assistant; BSH: Интернет |
| ОАЭ | стиральные и сушильные | [LG 30 %, Samsung 14 %](https://www.euromonitor.com/home-laundry-appliances-in-the-united-arab-emirates/report) | LG: Интернет; Samsung: Интернет |
| Израиль | посудомоечные | [Bosch, Siemens, Blomberg, Constructa](https://www.euromonitor.com/dishwashers-in-israel/report) | Bosch: Интернет; Siemens: Интернет; Constructa: Интернет |

### Азия

| Страна | Что | Кто впереди | В хабе |
|---|---|---|---|
| Китай | стиральные | [Haier 42 %†](https://info.cheaa.com/2025/0728/648156.shtml) | Haier: Home Assistant |
| Китай | кондиционеры | [Midea 29 %, Gree 17 %, Haier 15 %†](https://xueqiu.com/1566609429/347289834) | Midea: Matter; Gree: Домашняя сеть; Haier: Home Assistant |
| Китай | домашние камеры | [Xiaomi, Jooan, EZVIZ, Hikvision†](https://www.199it.com/archives/1777354.html) | Xiaomi: Home Assistant; Jooan: Home Assistant; EZVIZ: Домашняя сеть; Hikvision: Домашняя сеть |
| Япония | кондиционеры | [Daikin](https://www.euromonitor.com/air-conditioners-in-japan/report) | Daikin: Домашняя сеть |
| Южная Корея | роботы-пылесосы | [Roborock 45 %, Samsung 20 %†](https://m.ddaily.co.kr/page/view/2025111414560038146) | Roborock: Matter; Samsung: Интернет |
| Индия | стиральные | [LG 33,5 %](https://bsmedia.business-standard.com/_media/bs/data/market-reports/equity-brokertips/2025-10/17604347040.09172600.pdf) | LG: Интернет |
| Индия | кондиционеры | [Voltas, LG, Blue Star](https://www.euromonitor.com/air-conditioners-in-india/report) | Voltas: Home Assistant; LG: Интернет; Blue Star: Home Assistant |
| Вьетнам | кондиционеры | [Panasonic 24 %](https://www.euromonitor.com/air-conditioners-in-vietnam/report) | Panasonic: Matter |

### Африка

| Страна | Что | Кто впереди | В хабе |
|---|---|---|---|
| ЮАР | стиральные и сушильные | [Defy (Beko) 41 %, Samsung 19 %, Hisense 16 %, Bosch 12 %](https://www.euromonitor.com/home-laundry-appliances-in-south-africa/report) | Defy: способа нет; Samsung: Интернет; Hisense: Home Assistant; Bosch: Интернет |
| Нигерия | кондиционеры | [Hisense 41 %](https://www.euromonitor.com/air-conditioners-in-nigeria/report) | Hisense: Matter |
| Египет | стиральные | [El Araby (Toshiba, Tornado) 37 %, Fresh 16 %, LG](https://www.euromonitor.com/home-laundry-appliances-in-egypt/report) | LG: Интернет |

### Австралия и Новая Зеландия

| Страна | Что | Кто впереди | В хабе |
|---|---|---|---|
| Австралия | посудомоечные | [Fisher & Paykel, Bosch, Miele](https://www.euromonitor.com/dishwashers-in-australia/report) | Fisher & Paykel: способа нет; Bosch: Интернет |
| Австралия | кондиционеры | [Daikin 16 %, Mitsubishi Electric 10 %](https://www.euromonitor.com/air-conditioners-in-australia/report) | Daikin: Home Assistant; Mitsubishi Electric: Home Assistant |
| Австралия | солнечные инверторы | [Sungrow первая, GoodWe третья](https://www.sunwiz.com.au/top-solar-inverter-manufacturers-australia-2026/) | Sungrow: Домашняя сеть; GoodWe: Домашняя сеть |

### Весь мир

| Страна | Что | Кто впереди | В хабе |
|---|---|---|---|
| Мир | роботы-пылесосы | [Roborock 21,7 %, Ecovacs 14,1 %, Dreame 12,4 %, Xiaomi 10 %, Narwal 7,5 %](https://worldcleanbiz.com/blog/robot-vacuum-market-share-2026) | Roborock: Matter; Ecovacs: Интернет; Dreame: Matter; Xiaomi: Home Assistant; Narwal: Matter |
| Мир | телевизоры | [Samsung 14 %, Hisense 13 %, TCL 10 %, LG 10 %](https://counterpointresearch.com/en/insights/global-tv-market-share) | Samsung: Интернет; Hisense: Домашняя сеть; TCL: Домашняя сеть; LG: Домашняя сеть |
| Мир | домашние камеры | [EZVIZ 13,2 %, Ring и Blink 11,8 %, Xiaomi 9,2 %](https://www.chinabaogao.com/jingzheng/202604/788851.html) | EZVIZ: Домашняя сеть; Ring: Home Assistant; Blink: Home Assistant; Xiaomi: Home Assistant |

## Сервер Matter

С приборами Matter хаб говорит через бесплатный [Open Home Foundation Matter Server](https://github.com/matter-js/matterjs-server). С Docker на том же компьютере:

```sh
sudo mkdir -p /var/lib/matter && sudo chown 1000:1000 /var/lib/matter
sudo docker run -d --name matter --restart=unless-stopped --network=host \
  -e LISTEN_ADDRESS=127.0.0.1 -v /var/lib/matter:/data ghcr.io/matter-js/matterjs-server:stable
```

- **Не убирайте `LISTEN_ADDRESS=127.0.0.1`.** У сервера нет пароля; без этой строки любой в вашей сети сможет открыть ваши замки.
- Сохраняйте копию `/var/lib/matter`: без неё каждый прибор придётся подключать заново.
- Затем *Добавить устройство → Matter → Подключить* и код с прибора. Прибор уже должен быть в вашем Wi-Fi: сначала добавьте его в его собственном приложении, а новый код возьмите там в разделе «Поделиться» или «Связанные сервисы».
- Приборам с Thread нужен пограничный маршрутизатор: HomePod mini, Nest Hub, хаб Aqara и другие.

## Условия производителей

- **Ваши собственные ключи.** Хаб не содержит ключей ни одного производителя. Вы бесплатно регистрируетесь у производителя и вводите свои; они остаются на хабе.
- **Home Connect** исключает Россию и Беларусь.
- **Samsung** с 4 ноября 2026 года берёт за свой API 4,99 $ в месяц.
- **Tuya** даёт частным разработчикам пробный доступ: 50 устройств, управлять можно десятью, без коммерческого использования.
- **Roku** не разрешает другим платформам отправлять команды, поэтому хаб только читает.
- **HomeWizard** не разрешает зарабатывать на своём локальном API.
- **Xiaomi** разрешает свой интерфейс только внутри Home Assistant, поэтому коннектора нет.
- **Tesla.** Fleet API оплачивается по запросам: около 0,002 $ за чтение и 0,001 $ за команду, 10 $ в месяц бесплатно. Tesla требует, чтобы владелец указал способ оплаты и лимит и держал открытый ключ на сайте. ([источник](https://developer.tesla.com/docs/fleet-api/billing-and-limits))
- **Easee.** Публичный API — для собственных зарядных станций, использовать его в коммерческих целях нельзя. Третьи лица не вправе пользоваться данными для входа владельца; тому, кто делает продукт для других людей, нужна партнёрская интеграция. ([источник](https://developer.easee.com/docs/integrations))
- **Tibber.** Личный токен даёт доступ только к собственным данным. Тех, кто распространяет приложение другим людям, Tibber просит зарегистрировать клиент OAuth, а в случае сомнений написать им. ([источник](https://developer.tibber.com/docs/guides/calling-api))
- **EcoFlow.** Прежде чем создать ключи, каждый владелец должен быть одобрен как разработчик. ([источник](https://developer-eu.ecoflow.com/))
- **Danfoss Ally.** По сведениям другого открытого проекта, API бесплатен для личного использования и предоставляется без поддержки. Сами условия открываются только после входа, их мы не читали. ([источник](https://developer.danfoss.com/))
- **Daikin One.** Чтобы получить ключ, каждый владелец должен принять условия Daikin B2B Terms и Daikin One Open API License Terms. Мы видели только упоминание о них, сам текст не читали. ([источник](https://www.daikinone.com/openapi/documentation/index.html))
- **Hunter Hydrawise.** У API есть отдельные условия использования. Их страница не открывается программам, здесь её не читали: прочитайте её перед подключением. ([источник](https://www.hunterirrigation.com/support/hydrawise-api-terms-use))
- **Anova.** API разрешён только для личных некоммерческих целей; токен нельзя передавать другим. ([источник](https://developer.anovaculinary.com/terms))
- **Google Nest.** Каждый владелец регистрируется сам и платит 5 долларов США; проекту для многих пользователей нужно коммерческое одобрение Google. ([источник](https://developers.google.com/nest/device-access/registration))
- **Aqara.** Каждый проект проверяет Aqara. По данным её форума, с 16 июня 2026 года бесплатно можно подключить только собственный аккаунт. ([источник](https://opendoc.aqara.cn/en/docs/developmanual/manageApplication/manageProject.html))
- **TTLock.** Бесплатно до 30 000 запросов в месяц, больше за плату. ([источник](https://euopen.ttlock.com/document))
- **Nuki Web.** Токен API предназначен для собственного аккаунта; условия API принимаются в Nuki Web. ([источник](https://api.nuki.io/))
- **EZVIZ.** Бесплатный тариф: 10 устройств, 10 000 запросов в день и 1 Мбит/с видео на 120 дней; дальше от 599,99 $ в год. Коммерческое использование не запрещено, но перепродавать сервис нельзя, а на товарные знаки EZVIZ нужно его согласие. ([источник](https://ieuopen.ezviz.com/price))
- **Airthings.** Пользовательский API — только для личного использования. У каждого владельца свой клиент, число запросов в час ограничено. ([источник](https://consumer-api-doc.airthings.com/))
- **BluOS (Lenbrook).** В документе сказано, что он предназначен для профессионального использования. Интеграция не может носить имя или знаки BluOS, допустимо только «works with BluOS»; она обязана показывать политику конфиденциальности и не должна конкурировать с их сервисом. ([источник](https://bluos.io/wp-content/uploads/2025/06/BluOS-Custom-Integration-API_v1.7.pdf))
- **IQAir.** Не подключён. Условия на сайте магазина разрешают использовать содержимое лично и некоммерчески и запрещают автоматический доступ; о встраивании API в чужие программы в них ничего нет. ([источник](https://shop.iqair.com/pages/legal__terms-conditions))
- Названия марок принадлежат их владельцам. Никто из них этот проект не одобрял и не проверял.

Чего-то не хватает? Любое устройство можно добавить [плагином](plugins.md).
