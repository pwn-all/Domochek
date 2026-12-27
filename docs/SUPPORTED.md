# Supported devices

[Русский](SUPPORTED.ru.md)

As of 25 December 2026. The table says how the hub reaches a brand, the best way first, and where the maker describes it. In the app you need none of this: *Add device* has a search by brand, and every form says step by step where its answers come from.

| Connection | What it means |
|---|---|
| **Home network** | Wi-Fi or cable, straight to the device. Works without the internet. |
| **Internet** | Through the maker's cloud with your own account or key. When the internet or the maker's service is down, these devices do not answer. |
| **Bluetooth** | Sensors that broadcast their readings within reach of the hub. |
| **Matter** | A common standard, in the home network. It needs a [small free server](#matter-server) beside the hub. Look for the logo on the box: not every model of a brand has it. |
| **MQTT** | Zigbee and Z-Wave through Zigbee2MQTT or Z-Wave JS UI, and open firmware. |
| **Home Assistant** | The maker publishes nothing for owners, or the hub has no connector for it yet. If your [Home Assistant](https://www.home-assistant.io/integrations/) knows the device, the hub takes it from there. |
| — | No way was found. |

**What has been tested.** The connectors are written from the makers' own documents, or, where a maker publishes nothing, from open projects, and tested against recorded answers and simulated devices. Matter was tested with the real server and simulated devices. None of them has met a real appliance or account yet: if something behaves differently at your home, please report it.

A brand is not a promise for every model. What the hub shows is what the device itself says it can do.

## Kitchen and laundry

Dishwashers, washing machines, dryers, ovens, hobs, hoods, refrigerators, coffee machines.

| Brand | Connection | Described at | Good to know |
|---|---|---|---|
| Bosch, Siemens, Neff, Gaggenau, Thermador, Balay, Constructa, Pitsos, Profilo | Internet · Matter | [Home Connect API](https://api-docs.home-connect.com/) | Free keys of your own, 1,000 requests a day. A programme starts only when remote start is on at the appliance. The terms exclude Russia and Belarus. New refrigerators and robot vacuums also have Matter. |
| Electrolux, AEG, Frigidaire | Internet | [Electrolux Group API](https://developer.electrolux.one/documentation/reference) | Free key, 5,000 requests a day. |
| Liebherr | Internet | [SmartDevice Home API](https://home-api.smartdevice.liebherr.com/v3/api-docs/homeapi) | Refrigerators and freezers, beta. The key is made in the Liebherr app. |
| Samsung | Internet | [SmartThings API](https://developer.smartthings.com/docs/api/public) | Everything in the SmartThings app. Since November 2026 Samsung charges $4.99 a month for access through its API. |
| LG | Internet | [ThinQ Connect](https://smartsolution.developer.lge.com/en/apiManage/thinq_connect) | Free personal token. Works for air-to-water heat pumps too. |
| GE Appliances, GE Profile, Café, Monogram | Internet | [SmartHQ](https://docs.smarthq.com/) | USA. Free keys of your own. Ovens and hobs are barely covered by the maker. |
| Midea, Comfee, Little Swan | Matter · Home Assistant | — | New washers, dryers and one dishwasher have Matter; other models work through Home Assistant in the home network. |
| Haier, Candy, Hoover | Home Assistant | — | The hOn cloud is closed, and Haier once had open projects for it taken down. A community integration exists. |
| Whirlpool, Maytag, KitchenAid, Brastemp, Consul | Home Assistant | — | Nothing is published. Home Assistant reaches washers, dryers, ovens and refrigerators through the private cloud, but no way to the dishwashers was found. |
| Beko, Grundig, Arçelik, Bauknecht | Home Assistant | — | HomeWhiz publishes nothing; a community integration works over Bluetooth or the cloud. |
| Hisense, Gorenje, ASKO, ATAG | Home Assistant | — | ConnectLife publishes nothing; there is a community integration. Hisense air conditioners: see Climate. |
| V-ZUG | Home Assistant | — | Works in the home network through a community integration. |
| De'Longhi, Jura, Nespresso | Home Assistant | — | Nothing is published; community integrations over Wi-Fi or Bluetooth. |
| Anova | Internet | [Anova developer platform](https://developer.anovaculinary.com) | Sous-vide cookers and ovens with Wi-Fi, for private use only. Anova does not publish what an oven says of itself, so the hub cannot tell for sure whether it is on. |
| Fisher & Paykel, Smeg, Vestel, Weissgauff, Defy, Mabe, Haceb, Thermomix | — | — | No published way was found. A smart plug that measures power (Shelly, Tapo, Tuya) shows when the machine runs and when it is done. |

## Robot vacuums

| Brand | Connection | Described at | Good to know |
|---|---|---|---|
| Roborock, Dreame, Narwal, eufy, iRobot | Matter · Home Assistant | — | Newer models have Matter (Roborock Saros and Qrevo, Dreame X50 and Aqua10, eufy S1 and E35, Narwal Flow, Roomba Combo 10 Max…); the others go through Home Assistant. |
| Ecovacs | Internet · Matter | [Ecovacs open platform](https://open.ecovacs.com) | The maker opens four things: list, state, clean, to the dock. |
| Tapo robots, SwitchBot robots, DJI | Matter | — |  |
| Xiaomi, Mijia, Roidmi, Viomi | Home Assistant | — | Xiaomi allows its interface only inside Home Assistant. |

## Climate, air and weather

Air conditioners, heat pumps, thermostats, purifiers, weather stations.

| Brand | Connection | Described at | Good to know |
|---|---|---|---|
| Daikin | Internet · Home network · Home Assistant | [Onecta cloud API](https://developer.cloud.daikineurope.com/) | Europe: Onecta, Altherma heat pumps included, free, 200 requests a day. North America: Daikin One thermostats with [keys of your own](https://www.daikinone.com/openapi/documentation/index.html), read every 3 minutes. Japan: ECHONET Lite in the home network. Elsewhere through Home Assistant. |
| Panasonic | Matter · Home network · Home Assistant | [ECHONET Lite](https://echonet.jp/spec_g/) | Room air conditioners with Matter; in Japan ECHONET Lite. Aquarea heat pumps: with the open module [HeishaMon](https://github.com/heishamon/HeishaMon) and its community integration for Home Assistant. |
| Mitsubishi Electric, Hitachi, Toshiba, Sharp, Fujitsu | Home network · Home Assistant | [ECHONET Lite](https://echonet.jp/spec_g/) | Models with ECHONET Lite, usual in Japan; it often has to be switched on in the maker’s app. Elsewhere, and for Ecodan heat pumps, through Home Assistant. |
| Gree | Home network | — | Works in the home network. Gree publishes nothing: the protocol is known from open projects. Many other brands sell the same units (Gree+ app). |
| Hisense, TCL, Midea | Matter · Home Assistant | — | Many air conditioners and dehumidifiers of the last years have Matter. |
| Airzone | Home network | [Local API](https://developers.airzonecloud.com/docs/local-api/) |  |
| Sensibo | Internet | [Sensibo API](https://support.sensibo.com/api/) | Controls any air conditioner that has an infrared remote. |
| tado° | Internet · Matter | [Limits of the API](https://help.tado.com/en/articles/12165739-limitation-for-rest-api-usage) | 100 requests a day without a subscription, so the readings are up to 20 minutes old. tado° X has Matter: choose that. |
| Netatmo | Internet | [Netatmo Connect](https://dev.netatmo.com/) | Weather station, thermostat, valves. |
| Google Nest | Matter · Internet · Home Assistant | [Smart Device Management API](https://developers.google.com/nest/device-access) | Google takes 5 US dollars once for the access. Thermostats fully; cameras and doorbells only report motion, people and rings. |
| Honeywell Home, Resideo | Matter · Home Assistant | [Resideo developer site](https://developer.honeywellhome.com/) | The maker's site offers no sign-up any more, and owners report that requests for a key stay unanswered. Newer thermostats have Matter; Wi-Fi models with HomeKit work locally through Home Assistant. |
| Lennox, Carrier, Mill, Warmup | Matter · Home Assistant | — | New thermostats and heaters have Matter. |
| ecobee, Voltas, Blue Star, Lloyd | Home Assistant | — | Nothing is published for owners. |
| Dyson | Matter · Home Assistant | — | New purifiers and robots have Matter. |
| Ecowitt, Froggit | Home network | [TCP protocol](https://oss.ecowitt.net/uploads/20260112/TCP%20API%20Interface%20Communication%20Protocol%20V1.7.0.pdf) | Weather stations and their gateways. |
| Ambient Weather | Internet | [Ambient Weather API](https://github.com/ambient-weather/api-docs) | Free keys of your own, readings every minute. |
| Davis Instruments | Home network | [WeatherLink Live local API](https://weatherlink.github.io/weatherlink-live-local-api/) | Vantage weather stations with a WeatherLink Live box. |
| Awair | Home network | [Awair Local API](https://docs.developer.getawair.com/) | Air quality monitors in the home network. Switch on “Local API” for the monitor in the Awair app first. |
| IQAir | Home Assistant | — | The free key gives only the air of the nearest city, and the terms do not clearly allow that here. The data of one's own monitor is not described publicly. |
| Intesis (HMS Networks) | Home network | [WMP protocol](https://www.hms-networks.com/docs/default-source/products/intesis/other-files/wmp-protocol-specs-v1-9.pdf) | Gateways with the WMP protocol that bring air conditioners of many brands into the home network. The PIN of the gateway has to be off. |
| Viessmann | Internet | [Viessmann Climate Solutions API](https://developer.viessmann-climatesolutions.com/) | Boilers, heat pumps, ViCare radiator thermostats and room sensors. Free key of your own, 1,450 requests a day; some data may need the maker's paid plan. |
| NIBE | Internet | [myUplink API](https://api.myuplink.com/swagger/index.html) | Heat pumps in the myUplink app, with free keys of your own. Changing values may need a myUplink subscription. |
| Stiebel Eltron, Tecalor | Home network | [Modbus TCP/IP for the ISG (copy)](https://www.heizungsdiscount24.de/pdf/Stiebel-Eltron-Internet-Service-Gateway-ISG-Connect-Software-Dokumentation.pdf) | Heat pumps with an Internet Service Gateway (ISG): temperatures, mode, energy. “Off” leaves the hot water on. |
| Lambda | Home network | [Modbus-Protokoll (German)](https://www.lambda-wp.com/fileadmin/userdaten/docs/downloads/regler/1_0_0_Modbusprotokoll_2026.pdf) | Heat pumps with their heating circuits and hot water tanks: temperatures, mode, power, efficiency. |
| Vaillant | Home Assistant · MQTT | — | Boilers and heat pumps. Nothing is published for owners. With an adapter on the eBUS wire, the open [ebusd](https://github.com/john30/ebusd) also passes readings on through MQTT, if it is started with its file for Home Assistant. |
| Ariston | Home Assistant | — | Boilers and heat pumps. Nothing is published for owners. |
| Wolf, iDM, Kermi, Alpha Innotec, Novelan | Home Assistant | — | Heat pumps. Wolf is part of Home Assistant; for the others there are community integrations, made by neither the makers nor us. The hub has no connector for them. |
| Danfoss Ally, Danfoss Icon2 | Internet | [Danfoss Ally API](https://developer.danfoss.com/) | Radiator thermostats, room thermostats and sensors behind an Ally gateway. Keys of your own, free for private use. |
| Danfoss Zigbee, Moes | MQTT | — | Zigbee radiator valves through Zigbee2MQTT. |

## Water shut-off

Motorised taps for the water of the house. None of them closes because another device has found water: make an automation for that, and try it once.

A tap that waters the garden is shown as a sprinkler, and one for gas or a radiator as a switch, so that nobody takes it for the main water tap. Most devices only tell them apart by name, so give them a name that says what they shut off before you add them.

| Brand | Connection | Described at | Good to know |
|---|---|---|---|
| JUDO | Home network | [JUDO REST-API (German)](https://www.judo.eu/produkte-loesungen/judo-smart-home) | i-soft PRO with leakage protection, ZEWA i-SAFE and PROM-i-SAFE. The REST interface has to be switched on at the appliance first. Read once a minute, because the maker asks for few requests. Other softeners cannot be connected. |
| WATERCryst BIOCAT | Internet | [myBIOCAT REST-API](https://appapi.watercryst.com/api-v1.yaml) | Appliances with leakage protection open and close; the others only show what they measure. A key of your own, 200 requests in 15 minutes. |
| Zigbee and Matter valves | MQTT · Matter | — | SONOFF SWV, valves of Tuya brands, Aqara Valve Controller T1 and others, through Zigbee2MQTT or Matter. Those in the apps of eWeLink, Aqara, Tuya, SmartThings, Hubitat and Yandex also work through these connectors. |
| Moen Flo, Elexa Guardian, YoLink, Watergate | Home Assistant | — | They are part of Home Assistant. |
| Neptun, SYR, Hansgrohe Pontos, Grohe Sense Guard | Home Assistant | — | Community integrations, made by neither the makers nor us. |

## Light, plugs and switches

| Brand | Connection | Described at | Good to know |
|---|---|---|---|
| Philips Hue | Home network · Matter | [CLIP API v2](https://developers.meethue.com/) |  |
| LIFX | Home network · Matter | [LAN protocol](https://lan.developer.lifx.com/) |  |
| Yeelight | Home network · Matter | [LAN specification](https://www.yeelight.com/download/Yeelight_Inter-Operation_Spec.pdf) | Switch on “LAN Control” in the app. |
| Nanoleaf | Home network · Matter | [OpenAPI](https://nanoleaf.atlassian.net/wiki/spaces/nlapid/overview) |  |
| Govee | Home network · Matter | [LAN guide](https://app-h5.govee.com/user-manual/wlan-guide) | Switch on “LAN Control” for each lamp. |
| SONOFF, eWeLink | Home network · Internet · Matter · MQTT | [DIY mode](https://help.sonoff.tech/docs/DIY-MODE-API-PROTOCOL) | In DIY mode or through an iHost (NSPanel Pro) in the home network, otherwise through the eWeLink account; the Zigbee models through Zigbee2MQTT. |
| Shelly | Home network · Matter | [Shelly API](https://shelly-api-docs.shelly.cloud/) | Gen1 and the newer generations. |
| WLED | Plugin | [JSON API](https://kno.wled.ge/interfaces/json-api/) | Through `plugin-wled.zip` from [the release](https://github.com/pwn-all/Domochek/releases/latest), added in *Settings → Plugins*. |
| Tuya, Smart Life | Internet · Matter | [Tuya OpenAPI](https://developer.tuya.com/en/docs/cloud) | Thousands of brands. Without a paid plan 50 devices, of which 10 can be controlled, and a monthly number of requests. |
| TP-Link Tapo, Kasa | Matter · Home Assistant | — | Newer plugs, lamps and switches have Matter; older ones through Home Assistant. |
| IKEA | Matter · MQTT | — | New devices and the DIRIGERA hub through Matter; Zigbee ones through Zigbee2MQTT. |
| Aqara | Matter · Internet · MQTT | [Aqara Open API](https://opendoc.aqara.cn/en/) | The hubs open their devices through Matter. The cloud also works, but Aqara has to approve a project of your own first; locks are read-only there. |
| WiZ, LEDVANCE, Eve, Meross, Leviton, GE Cync, Feit, AiDot, Sengled | Matter | — | The newer models. |
| Atomberg | Internet | [Atomberg API](https://developer.atomberg-iot.com/overview) | India: ceiling fans, directly when they are in the same network as the hub, otherwise 100 requests a day through the cloud. |
| Tasmota, ESPHome | MQTT | [Tasmota](https://tasmota.github.io/docs/Commands/) | Open firmware, found over MQTT by itself. |

## House systems

One box or one bus for the whole house: the hub takes over everything behind it.

| Brand | Connection | Described at | Good to know |
|---|---|---|---|
| Bosch Smart Home | Matter · Home Assistant | [Terms of the local API](https://github.com/BoschSmartHome/bosch-shc-api-docs#terms-and-conditions) | The second controller opens its devices through Matter. Its own local interface is for private, non-profit projects only, so the hub does not use it. |
| Homematic IP | Home network · Home Assistant | [Homematic IP Connect API](https://github.com/homematicip/connect-api) | Needs a Home Control Unit with firmware 1.4.7 or newer, in developer mode, or a CCU3. The small Access Point has no local interface. It works through Home Assistant. |
| Homematic CCU3, RaspberryMatic, OpenCCU | Home network | [HomeMatic XML-RPC API](https://www.eq-3.de/downloads/download/homematic/hm_web_ui_doku/HM_XmlRpc_API.pdf) | Homematic and Homematic IP devices, once the CCU's firewall lets the hub in. Devices arrive with model and serial number instead of their names from the CCU. |
| Loxone | Home network | [Communicating with the Miniserver](https://www.loxone.com/enen/kb/api/) | Miniserver with version 11.2 or newer and a user of its own for the hub. Light moods, the burglar alarm and music are not taken over. |
| Gira | Home network | [Gira IoT REST API v2](https://download.gira.com/data3/Gira_IoT_REST_API_v2_EN.pdf) | X1 with firmware 2.4 or HomeServer and FacilityServer with 4.10, or newer. Changes made elsewhere show after some seconds; scenes and music are not taken over. |
| KNX | Home network | [KNX specifications](https://support.knx.org/hc/en-us/articles/360000040999-KNX-Specifications) | Through a KNX/IP interface or router with a free connection; you type the group addresses. Interfaces that only accept KNX Secure do not work. |
| Lutron | Home network | [Integration Protocol (040249)](https://assets.lutron.com/a/documents/040249.pdf) | RadioRA 2, HomeWorks QS and Caséta Pro over telnet, which has no encryption. RadioRA 3, HomeWorks QSX and the plain Caséta bridge use a protocol Lutron does not publish. |
| Hubitat | Home network | [Maker API](https://docs2.hubitat.com/en/apps/maker-api) | Everything that is paired with the hub and chosen in its Maker API app. Changes made elsewhere show within ten seconds. |
| Fibaro, Nice Yubii, Zooz Z-Box | Home network | [Home Center 3 manual](https://www.taloon.com/media/attachments/heatit/fibaro_home_center_3_manual.pdf) | Home Center 3, with a user of its own on the hub; Home Center 2, Yubii Home and Z-Box Hub have the same interface. Scenes are not taken over. |
| Legrand, BTicino | Internet | [Netatmo Connect, Home + Control](https://dev.netatmo.com/) | Home + Control and Smarther: lights, shutters, sockets, meters and thermostats, with the same keys as Netatmo. Who connected Netatmo earlier has to connect it once more. |
| Schneider Wiser | Matter · Home Assistant | — | The Wiser Hub opens its devices through Matter. Nothing else is published for owners. |

## Locks, blinds, gates

| Brand | Connection | Described at | Good to know |
|---|---|---|---|
| Nuki | Home network · Matter · MQTT · Internet | [Nuki Web API](https://api.nuki.io/) | With the Nuki Bridge in the home network. Locks with their own Wi-Fi through Matter or Nuki Web. |
| TTLock | Internet | [TTLock Cloud API](https://euopen.ttlock.com/document) | Also locks of other brands that use the TTLock app; they need a TTLock gateway or their own Wi-Fi. Free keys of your own, 30,000 requests a month. |
| tedee | Home network · Matter | [Bridge API](https://docs.tedee.com/bridge-api) |  |
| Yale, August, Schlage, Kwikset, Ultraloq, Lockin | Matter · Home Assistant | — | New models have Matter (Yale Linus L2 and Assure, Schlage Sense Pro, Kwikset Halo Select, Aqara U200…). |
| SwitchBot | Internet · Matter · Bluetooth | [SwitchBot API](https://github.com/OpenWonderLabs/SwitchBotAPI) | Bots, curtains, locks, vacuums; sensors also over Bluetooth without a hub. |
| Somfy | Home network | [TaHoma Developer Mode](https://github.com/Somfy-Developer/Somfy-TaHoma-Developer-Mode) | Shutters, awnings, gates and garage doors behind a TaHoma box. |
| VELUX | Home network | [KLF 200 API 3.18](https://github.com/Julius2342/pyvlx/tree/master/spec) | Windows, blinds, shutters, awnings and other io-homecontrol devices through a KLF 200. The newer KLF 150 has no interface in the home network. |
| Hunter Douglas PowerView, Luxaflex | Home network | [PowerView Hub API](https://github.com/sander76/aio-powerview-api/blob/master/PowerView_Hub_REST_API.pdf) | Gateway of generation 3 and hub of generation 2. The older hub does not notice blinds moved by hand or by a remote control. |
| Zemismart, Eve MotionBlinds, SmartWings, WAREMA | Matter | — |  |
| Chamberlain, LiftMaster, myQ | MQTT | [ratgdo](https://github.com/ratgdo/esphome-ratgdo) | The maker blocks everyone else. The open ratgdo board on the opener brings it in through MQTT. |
| Hörmann, Nice, BFT, CAME, FAAC | Home network | — | Nothing is published for owners. A Shelly relay on the button input of the drive opens and closes it, with a contact sensor for its state. |

## Cameras and doorbells

| Brand | Connection | Described at | Good to know |
|---|---|---|---|
| Reolink | Home network | [CGI guide (copy)](https://github.com/mnpg/Reolink_api_documentations) | Person, vehicle, animal and doorbell events. Battery models need the Reolink Home Hub. |
| Dahua, Amcrest, Lorex | Home network | [HTTP API (copy)](https://cdn.shopify.com/s/files/1/0747/5383/5293/files/HTTP_API_3.26.pdf) | Their own events: person, vehicle, crossed line. |
| Imou | Home network · Internet | [Imou Open Platform](https://open.imoulife.com/book/) | Live video in the home network, when the camera is added by its address; the cloud adds pictures, alarms, sensors, plugs and locks, also for cameras on batteries. Imou does not publish how many requests are free. |
| Hikvision, Annke | Home network | [ONVIF](https://www.onvif.org/conformant-products/) | Their own events too. The full description is open to partners only. |
| Axis, Uniview, Hanwha Vision, VIGI, Tapo cameras, Foscam, Ajax, CP Plus, Intelbras, ABUS | Home network | [ONVIF](https://www.onvif.org/conformant-products/) | Any camera with ONVIF or RTSP. In some it has to be switched on, with a user of its own (Tapo: “Camera Account”). |
| Ubiquiti UniFi Protect | Home network | [Protect API](https://developer.ui.com/protect) | A key from the console. |
| DoorBird | Home network | [LAN API](https://www.doorbird.com/downloads/api_lan.pdf) |  |
| eufy cameras | Home network · Home Assistant | — | A few models give RTSP: in the app Storage → RTSP/NAS. |
| Google Nest cameras | Internet · Home Assistant | [Smart Device Management API](https://developers.google.com/nest/device-access) | Motion, people and rings; no pictures and no live video. |
| Ring, Arlo, Blink, Wyze, SimpliSafe | Home Assistant | — | Only through the maker’s cloud, nothing local is published. Where the choice is still open, take a camera with ONVIF. |
| EZVIZ | Home network · Internet · Home Assistant | [EZVIZ Open Platform](https://open.ys7.com/help/en/473) | Some cameras answer over RTSP in the home network: switch on “LAN Live View”, the password is the code on the label. The cloud brings live video, pictures and alarms of the others, but its free plan ends after 120 days. Pictures that a camera encrypts stay in the EZVIZ app. |
| Xiaomi cameras, Jooan | Home Assistant | — | Nothing is published. |

## TVs and sound

| Brand | Connection | Described at | Good to know |
|---|---|---|---|
| LG TV | Home network | — | webOS TVs in the home network. LG publishes the protocol only through its open-source SDK. |
| Samsung TV | Internet | [SmartThings API](https://developer.smartthings.com/docs/api/public) | Through the SmartThings account. |
| Sony BRAVIA | Home network | [REST API](https://pro-bravia.sony.net/remote-display-control/rest-api/guide/) |  |
| Roku | Home network | [External Control Protocol](https://developer.roku.com/dev/docs/external-control-api) | Shows what is on. Roku forbids others to send commands. |
| Denon, Marantz | Home network | [AVR control protocol](https://assets.denon.com/documentmaster/uk/avrx2000_e400_protocol%281010%29_v03.pdf) | HEOS for speakers and for what plays; for AV receivers the connection that switches power and inputs. Choose one of the two for each receiver, or it shows up twice. |
| Yamaha | Home network | [Extended Control (copy)](https://unpkg.com/node-red-contrib-musiccast@4.5.2/resources/Yamaha%20YXC%20Advanced%20API.pdf) | MusicCast receivers and speakers. |
| Sonos | Home network | [UPnP AV](https://openconnectivity.org/developer/specifications/upnp-resources/upnp/) | Volume and playback in the home network. |
| Bang & Olufsen | Home network | [Mozart Open API](https://github.com/bang-olufsen/mozart-open-api) | Products of the Mozart platform: Beosound A5, A9 (5th gen), Balance, Emerge, Level, Theatre, Beolab 8 and 28 and others. The hub cannot switch them on, a chosen source wakes them up. |
| Bluesound, NAD | Home network | [BluOS Custom Integration API](https://bluos.io/wp-content/uploads/2025/06/BluOS-Custom-Integration-API_v1.7.pdf) | Players that work with BluOS: volume and playback. The source is chosen in the maker's app. |
| Kodi | Home network | [Kodi JSON-RPC API](https://kodi.wiki/view/JSON-RPC_API) | Allow remote control via HTTP in Kodi's settings first. |
| Hisense TV, TCL TV, Philips TV, Panasonic TV, DLNA | Home network · Home Assistant | [UPnP AV](https://openconnectivity.org/developer/specifications/upnp-resources/upnp/) | What the device offers as a UPnP media renderer; the rest through Home Assistant. |
| Apple TV, HomePod, Chromecast, Google Home, Amazon Echo | Home Assistant | — |  |
| Yandex | Internet | [Smart Home API](https://yandex.ru/dev/dialogs/smart-home/doc/en/concepts/platform-protocol) | Everything in the Yandex home, other makers’ devices linked to it included. Important in Russia, where Yandex sells most smart speakers. |

## Energy

Solar panels, home batteries, car chargers, meters.

| Brand | Connection | Described at | Good to know |
|---|---|---|---|
| Fronius | Home network | [Solar API V1](https://www.fronius.com/~/downloads/Solar%20Energy/Operating%20Instructions/42%2C0410%2C2012.pdf) |  |
| Enphase | Home network | [IQ Gateway local API](https://enphase.com/download/iq-gateway-access-using-local-apis-or-local-ui-token-based-authentication-tech-brief) | The token has to be renewed once a year. |
| SMA | Home network | [SMA Modbus general information](https://files.sma.de/downloads/SMA-Modbus-general-TI-en-10.pdf) | With a battery or an energy meter take SMA, otherwise SunSpec will do. Switch on the Modbus TCP server in the inverter. |
| SolarEdge | Home network · Internet | [Registers in evcc](https://github.com/evcc-io/evcc/blob/master/templates/definition/meter/solaredge-hybrid.yaml) | Inverter, meter and one battery with its power and totals. Switch on Modbus TCP in the inverter. Through the cloud: a key of your own, 300 requests a day, so the readings are up to 5½ minutes old. |
| Kostal, Fimer | Home network | [SunSpec Modbus](https://github.com/sunspec/models) | Switch on Modbus TCP in the inverter; some need the installer for that. |
| Victron Energy | Home network · Bluetooth | [Modbus TCP register list](https://github.com/victronenergy/dbus_modbustcp/blob/master/attributes.csv) | GX devices in the network; SmartSolar, SmartShunt and others over Bluetooth with their key. |
| sonnen | Home network | — | The description is on the battery itself, at /api/doc.html. |
| APsystems | Home network | [Local API](https://github.com/SonnenladenGmbH/APsystems-EZ1-API/tree/main/assets/apsystems-documentation) | EZ1 micro-inverters. |
| Zendure | Home network | [zenSDK](https://github.com/Zendure/zenSDK) |  |
| Marstek | Home network | [Device Open API](https://static-eu.marstekcloud.com/ems/resource/agreement/MarstekDeviceOpenApi.pdf) |  |
| HomeWizard | Home network | [Local API](https://api-documentation.homewizard.com/docs/introduction) | P1, kWh and water meters, sockets, the battery. Not for making money with it. |
| go-e | Home network | [HTTP API v2](https://github.com/goecharger/go-eCharger-API-v2) |  |
| KEBA | Home network | [Modbus TCP](https://a.storyblok.com/f/40131/x/44932c2bc8/kecontactp30modbustcp_pgen.pdf) |  |
| Easee | Home network · Internet | [Easee developer documentation](https://developer.easee.com/docs) | Over OCPP the charger calls the hub itself. Or through the cloud with the account of the Easee app: for your own chargers and private use only. |
| openWB | Home network | [simpleAPI](https://wiki.openwb.de/doku.php?id=openwb:vc:2.3.x:simpleapi) | Version 2.1.9 or newer: charge points, meters, battery, solar panels. Only with its user management off. |
| Wallbox, ABB, Zaptec, Alfen, Webasto | Home network | [OCPP 1.6](https://openchargealliance.org/protocols/open-charge-point-protocol/) | The charger itself calls the hub: enter the hub’s address in the charger’s settings. Nearly every car charger speaks OCPP. |
| Huawei | Home network | [Solar Inverter Modbus Interface Definitions (copy)](https://forum.iobroker.net/assets/uploads/files/1699119419919-solar-inverter-modbus-interface-definitions-v5.pdf) | SUN2000 with battery and meter, read-only. The installer has to switch on Modbus TCP. |
| Sungrow | Home network | [Registers in evcc](https://github.com/evcc-io/evcc/blob/master/templates/definition/meter/sungrow-hybrid.yaml) | SH and SG inverters, read-only, through the LAN socket or a WiNet-S module with the latest firmware. |
| Growatt | Home network · Internet | [Registers in evcc](https://github.com/evcc-io/evcc/blob/master/templates/definition/meter/growatt-hybrid.yaml) | Read-only. Over Modbus TCP, mostly with a gateway at the RS485 socket. Through the cloud: free token from the ShinePhone app. MIN, TL-X and SPH in full, of other models only the solar yield; every 5 minutes, read-only. |
| GoodWe | Home network | [Registers in evcc](https://github.com/evcc-io/evcc/blob/master/templates/definition/meter/goodwe-hybrid.yaml) | Read-only. Over Modbus TCP, mostly with a gateway at the RS485 socket. |
| Solis, Ginlong | Home network · Internet | [RS485 MODBUS Protocol (copy)](https://www.scss.tcd.ie/brian.coghlan/Elios4you/RS485_MODBUS-Hybrid-BACoghlan-201811228-1854.pdf) | Read-only. Over Modbus TCP, mostly with a gateway at the RS485 socket. Through the cloud: free key of your own, some accounts have to ask Solis support for it. Read-only, new every 5 minutes. |
| Deye, Sunsynk | Home network · Internet | [Registers in evcc](https://github.com/evcc-io/evcc/blob/master/templates/definition/meter/deye-hybrid-3p.yaml) | Read-only, with a gateway from RS485 to Modbus TCP. Micro-inverters are not covered. Through the cloud: free app of your own at DeyeCloud. Read-only, every 5 minutes. |
| Fox ESS | Home network · Internet | [Registers in evcc](https://github.com/evcc-io/evcc/blob/master/templates/definition/meter/fox-ess-h3.yaml) | H1, H3, H3 Pro and Smart, read-only; not the KH series. Through the cloud: free key of your own, 1,440 requests a day for each inverter. Read-only, every 3 minutes. |
| Sigenergy | Home network | [Registers in evcc](https://github.com/evcc-io/evcc/blob/master/templates/definition/meter/sigenergy.yaml) | The whole plant, read-only. The installer has to switch on Modbus TCP. |
| Anker SOLIX | Home network | [Modbus protocol of Solarbank and XE](https://support.ankersolix.com/s/downloads?location=/000039871/en_US/000039871.pdf) | Solarbank Max and 4, XE, X1, meters: read-only. The V1 charger and the smart plug can be switched. |
| EcoFlow | Internet | [EcoFlow developer platform](https://developer-eu.ecoflow.com/us/document/introduction) | Free keys after EcoFlow has approved you as a developer. DELTA, RIVER and STREAM, PowerStream (panels only) and smart plugs; the sockets of DELTA Pro, DELTA 2, RIVER 2 and STREAM can be switched. |
| Tesla Powerwall | Internet | [Tesla Fleet API](https://developer.tesla.com/docs/fleet-api) | Needs an app of your own, a website that holds its key, and a payment card at Tesla. One home read every 9½ minutes stays within the $10 a month that Tesla gives free. Two homes are read every 19 minutes: power is shown, energy is not counted. |
| BYD | Home Assistant | — | Shows up with its inverter: Fronius, SMA, GoodWe and others report the battery behind them. |
| Eastron | Home network | [SDM630 Modbus protocol](https://www.eastroneurope.com/images/uploads/products/protocol/SDM630_MODBUS_Protocol.pdf) | SDM630 with a gateway from RS485 to Modbus TCP. |
| IAMMETER | Home network | [Local API](https://www.iammeter.com/newsshow/blog-fw-features) | The meter as a whole and each phase by itself; add what you need, not both. |
| Tibber | Internet | [Tibber API](https://developer.tibber.com/docs/overview) | Free token of your own. The price for every quarter of an hour, and live readings with a Pulse or a Watty. |
| inexogy (Discovergy) | Internet | [inexogy API](https://api.inexogy.com/docs/) | Germany. Smart meters for electricity and gas, with the account of the portal. |
| Hoymiles, TSUN | MQTT | [OpenDTU](https://www.opendtu.solar) | With an open OpenDTU box, which reports over MQTT. |

## Garden, plants and pets

| Brand | Connection | Described at | Good to know |
|---|---|---|---|
| Gardena | Internet | [GARDENA smart system API](https://developer.husqvarnagroup.cloud/apis/gardena-smart-system-api) | Valves, mowers, soil sensors and plugs of the smart system, not the Bluetooth ones. Free keys of your own; a mower can be started and parked, but not paused. |
| Husqvarna Automower | Internet | [Automower Connect API](https://developer.husqvarnagroup.cloud/apis/automower-connect-api) | Mowers with Automower Connect. Free keys of your own; “Start” mows for three hours, then the mower's timer rules again. |
| Rachio | Internet | [Rachio API](https://rachio.readme.io/) | Controllers and hose timers, 3,500 requests a day. Switching a zone off stops the whole controller. |
| Hunter Hydrawise | Internet | [Hydrawise API](https://www.hunterirrigation.com/support/hydrawise-api-information) | Zones are read once a minute and can be started and stopped. The key is made in your account. |
| OpenSprinkler | Home network | [OpenSprinkler API](https://opensprinklershop.github.io/2.2.1/221_4_api/) | Works in the home network, without a cloud. Only the controller's password is needed. |
| Rain Bird | Home Assistant | — | Nothing is published for owners. |
| Petkit, Petlibro, Catlink, Litter-Robot | Home Assistant | — | Feeders and toilets for pets. Nothing is published. Those of the Smart Life app work through Tuya. |

## Bluetooth sensors

They are heard directly, without a hub of the maker. A hub on Android hears most of them too, from Android 12 on: [what is different there](guide.md#a-hub-on-android).

| Brand | Connection | Described at | Good to know |
|---|---|---|---|
| Ruuvi | Bluetooth | [Data formats](https://docs.ruuvi.com/communication/bluetooth-advertisements) |  |
| Airthings | Internet · Bluetooth | [Airthings consumer API](https://consumer-api-doc.airthings.com/) | Free keys of your own, readings every 5 minutes; the Renew purifier can be controlled. Wave monitors also work over Bluetooth without the internet. |
| Shelly BLU, BTHome | Bluetooth | [BTHome](https://bthome.io/) | An encrypted sensor that starts to count its messages anew has to be removed and added again: old messages are not taken twice. |
| Aranet, Govee sensors, Inkbird, ThermoPro, Mopeka | Bluetooth | — | Known from open projects, the makers publish nothing. |
| Combustion, ELA, Teltonika | Bluetooth | [Combustion](https://github.com/combustion-inc/combustion-documentation) |  |
| Xiaomi sensors | Bluetooth | [pvvx firmware](https://github.com/pvvx/ATC_MiThermometer) | With the open ATC or pvvx firmware. |

## What sells best, continent by continent

These are shares of all units sold in 2025 or 2026, connected models or not: nobody publishes the share of connected ones. The last column says how the hub reaches the brand; one that is missing there was not checked. † The figure was seen only in a search result or a retelling, not on the source's own page.

### North America

| Country | What | Who leads | In the hub |
|---|---|---|---|
| USA | dishwashers | [GE (Haier) 31 %, Whirlpool 31 %](https://www.euromonitor.com/dishwashers-in-the-us/report) | GE: Internet; Whirlpool: no way found |
| USA | washers and dryers | [Whirlpool and GE, 57 % together](https://www.euromonitor.com/home-laundry-appliances-in-the-us/report) | Whirlpool: Home Assistant; GE: Internet |
| USA | ovens and hobs | [GE (Haier) 33 %, Whirlpool 20 %](https://www.euromonitor.com/large-cooking-appliances-in-the-us/report) | GE: Internet; Whirlpool: Home Assistant |
| USA | all large appliances | [LG 19.6 %, GE 17.1 %, Whirlpool 12.5 %, Samsung 11.4 %](https://openbrand.com/newsroom/blog/us-major-appliance-industry-market-share-trends-rankings-infographic) | LG: Internet; GE: Internet; Whirlpool: Home Assistant; Samsung: Internet |
| USA | solar inverters | [Enphase 31.7 %, SolarEdge 31.3 %, Tesla 29.6 %†](https://www.woodmac.com/news/opinion/the-us-solar-industry-navigated-unprecedented-change-in-20253/) | Enphase: Home network; SolarEdge: Home network |
| USA | cameras (owners asked) | [Ring 43 %, ADT 10 %, Google Nest 7 %, Wyze 6 %](https://www.safehome.org/resources/home-security-industry-annual/) | Ring: Home Assistant; Google Nest: Internet; Wyze: Home Assistant |
| Canada | washers and dryers | [Whirlpool 32 %, Samsung 24 %, LG 23 %](https://www.euromonitor.com/home-laundry-appliances-in-canada/report) | Whirlpool: Home Assistant; Samsung: Internet; LG: Internet |

### South and Central America

| Country | What | Who leads | In the hub |
|---|---|---|---|
| Brazil | dishwashers | [Electrolux 37 %, Whirlpool (Brastemp) 34 %, Midea 17 %](https://www.euromonitor.com/dishwashers-in-brazil/report) | Electrolux: Internet; Whirlpool: no way found; Midea: Home Assistant |
| Mexico | washing machines | [Whirlpool 24 %, Mabe 20 %, Koblenz 14 %](https://www.euromonitor.com/home-laundry-appliances-in-mexico/report) | Whirlpool: Home Assistant; Mabe: no way found |
| Argentina | washing machines | [Mabe (Drean) 50 %](https://www.euromonitor.com/home-laundry-appliances-in-argentina/report) | Mabe: no way found |
| Chile | air conditioners | [Midea 29 %, TCL 8 %, Samsung 8 %](https://www.euromonitor.com/air-conditioners-in-chile/report) | Midea: Matter; TCL: Matter; Samsung: Internet |
| Colombia | washing machines | [Haceb 20 %, Samsung 20 %, LG 15 %](https://www.euromonitor.com/home-laundry-appliances-in-colombia/report) | Haceb: no way found; Samsung: Internet; LG: Internet |

### Europe

| Country | What | Who leads | In the hub |
|---|---|---|---|
| Germany | dishwashers | [BSH (Bosch, Siemens, Neff) 38 %, Bauknecht 9 %, Electrolux 8 %†](https://www.euromonitor.com/dishwashers-in-germany/report) | BSH: Internet; Bauknecht: Home Assistant; Electrolux: Internet |
| United Kingdom | washers and dryers | [Indesit 21 %, Beko 17 %](https://www.euromonitor.com/home-laundry-appliances-in-the-united-kingdom/report) | Beko: Home Assistant |
| Italy | dishwashers | [Beko 20 %, BSH 19 %†](https://www.euromonitor.com/dishwashers-in-italy/report) | Beko: Home Assistant; BSH: Internet |
| Spain | ovens and hobs | [BSH 29 %, Teka 23 %](https://www.euromonitor.com/large-cooking-appliances-in-spain/report) | BSH: Internet |
| Sweden | dishwashers | [BSH 42 %, Electrolux 17 %, IKEA 15 %](https://www.euromonitor.com/dishwashers-in-sweden/report) | BSH: Internet; Electrolux: Internet |
| Poland | ovens and hobs | [Amica 27 %, Beko 16 %](https://www.euromonitor.com/large-cooking-appliances-in-poland/report) | Beko: Home Assistant |
| Norway | air conditioners | [Mitsubishi Electric 33 %, Panasonic 30 %](https://www.euromonitor.com/air-conditioners-in-norway/report) | Mitsubishi Electric: Home Assistant; Panasonic: Matter |
| Germany | home batteries | [BYD 16.5 %, Sungrow 9 %, Huawei 7.8 %, Anker 6.9 %](https://www.pv-magazine.de/2026/06/26/strukturwandel-im-heimspeichermarkt-2025-marktanteile-der-hersteller-zeigen-hohe-dynamik/) | BYD: Home Assistant; Sungrow: Home network; Huawei: Home network; Anker: Home network |
| Russia | large appliances | [Weissgauff, Haier, Gorenje, Indesit, LG†](https://new-retail.ru/novosti/retail/prodazhi_krupnoy_bytovoy_tekhniki_v_rf_uvelichilis_pochti_na_8/) | Weissgauff: no way found; Haier: Home Assistant; Gorenje: Home Assistant; LG: Internet |
| Russia | smart speakers | [Yandex 86 %†](https://hi-tech.mail.ru/news/130752-v-rossii-zafiksirovali-rekordnye-prodazhi-umnyh-kolonok/) | Yandex: Internet |

### Turkey and the Middle East

| Country | What | Who leads | In the hub |
|---|---|---|---|
| Turkey | washers and dryers | [Beko (Arçelik) 47 %, BSH 34 %](https://www.euromonitor.com/home-laundry-appliances-in-turkey/report) | Beko: Home Assistant; BSH: Internet |
| UAE | washers and dryers | [LG 30 %, Samsung 14 %](https://www.euromonitor.com/home-laundry-appliances-in-the-united-arab-emirates/report) | LG: Internet; Samsung: Internet |
| Israel | dishwashers | [Bosch, Siemens, Blomberg, Constructa](https://www.euromonitor.com/dishwashers-in-israel/report) | Bosch: Internet; Siemens: Internet; Constructa: Internet |

### Asia

| Country | What | Who leads | In the hub |
|---|---|---|---|
| China | washing machines | [Haier 42 %†](https://info.cheaa.com/2025/0728/648156.shtml) | Haier: Home Assistant |
| China | air conditioners | [Midea 29 %, Gree 17 %, Haier 15 %†](https://xueqiu.com/1566609429/347289834) | Midea: Matter; Gree: Home network; Haier: Home Assistant |
| China | home cameras | [Xiaomi, Jooan, EZVIZ, Hikvision†](https://www.199it.com/archives/1777354.html) | Xiaomi: Home Assistant; Jooan: Home Assistant; EZVIZ: Home network; Hikvision: Home network |
| Japan | air conditioners | [Daikin](https://www.euromonitor.com/air-conditioners-in-japan/report) | Daikin: Home network |
| South Korea | robot vacuums | [Roborock 45 %, Samsung 20 %†](https://m.ddaily.co.kr/page/view/2025111414560038146) | Roborock: Matter; Samsung: Internet |
| India | washing machines | [LG 33.5 %](https://bsmedia.business-standard.com/_media/bs/data/market-reports/equity-brokertips/2025-10/17604347040.09172600.pdf) | LG: Internet |
| India | air conditioners | [Voltas, LG, Blue Star](https://www.euromonitor.com/air-conditioners-in-india/report) | Voltas: Home Assistant; LG: Internet; Blue Star: Home Assistant |
| Vietnam | air conditioners | [Panasonic 24 %](https://www.euromonitor.com/air-conditioners-in-vietnam/report) | Panasonic: Matter |

### Africa

| Country | What | Who leads | In the hub |
|---|---|---|---|
| South Africa | washers and dryers | [Defy (Beko) 41 %, Samsung 19 %, Hisense 16 %, Bosch 12 %](https://www.euromonitor.com/home-laundry-appliances-in-south-africa/report) | Defy: no way found; Samsung: Internet; Hisense: Home Assistant; Bosch: Internet |
| Nigeria | air conditioners | [Hisense 41 %](https://www.euromonitor.com/air-conditioners-in-nigeria/report) | Hisense: Matter |
| Egypt | washing machines | [El Araby (Toshiba, Tornado) 37 %, Fresh 16 %, LG](https://www.euromonitor.com/home-laundry-appliances-in-egypt/report) | LG: Internet |

### Australia and New Zealand

| Country | What | Who leads | In the hub |
|---|---|---|---|
| Australia | dishwashers | [Fisher & Paykel, Bosch, Miele](https://www.euromonitor.com/dishwashers-in-australia/report) | Fisher & Paykel: no way found; Bosch: Internet |
| Australia | air conditioners | [Daikin 16 %, Mitsubishi Electric 10 %](https://www.euromonitor.com/air-conditioners-in-australia/report) | Daikin: Home Assistant; Mitsubishi Electric: Home Assistant |
| Australia | solar inverters | [Sungrow first, GoodWe third](https://www.sunwiz.com.au/top-solar-inverter-manufacturers-australia-2026/) | Sungrow: Home network; GoodWe: Home network |

### Worldwide

| Country | What | Who leads | In the hub |
|---|---|---|---|
| World | robot vacuums | [Roborock 21.7 %, Ecovacs 14.1 %, Dreame 12.4 %, Xiaomi 10 %, Narwal 7.5 %](https://worldcleanbiz.com/blog/robot-vacuum-market-share-2026) | Roborock: Matter; Ecovacs: Internet; Dreame: Matter; Xiaomi: Home Assistant; Narwal: Matter |
| World | TVs | [Samsung 14 %, Hisense 13 %, TCL 10 %, LG 10 %](https://counterpointresearch.com/en/insights/global-tv-market-share) | Samsung: Internet; Hisense: Home network; TCL: Home network; LG: Home network |
| World | home cameras | [EZVIZ 13.2 %, Ring and Blink 11.8 %, Xiaomi 9.2 %](https://www.chinabaogao.com/jingzheng/202604/788851.html) | EZVIZ: Home network; Ring: Home Assistant; Blink: Home Assistant; Xiaomi: Home Assistant |

## Matter server

The hub talks to Matter devices through the free [Open Home Foundation Matter Server](https://github.com/matter-js/matterjs-server). With Docker on the same computer:

```sh
sudo mkdir -p /var/lib/matter && sudo chown 1000:1000 /var/lib/matter
sudo docker run -d --name matter --restart=unless-stopped --network=host \
  -e LISTEN_ADDRESS=127.0.0.1 -v /var/lib/matter:/data ghcr.io/matter-js/matterjs-server:stable
```

- **Keep `LISTEN_ADDRESS=127.0.0.1`.** The server has no password; without this line anybody in your network could open your locks.
- Back up `/var/lib/matter`: without it every device has to be paired again.
- Then *Add device → Matter → Connect* and enter the pairing code. A device must already be in your Wi-Fi: add it with its own app first and let that app show a new code under “Share” or “Connected services”.
- Thread devices need a border router, such as a HomePod mini, a Nest Hub or an Aqara hub.

## Terms of the makers

- **Your own keys.** The hub ships without keys of any maker. You register for free with the maker and enter your own; they stay on the hub.
- **Home Connect** excludes Russia and Belarus.
- **Samsung** charges $4.99 a month for its API since 4 November 2026.
- **Tuya** gives private developers a trial: 50 devices, 10 of them controllable, no commercial use.
- **Roku** does not allow other platforms to send commands, so the hub only reads.
- **HomeWizard** does not allow its local API to be used for making money.
- **Xiaomi** allows its interface only inside Home Assistant, so there is no connector.
- **Tesla.** Fleet API is billed by the request: about $0.002 for a reading and $0.001 for a command, with $10 a month free. Tesla wants a payment method and a limit set by the owner, and a public key that stays on a website. ([source](https://developer.tesla.com/docs/fleet-api/billing-and-limits))
- **Easee.** The public API is for one's own chargers and must not be used commercially or monetised. A third party must not use the owner's sign-in; whoever builds something for other people needs a partner integration. ([source](https://developer.easee.com/docs/integrations))
- **Tibber.** A personal token gives access to one's own data only. Tibber asks whoever distributes an app to other people to register an OAuth client, and to write to them when in doubt. ([source](https://developer.tibber.com/docs/guides/calling-api))
- **EcoFlow.** Every owner has to be approved as a developer before the keys can be made. ([source](https://developer-eu.ecoflow.com/))
- **Danfoss Ally.** According to another open project, the API is free for private use and comes without support. The terms themselves open only after a sign-in and were not read. ([source](https://developer.danfoss.com/))
- **Daikin One.** Every owner has to accept the Daikin B2B Terms and the Daikin One Open API License Terms before getting a key. We could read that they exist, not their text. ([source](https://www.daikinone.com/openapi/documentation/index.html))
- **Hunter Hydrawise.** The API has terms of use of its own. Their page does not open for programs and was not read here: read it before you connect. ([source](https://www.hunterirrigation.com/support/hydrawise-api-terms-use))
- **Anova.** The API may be used only for personal, non-commercial purposes; a token may not be shared. ([source](https://developer.anovaculinary.com/terms))
- **Google Nest.** Every owner registers personally and pays 5 US dollars; a project for many users needs Google's commercial approval. ([source](https://developers.google.com/nest/device-access/registration))
- **Aqara.** Every project is reviewed by Aqara. According to its forum, free users may authorize only their own account since 16 June 2026. ([source](https://opendoc.aqara.cn/en/docs/developmanual/manageApplication/manageProject.html))
- **TTLock.** Free up to 30,000 requests a month, more is paid. ([source](https://euopen.ttlock.com/document))
- **Nuki Web.** An API token is for one's own account; the terms of the API have to be accepted in Nuki Web. ([source](https://api.nuki.io/))
- **EZVIZ.** The free plan covers 10 devices, 10,000 requests a day and 1 Mbit/s of video, for 120 days; after that it costs from $599.99 a year. Commercial use is not forbidden, but the service must not be resold, and the marks of EZVIZ need its approval. ([source](https://ieuopen.ezviz.com/price))
- **Airthings.** The consumer API is for personal use only. One client for each owner, with an hourly limit on requests. ([source](https://consumer-api-doc.airthings.com/))
- **BluOS (Lenbrook).** The document says it is meant for professional use. An integration must not carry the name or marks of BluOS, only “works with BluOS”; it has to show a privacy policy and must not compete with their service. ([source](https://bluos.io/wp-content/uploads/2025/06/BluOS-Custom-Integration-API_v1.7.pdf))
- **IQAir.** Left out. The terms on its shop site allow the content for personal, non-commercial use and forbid automated access; they say nothing about building the API into other software. ([source](https://shop.iqair.com/pages/legal__terms-conditions))
- The brand names belong to their owners. None of them has approved or checked this project.

Something is missing? A [plugin](plugins.md) can add any device.
